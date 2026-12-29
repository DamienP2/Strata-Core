//! Flux › Routage : le graphe des flux (Sources | Plugins | Destinations), et les gestes immédiats.
//!
//! ```text
//! GET  /api/flows/graph → {"nodes": [Node], "links": [Link]}
//! POST /api/flows/link   {"to": "<port>", "from": "<port>" | "", "force": false, "enabled": bool?}
//!                      → {"ok": true, "previous": {"to": "<port>", "from": "<port>" | "", "enabled": bool | null}}
//! PUT  /api/flows/enable {"node": "d:<id>", "enabled": true}
//!                      → {"ok": true, "previous": {"node": "d:<id>", "enabled": false}}
//! ```
//!
//! Les ports : `s:<clé de source>` (une source du serveur), `d:<id de destination>`,
//! `i:<plugin>/<entrée>` (une entrée de plugin), `o:<plugin>/ch:<canal>` (un canal de sortie d'un
//! plugin, `ch:` seul : ses sorties sans canal), `o:<plugin>/src:<clé>` (un flux qu'il écrit) ; un
//! plugin qui lit une source sans entrée déclarée est relié par son nœud, `p:<plugin>`. Un canal
//! relié à l'entrée d'un autre plugin lui donne la source `plugin/<plugin>/<canal>` (le flux qu'il
//! écrit, voir `sources::plugin_outputs`) ; jamais au plugin lui-même ni en boucle
//! (`inputs::loops`).
//!
//! L'état d'un nœud et d'un lien : `active` (une destination non reliée : du noir), `standby` (la
//! destination attend son plugin, ou est un connecteur SDI à l'écoute), `warming` (elle démarre, ou
//! la sortie garde son ancienne source jusqu'à la première image de la nouvelle), `fault`, `off`
//! (coupée) ; avec `cause`, une cause courte. `format` : ce qui est reçu ou envoyé en ce moment
//! (« 1080i50 »), sinon rien.
//!
//! Un plugin qui ne déclare ni entrées ni sorties et n'écrit aucun flux (Probe, qui lit les sources
//! directement) n'a rien à relier : il n'est pas dans le graphe, ses lectures non plus.
//!
//! Relier est immédiat : la destination (ou l'entrée) change tout de suite. Une destination coupée
//! s'allume quand ce qu'on y relie a un signal (sans signal, elle reste coupée) ; allumée, elle
//! bascule à la première image de la nouvelle source ; déliée, elle est coupée. Son interrupteur
//! (`/api/flows/enable`) garde toujours la main. `previous` permet de l'annuler (le renvoyer tel
//! quel, son interrupteur avec : `enabled`). Un plugin à entrées multiples (`[inputs] multiple`) a un port
//! de plus, `i:<plugin>/+` : y relier une source lui crée une entrée (`previous.to` la nomme),
//! couper une de ses entrées la retire. Une destination ou une entrée dont un plugin se sert est refusée
//! (409) sans `force`.
use std::collections::{HashMap, HashSet};

use axum::{extract::State, http::StatusCode, routing, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::rule::{Decision, Why};
use crate::{
    access::Who,
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    dests::{ChannelFlow, Dest, Feed},
    sources::Source,
    state::{AppState, Shared},
};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/flows/graph", routing::get(get_graph))
        .route("/api/flows/link", routing::post(post_link))
        .route("/api/flows/enable", routing::put(put_enable))
        .route("/api/flows/delete", routing::post(super::remove::post_delete))
}

/// L'état d'un nœud ou d'un lien.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum St {
    Active,
    Standby,
    Warming,
    Fault,
    Off,
}

/// Son interrupteur : allumée ou coupée ; None : elle n'en a pas (écrite par un plugin).
fn switch_of(src: &Source) -> Option<bool> {
    (src.way == "in").then_some(src.enabled)
}

/// L'état d'une source : la règle, puis ce qu'en dit sa réception (`run` : `ok`, `on`, `waiting`,
/// `error`, `nosignal`, `unplugged`, `off`, voir `manage::run_state`).
pub fn source_state(d: Option<&Decision>, run: &str) -> (St, String) {
    match d {
        None | Some(Decision::Active(Why::Outside)) => (St::Active, String::new()),
        Some(Decision::Off(c)) => (St::Off, c.to_string()),
        Some(Decision::Active(why)) => match run {
            "ok" | "on" => (St::Active, why.cause()),
            "error" => (St::Fault, "erreur".into()),
            "nosignal" => (St::Fault, "pas de signal".into()),
            "nomtl" => (St::Fault, "MTL pas ouvert".into()),
            "unplugged" => (St::Off, "débranchée par NMOS".into()),
            _ => (St::Warming, "démarre".into()),
        },
    }
}

/// Une source NDI choisie mais absente du réseau : en défaut si on s'en sert, et sa cause.
pub fn offline(src: &Source, st: St, cause: String) -> (St, String) {
    match st {
        _ if !src.offline => (st, cause),
        St::Off => (st, cause),
        St::Standby => (st, "hors ligne".into()),
        _ => (St::Fault, "hors ligne".into()),
    }
}

/// Ce qu'on sait d'une destination en marche.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DestRun {
    /// Elle envoie (sa source, ou du noir pour un sender tenu par le Core).
    pub sending: bool,
    /// Son image arrive (pas du noir d'attente).
    pub live: bool,
    pub error: Option<String>,
    /// La nouvelle source attendue (préchauffe).
    pub pending: Option<String>,
    /// Ce qu'elle envoie (« 1080i50 »).
    pub format: Option<String>,
    /// L'aperçu de ce qu'elle envoie, que ce soit une source ou la sortie d'un plugin.
    pub preview: Option<String>,
}

/// L'état d'une destination. `black` : non reliée, elle envoie du noir. Coupée d'abord (son
/// interrupteur), puis en défaut ; en veille : elle attend son plugin, ou (un connecteur SDI qui
/// reçoit aussi) elle écoute.
pub fn dest_state(d: &Dest, black: bool, run: &DestRun) -> (St, String) {
    if !d.enabled {
        return (St::Off, "coupée".into());
    }
    if let Some(e) = &run.error {
        return (St::Fault, short(e));
    }
    if !d.plugin.is_empty() && d.source.is_empty() && !run.sending {
        return (St::Standby, "attend le plugin".into());
    }
    if d.plugin.is_empty() && d.source.is_empty() && (black || !run.live) {
        return match (black, run.sending) {
            (true, true) => (St::Active, "noir".into()),
            (true, false) => (St::Warming, "démarre".into()),
            _ => (St::Standby, "non reliée".into()),
        };
    }
    if run.pending.is_some() {
        return (St::Warming, "préchauffe".into());
    }
    match (run.sending, run.live) {
        (true, true) => (St::Active, String::new()),
        (true, false) => (St::Warming, "attend l'image".into()),
        _ => (St::Warming, "démarre".into()),
    }
}

/// Une erreur, courte (sa première proposition).
fn short(e: &str) -> String {
    let e = e.split([':', ';', '(']).next().unwrap_or(e).trim();
    e.chars().take(60).collect()
}

/// L'état d'un lien : la destination coupée le coupe ; une source ou une destination en défaut
/// le met en défaut ; une source qui démarre ou en veille (pas encore réveillée) le met en
/// préchauffe.
pub fn link_state(to: St, from: St) -> St {
    match (to, from) {
        (St::Off, _) | (_, St::Off) => St::Off,
        (St::Fault, _) | (_, St::Fault) => St::Fault,
        (St::Warming, _) | (_, St::Warming | St::Standby) => St::Warming,
        (St::Standby, _) => St::Standby,
        (St::Active, St::Active) => St::Active,
    }
}

/// Le genre d'une source dans le graphe (comme les filtres de la page) : `2110`, `sdi`, `ndi`,
/// `ip`, `mire`, `audio` (AES67), `mxl` (écrite par une appli que le Core ne connaît pas).
fn source_kind(src: &Source) -> &'static str {
    match src.key.split_once('/').map_or("", |x| x.0) {
        "aes67" => "audio",
        _ => match crate::manage::kind_of(src) {
            Some(k) => k,
            None => "mxl",
        },
    }
}

fn dest_kind(d: &Dest) -> &'static str {
    if d.kind == "stream" {
        "ip"
    } else {
        d.kind
    }
}

/// Ce qu'une destination envoie pour envoyer cette source (aucun : elle ne va pas vers une
/// destination). Une source NDI ou AES67 y va comme les autres : le Core la reçoit dès qu'elle
/// est reliée et l'écrit en MXL, la destination la lit.
fn feed_of(src: &Source) -> Option<String> {
    match src.way {
        "app" => src.video.clone(),
        _ => crate::manage::feed_of(src).or_else(|| (src.kind == "audio").then(|| src.audio.iter().find(|a| a.starts_with("2110/")).cloned()).flatten()),
    }
}

/// Le plugin (son id) qui écrit cette source, d'après son nom (`Source::app`) ; pas une sortie de
/// plugin (un canal : son port est `o:<plugin>/ch:<canal>`).
fn writer_of(src: &Source, plugins: &[PluginInfo]) -> Option<String> {
    if crate::sources::output_of_key(&src.key).is_some() {
        return None;
    }
    let app = src.app.as_deref().filter(|_| src.way == "app")?;
    plugins.iter().find(|p| p.name == app).map(|p| p.id.clone())
}

/// Le plugin d'un port de canal (`o:<plugin>/ch:<canal>`).
fn channel_plugin(port: &str) -> Option<&str> {
    port.strip_prefix("o:").and_then(|x| x.split_once("/ch:")).map(|x| x.0)
}

/// Le port d'une source (par sa clé) : `o:<plugin>/ch:<canal>` pour la sortie d'un plugin,
/// `o:<plugin>/src:<clé>` quand un plugin connu l'écrit.
fn port_of_key(key: &str, sources: &[Source], plugins: &[PluginInfo]) -> String {
    if let Some((p, ch)) = crate::sources::output_of_key(key).filter(|(p, _)| plugins.iter().any(|x| x.id == *p)) {
        return format!("o:{p}/ch:{ch}");
    }
    match sources.iter().find(|x| x.key == key).and_then(|x| writer_of(x, plugins)) {
        Some(p) => format!("o:{p}/src:{key}"),
        None => format!("s:{key}"),
    }
}

/// D'où vient ce qu'envoie une destination : le canal du plugin qui la tient, la source, le flux
/// qu'un plugin écrit pour une autre destination ; `?:<flux>` : un flux inconnu.
pub fn from_of_dest(d: &Dest, all: &[Dest], sources: &[Source], plugins: &[PluginInfo]) -> String {
    if !d.plugin.is_empty() {
        return format!("o:{}/ch:{}", d.plugin, d.channel);
    }
    if d.source.is_empty() {
        return String::new();
    }
    if let Some(x) = all.iter().find(|x| x.own == d.source && !x.plugin.is_empty()) {
        return format!("o:{}/ch:{}", x.plugin, x.channel);
    }
    match super::source_of(&d.source, sources) {
        Some(src) if src.way != "out" => port_of_key(&src.key, sources, plugins),
        _ => format!("?:{}", d.source),
    }
}

/// Un plugin, pour le graphe.
#[derive(Clone, Debug, Default)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// Son service, celui que montrent la Bibliothèque et la Vue d'ensemble.
    pub service: crate::apps::Service,
    /// Ses canaux de sortie (id, nom, plusieurs sorties) ; `None` : il n'a pas de `[outputs]`.
    pub channels: Option<Vec<(String, String, bool)>>,
    /// Le groupe d'un canal (par son id), s'il en a un.
    pub groups: HashMap<String, String>,
    /// Ses blocs (id, nom), un par studio : une carte chacun. Vide : une seule carte.
    pub blocks: Vec<(String, String)>,
    /// Le bloc d'un canal (par son id).
    pub in_block: HashMap<String, String>,
    /// Les types de destinations qu'il alimente lui-même (`[outputs]` : vide, tous) ; `audio` : du
    /// son seulement.
    pub kinds: Vec<String>,
    pub audio: bool,
    /// Autant d'entrées qu'on relie de sources (`[inputs] multiple`) : un port « + » en plus.
    pub multiple: bool,
    /// Il déclare des entrées (`[inputs]`).
    pub takes: bool,
}

/// Le flux qu'écrit le canal d'un plugin, pour l'envoyer aussi vers une destination qu'il
/// n'alimente pas lui-même (la sortie NDI d'un plugin vers une sortie SDI) : celui qu'il annonce
/// (`flows`, `[outputs] channels`), sinon celui d'une des destinations du canal (d'abord une qui n'est pas ST 2110 : son son suit `<flux>/audio`).
pub fn mirror_of(all: &[Dest], flows: &[ChannelFlow], plugin: &str, channel: &str) -> Option<String> {
    if let Some(c) = flows.iter().find(|c| c.plugin == plugin && c.channel == channel) {
        return Some(c.flow.clone());
    }
    let mine = || all.iter().filter(|d| d.plugin == plugin && d.channel == channel);
    let d = mine().find(|d| d.kind != "2110").or_else(|| mine().find(|d| !d.audio_only))?;
    Some(if d.source.is_empty() { d.own.clone() } else { d.source.clone() }).filter(|x| !x.is_empty())
}

/// Ce qu'envoie chaque destination qu'alimente un plugin (`w`, `app`), avec l'état que montre le
/// Routage. `details` : ce qu'on sait en plus d'un flux réseau (son protocole, son débit, son adresse).
fn sent_of(w: &World, app: &str, details: impl Fn(&str) -> Value) -> Vec<Value> {
    let one = |d: &Dest| {
        let from = from_of_dest(d, &w.dests, &w.sources, &w.plugins);
        let channel = from.strip_prefix(&format!("o:{app}/ch:"))?.to_string();
        let run = w.dest_runs.get(&d.id).cloned().unwrap_or_default();
        let (st, cause) = dest_state(d, w.black.contains(&d.id), &run);
        let mut v = json!({
            "id": d.id, "channel": channel, "kind": dest_kind(d), "name": d.name, "state": st, "cause": cause,
            "format": run.format.filter(|_| st == St::Active),
        });
        if let (Some(v), Value::Object(more)) = (v.as_object_mut(), details(&d.id)) {
            v.extend(more);
        }
        Some(v)
    };
    w.dests.iter().filter_map(one).collect()
}

/// Les destinations qu'alimente un plugin (`GET /api/apps/<id>/sent`).
pub fn sent_by(s: &AppState, app: &str) -> Vec<Value> {
    let streams = crate::streams::StreamsConfig::load(&s.data_dir);
    sent_of(&world(s, &Who::core(), &HashMap::new()), app, |id| {
        let Some(o) = streams.outputs.iter().find(|o| o.id == id) else { return Value::Null };
        let proto = o.url.split_once("://").map_or(o.url.as_str(), |x| x.0);
        json!({ "proto": proto, "kbps": o.video_kbps, "page": crate::streams::api::served_url(o) })
    })
}

/// Ce qu'il faut pour dessiner le graphe, déjà lu.
#[derive(Default)]
pub struct World {
    pub sources: Vec<Source>,
    pub rule: super::Decisions,
    /// Par clé : ce que dit sa réception.
    pub runs: HashMap<String, &'static str>,
    /// Par clé : le format reçu (« 1080i50 »).
    pub formats: HashMap<String, String>,
    pub previews: HashMap<String, String>,
    pub dests: Vec<Dest>,
    pub dest_runs: HashMap<String, DestRun>,
    /// Les destinations non reliées qui envoient du noir.
    pub black: Vec<String>,
    /// Les destinations allumées par NMOS, et les sources branchées par lui.
    pub nmos: Vec<String>,
    pub plugins: Vec<PluginInfo>,
    /// Les flux que des canaux annoncent.
    pub flows: Vec<ChannelFlow>,
    pub inputs: Vec<(String, crate::inputs::Input)>,
    /// Par clé : les plugins (ids) qui la lisent.
    pub readers: HashMap<String, Vec<String>>,
    /// Pourquoi MTL ne s'ouvre pas, quand le Core doit tenir les flux ST 2110.
    pub mtl_problem: Option<String>,
    /// NDI coupé (Réglages › Fonctions) : ses liens, gardés, ne sont pas montrés.
    pub ndi_off: bool,
}

/// Le graphe.
pub fn build(w: &World) -> Value {
    let mut nodes = Vec::new();
    let mut links = Vec::new();
    let mut src_st: HashMap<String, St> = HashMap::new();
    // Les sources : reçues, et écrites par une appli que le Core ne connaît pas (les flux qu'un
    // plugin connu écrit sont ses sorties).
    for src in w.sources.iter().filter(|x| x.way != "out") {
        let d = w.rule.get(&src.key);
        let run = w.runs.get(&src.key).copied().unwrap_or("on");
        let (mut st, mut cause) = source_state(d, run);
        // MTL ne s'ouvre pas : sa cause (l'adresse du port média manque…).
        if let (St::Fault, "nomtl", Some(p)) = (st, run, w.mtl_problem.as_deref()) {
            cause = crate::hardware::st2110io::problem_cause(p);
        }
        (st, cause) = offline(src, st, cause);
        let port = port_of_key(&src.key, &w.sources, &w.plugins);
        src_st.insert(port.clone(), st);
        if port.starts_with("o:") {
            continue;
        }
        nodes.push(json!({
            "id": port, "type": "source", "key": src.key, "kind": source_kind(src), "label": src.label, "name": src.name,
            "logo": src.logo, "state": st, "cause": cause, "enabled": switch_of(src),
            "format": w.formats.get(&src.key).filter(|_| st == St::Active),
            "nmos": w.nmos.contains(&src.key), "preview": w.previews.get(&src.key), "feed": feed_of(src), "audioOnly": src.video.is_none(),
        }));
    }
    let mut plug_st: HashMap<String, St> = HashMap::new();
    let mut shown: HashSet<&str> = HashSet::new();
    for p in &w.plugins {
        let (st, cause) = plugin_state(p.service);
        plug_st.insert(p.id.clone(), st);
        let mut inputs: Vec<Value> = w
            .inputs
            .iter()
            .filter(|(pid, _)| *pid == p.id)
            .map(|(_, i)| {
                let name = if i.name.trim().is_empty() { &i.id } else { &i.name };
                json!({ "port": format!("i:{}/{}", p.id, i.id), "id": i.id, "name": name, "kinds": i.kinds, "busy": i.busy, "locked": i.locked, "monitor": i.monitor, "group": i.group, "block": i.block })
            })
            .collect();
        // Entrées multiples : le port « + », toujours libre ; y relier une source crée une entrée.
        if p.multiple && p.service != crate::apps::Service::Inactive {
            let add = crate::inputs::ADD;
            let one = (String::new(), String::new());
            for (block, _) in if p.blocks.is_empty() { std::slice::from_ref(&one) } else { &p.blocks[..] } {
                inputs.push(
                    json!({ "port": format!("i:{}/{add}{block}", p.id), "id": format!("{add}{block}"), "name": add, "kinds": [], "busy": false, "locked": false, "add": true, "block": block }),
                );
            }
        }
        let mut outputs: Vec<Value> = Vec::new();
        if let Some(ch) = &p.channels {
            let mut ch = ch.clone();
            if ch.is_empty() {
                ch.push((String::new(), p.name.clone(), true));
            }
            // Un canal qui tient encore des sorties sans être listé (le plugin arrêté).
            for d in w.dests.iter().filter(|d| d.plugin == p.id) {
                if !ch.iter().any(|c| c.0 == d.channel) {
                    ch.push((d.channel.clone(), if d.channel.is_empty() { p.name.clone() } else { d.channel.clone() }, true));
                }
            }
            outputs.extend(ch.iter().map(|(id, name, many)| {
                json!({
                    "port": format!("o:{}/ch:{id}", p.id), "kind": "channel", "id": id, "name": name, "many": many,
                    "kinds": p.kinds, "audio": p.audio || crate::dests::only_sound(&w.flows, &p.id, id), "feed": mirror_of(&w.dests, &w.flows, &p.id, id), "group": p.groups.get(id).map_or("", String::as_str), "block": p.in_block.get(id).map_or("", String::as_str),
                })
            }));
        }
        for src in w.sources.iter().filter(|x| writer_of(x, &w.plugins).as_deref() == Some(p.id.as_str())) {
            let name = src.label.split_once(" · ").map_or(src.label.as_str(), |x| x.1);
            outputs.push(json!({ "port": format!("o:{}/src:{}", p.id, src.key), "kind": "flow", "id": src.key, "name": name, "feed": feed_of(src) }));
        }
        // Rien à relier (Probe) : pas de carte. Un plugin qui déclare des entrées ou des sorties est
        // montré aussi pour ce qu'il lit.
        let declares = p.takes || p.channels.is_some();
        if inputs.is_empty() && outputs.is_empty() && !(declares && w.readers.values().any(|r| r.contains(&p.id))) {
            continue;
        }
        shown.insert(p.id.as_str());
        if p.blocks.is_empty() {
            nodes.push(json!({
                "id": format!("p:{}", p.id), "type": "plugin", "plugin": p.id, "label": p.name, "icon": p.icon,
                "state": st, "cause": cause, "inputs": inputs, "outputs": outputs, "multiple": p.multiple,
            }));
            continue;
        }
        // Une carte par bloc ; ce qui n'en dit pas (ou un disparu) est au premier.
        for (n, (block, label)) in p.blocks.iter().enumerate() {
            let mine = |x: &&Value| {
                let b = x["block"].as_str().unwrap_or("");
                b == block || (n == 0 && !p.blocks.iter().any(|(id, _)| id == b))
            };
            nodes.push(json!({
                "id": block_node(&p.id, block), "type": "plugin", "plugin": p.id, "block": block, "label": label, "icon": p.icon,
                "state": st, "cause": cause, "inputs": inputs.iter().filter(mine).collect::<Vec<_>>(), "outputs": outputs.iter().filter(mine).collect::<Vec<_>>(),
                "multiple": p.multiple,
            }));
        }
    }
    for d in &w.dests {
        let black = w.black.contains(&d.id);
        let run = w.dest_runs.get(&d.id).cloned().unwrap_or_default();
        let (st, cause) = dest_state(d, black, &run);
        let port = format!("d:{}", d.id);
        nodes.push(json!({
            "id": port, "type": "destination", "dest": d.id, "kind": dest_kind(d), "label": d.name, "state": st, "cause": cause,
            "enabled": d.enabled, "held": !d.plugin.is_empty(), "audioOnly": d.audio_only,
            "nmos": w.nmos.contains(&d.id), "format": run.format.filter(|_| st == St::Active),
            "preview": run.preview.filter(|_| st == St::Active && !black),
        }));
        let from = from_of_dest(d, &w.dests, &w.sources, &w.plugins);
        let hidden = |x: &str| w.ndi_off && x.starts_with(crate::hardware::ndi_in::KEY);
        if from.is_empty() || from.strip_prefix("?:").is_some_and(hidden) {
            continue;
        }
        let from_st = if let Some(p) = channel_plugin(&from) {
            plug_st.get(p).copied().unwrap_or(St::Off)
        } else if from.starts_with("?:") {
            St::Fault
        } else {
            src_st.get(&from).copied().unwrap_or(St::Active)
        };
        let kind = if from.contains("/ch:") { "plugin" } else { "route" };
        let state = if kind == "plugin" && st == St::Standby { St::Standby } else { link_state(st, from_st) };
        links.push(json!({ "from": from, "to": port, "kind": kind, "state": state, "cause": cause, "nmos": w.nmos.contains(&d.id) }));
    }
    for (p, i) in w.inputs.iter().filter(|(p, i)| !i.source.is_empty() && shown.contains(p.as_str())) {
        if w.ndi_off && i.source.starts_with(crate::hardware::ndi_in::KEY) {
            continue;
        }
        let from = port_of_key(&i.source, &w.sources, &w.plugins);
        // La sortie d'un plugin : l'état du plugin ; une source qui n'est plus là (un canal
        // sans destination ni flux annoncé n'écrit plus rien) : en défaut.
        let from_st = match channel_plugin(&from) {
            _ if !w.sources.iter().any(|x| x.key == i.source) => St::Fault,
            Some(q) => plug_st.get(q).copied().unwrap_or(St::Off),
            None => src_st.get(&from).copied().unwrap_or(St::Fault),
        };
        let to_st = plug_st.get(p).copied().unwrap_or(St::Off);
        let state = if to_st == St::Off { St::Standby } else { link_state(to_st, from_st) };
        links.push(json!({ "from": from, "to": format!("i:{p}/{}", i.id), "kind": "input", "state": state }));
    }
    // Les plugins qui lisent une source sans qu'une de leurs entrées la nomme (Multiview) ; pas ceux
    // qui n'ont pas de carte (Probe).
    let mut read: Vec<(&String, &String)> = w.readers.iter().flat_map(|(k, ps)| ps.iter().map(move |p| (k, p))).collect();
    read.sort();
    for (key, p) in read {
        let hidden = w.ndi_off && key.starts_with(crate::hardware::ndi_in::KEY);
        if hidden || !shown.contains(p.as_str()) || w.inputs.iter().any(|(pid, i)| pid == p && &i.source == key) {
            continue;
        }
        let from = port_of_key(key, &w.sources, &w.plugins);
        if from.starts_with(&format!("o:{p}/")) {
            continue;
        }
        let to_st = plug_st.get(p.as_str()).copied().unwrap_or(St::Off);
        let state = if to_st == St::Off { St::Standby } else { link_state(to_st, src_st.get(&from).copied().unwrap_or(St::Active)) };
        // En blocs : sur le premier.
        let first = w.plugins.iter().find(|x| x.id == *p).and_then(|x| x.blocks.first());
        let to = first.map_or_else(|| format!("p:{p}"), |(b, _)| block_node(p, b));
        links.push(json!({ "from": from, "to": to, "kind": "reader", "state": state }));
    }
    json!({ "nodes": nodes, "links": links })
}

/// La carte d'un bloc d'un plugin.
fn block_node(plugin: &str, block: &str) -> String {
    format!("p:{plugin}/{block}")
}

/// L'état d'un plugin dans le graphe : son service (`apps::service`), comme dans la Bibliothèque.
pub fn plugin_state(sv: crate::apps::Service) -> (St, &'static str) {
    use crate::apps::Service;
    match sv {
        Service::Running => (St::Active, ""),
        Service::Starting => (St::Warming, "démarre"),
        Service::Restarting => (St::Fault, "arrêté de lui-même, relance"),
        Service::Silent => (St::Fault, "ne répond pas"),
        Service::Inactive => (St::Off, "désactivé"),
    }
}

// ---------- Ce qui est lu sur le serveur ----------

/// Les plugins, avec leur service (`services`, par id ; absent : désactivé).
fn plugins_of(s: &AppState, services: &HashMap<String, crate::apps::Service>) -> Vec<PluginInfo> {
    s.apps
        .all()
        .iter()
        .map(|a| {
            let id = a.manifest.id.clone();
            let service = services.get(&id).copied().unwrap_or_default();
            let mut groups = HashMap::new();
            let mut in_block = HashMap::new();
            let channels = a.manifest.outputs.as_ref().map(|_| match crate::dests::channels_of(s, &id, std::time::Duration::from_secs(10)) {
                crate::dests::PluginChannels::Listed(l) => {
                    groups = l.iter().map(|c| (c.id.clone(), c.group.clone())).collect();
                    in_block = l.iter().map(|c| (c.id.clone(), c.block.clone())).collect();
                    l.into_iter().map(|c| (c.id, c.name, c.many)).collect()
                }
                _ => Vec::new(),
            });
            let (kinds, audio) = a.manifest.outputs.as_ref().map_or((Vec::new(), false), |o| (o.kinds.clone(), o.audio));
            let multiple = crate::inputs::multiple(a);
            let takes = a.manifest.inputs.is_some();
            PluginInfo {
                id,
                name: a.manifest.name.clone(),
                icon: a.manifest.icon.clone(),
                service,
                channels,
                groups,
                blocks: crate::studios::blocks_of(s, a),
                in_block,
                kinds,
                audio,
                multiple,
                takes,
            }
        })
        .collect()
}

/// L'aperçu d'une source dans le graphe : reçue avec une image, celui de la page de son type (le
/// regarder ne la fait pas recevoir) ; sinon aucun (rien à montrer : pas de requête vaine).
fn preview_for(src: &Source, d: Option<&Decision>, run: &str) -> Option<String> {
    src.video.as_ref()?;
    match d {
        Some(Decision::Off(_)) => None,
        _ if run == "ok" => Some(crate::manage::preview_of(src)).filter(|p| !p.is_empty()),
        _ => None,
    }
}

/// Les ports de chaque plugin et ce que chacun relie, comme dans le graphe : (`i:<entrée>` |
/// `o:<canal>`, l'autre bout ; vide : rien). Pour les accès des postes (`stations`).
pub fn ports(s: &AppState) -> crate::stations::Links {
    let sources = crate::sources::recent(s);
    let dests = crate::dests::all(s);
    let plugins = plugins_of(s, &HashMap::new());
    let inputs = crate::inputs::taken(s, &Who::core());
    let mut out: crate::stations::Links = HashMap::new();
    let mut put = |app: &str, port: String, other: String| {
        let l = out.entry(app.to_string()).or_default();
        // Relié : la ligne « rien » s'en va.
        l.retain(|x| x.0 != port || !x.1.is_empty());
        l.push((port, other));
    };
    for p in &plugins {
        for (id, ..) in p.channels.iter().flatten() {
            put(&p.id, format!("o:{id}"), String::new());
        }
    }
    for (p, i) in &inputs {
        put(p, format!("i:{}", i.id), String::new());
    }
    let mut link = |from: &str, to: String| {
        if let Some((p, ch)) = from.strip_prefix("o:").and_then(|x| x.split_once("/ch:")) {
            put(p, format!("o:{ch}"), to);
        }
    };
    for d in &dests {
        link(&from_of_dest(d, &dests, &sources, &plugins), format!("d:{}", d.id));
    }
    let from = |i: &crate::inputs::Input| port_of_key(&i.source, &sources, &plugins);
    for (p, i) in inputs.iter().filter(|(_, i)| !i.source.is_empty()) {
        link(&from(i), format!("i:{p}/{}", i.id));
    }
    for (p, i) in inputs.iter().filter(|(_, i)| !i.source.is_empty()) {
        put(p, format!("i:{}", i.id), from(i));
    }
    out
}

fn world(s: &AppState, who: &Who, services: &HashMap<String, crate::apps::Service>) -> World {
    let hw = crate::hardware::HardwareConfig::load(&s.data_dir);
    let streams = crate::streams::StreamsConfig::load(&s.data_dir);
    let sources: Vec<Source> = crate::sources::recent(s).iter().cloned().collect();
    let dests = crate::dests::all(s);
    let inputs = crate::inputs::taken(s, who);
    let rule = super::decide_all(s, &sources, &dests, &hw, &streams);
    let mxl = crate::hardware::mxl_of(s);
    let mtl_problem = (s.st2110.wanted() && !s.st2110.active()).then(|| s.st2110.problem()).flatten();
    let mut w = World { plugins: plugins_of(s, services), mtl_problem: mtl_problem.clone(), ndi_off: !s.features.on(crate::features::NDI), ..World::default() };
    for src in &sources {
        let (run, format) = crate::manage::run_state(s, src);
        w.runs.insert(src.key.clone(), run);
        if let Some(f) = format {
            w.formats.insert(src.key.clone(), f);
        }
        if let Some(p) = preview_for(src, rule.get(&src.key), run) {
            w.previews.insert(src.key.clone(), p);
        }
        if src.key.starts_with("2110in/") && matches!(rule.get(&src.key), Some(Decision::Active(Why::Nmos)) | Some(Decision::Off(super::rule::NMOS_CUT))) {
            w.nmos.push(src.key.clone());
        }
    }
    let writing = |n: &str| mxl.as_ref().is_some_and(|m| m.is_active(crate::sources::flow_of(n)));
    for d in &dests {
        let (preview, _, _, sending) = crate::dests::shown(s, d, &streams, &hw, mxl.as_deref());
        let mut run = DestRun { sending, preview: Some(preview).filter(|p| !p.is_empty()), ..DestRun::default() };
        match d.kind {
            "stream" => {
                if let Some(st) = s.streams.output_status(&d.id) {
                    run.live = st.live;
                    run.format = st.format;
                    run.error = st.error.filter(|_| st.state == crate::streams::engine::State::Error);
                }
            }
            "ndi" => {
                if let Some(st) = s.ndi_outputs.status_of(d.id.trim_start_matches("ndi:")) {
                    run.sending = st.state != crate::hardware::ndi_out::State::Error;
                    run.live = st.state == crate::hardware::ndi_out::State::Live;
                    run.error = st.error.filter(|_| st.state == crate::hardware::ndi_out::State::Error);
                    run.pending = st.pending;
                    run.format = st.format;
                }
            }
            "sdi" => {
                let (card, n) = d.id.trim_start_matches("sdi:").rsplit_once('/').unwrap_or_default();
                if let Some(st) = s.playouts.status_of(card, n.parse().unwrap_or(0)) {
                    run.sending = true;
                    run.live = st.state == crate::hardware::playout::OutState::Playing;
                    run.error = st.error.filter(|_| st.state == crate::hardware::playout::OutState::Error);
                    run.pending = st.pending;
                    run.format = st.format;
                }
            }
            _ => {
                // MTL ne s'ouvre pas : un sender qui devrait envoyer est en défaut, avec sa cause.
                if let Some(p) = mtl_problem.as_deref().filter(|_| d.enabled && (run.sending || d.plugin.is_empty())) {
                    run.error = Some(crate::hardware::st2110io::problem_cause(p));
                }
                if let Some(st) = s.st2110.status_of(d.own.trim_start_matches("2110/")) {
                    use crate::hardware::st2110io::IoState;
                    run.live = st.state == IoState::Running;
                    run.error = st.error.filter(|_| st.state == IoState::Error);
                    run.pending = st.pending;
                    run.format = st.format;
                }
                let g = d.id.trim_start_matches("2110:");
                if hw.flows.iter().any(|f| f.direction == crate::hardware::Direction::Output && f.group_key() == g && f.set_by == "nmos") {
                    w.nmos.push(d.id.clone());
                }
            }
        }
        // Non reliée et allumée, elle envoie du noir ; une sortie SDI, si le Core la tient.
        let unlinked = d.plugin.is_empty() && d.source.is_empty() && !writing(&d.own);
        if unlinked && d.enabled && (d.kind != "sdi" || run.sending) {
            w.black.push(d.id.clone());
        }
        w.dest_runs.insert(d.id.clone(), run);
    }
    for (key, apps) in crate::sources::quota::readers() {
        w.readers.insert(key, apps);
    }
    w.sources = sources;
    w.rule = rule;
    w.dests = dests;
    w.inputs = inputs;
    w.flows = crate::dests::flows_known();
    w
}

async fn get_graph(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    // Le service de chaque plugin : le même que dans la Bibliothèque (son port essayé).
    let list = s.apps.all();
    let services: HashMap<String, crate::apps::Service> =
        futures_util::future::join_all(list.iter().map(|a| async { (a.manifest.id.clone(), crate::apps::service_of(&s, a).await) }))
            .await
            .into_iter()
            .collect();
    let s2 = s.clone();
    blocking(move || Json(build(&world(&s2, &who, &services)))).await
}

// ---------- Relier, couper ----------

#[derive(Deserialize)]
struct LinkBody {
    to: String,
    #[serde(default)]
    from: String,
    #[serde(default)]
    force: bool,
    /// L'interrupteur de la destination, une fois reliée (pour annuler : celui d'avant) ; absent :
    /// d'après le lien ([`switch_after`]).
    #[serde(default)]
    enabled: Option<bool>,
}

/// D'où vient maintenant ce qui arrive à ce port (`""` : rien).
fn current_from(s: &AppState, who: &Who, to: &str) -> Result<String, (StatusCode, String)> {
    let sources: Vec<Source> = crate::sources::recent(s).iter().cloned().collect();
    let plugins = plugins_of(s, &HashMap::new());
    if let Some(id) = to.strip_prefix("d:") {
        let all = crate::dests::all(s);
        let d = all.iter().find(|d| d.id == id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
        return Ok(from_of_dest(d, &all, &sources, &plugins));
    }
    if let Some((p, i)) = to.strip_prefix("i:").and_then(|x| x.split_once('/')) {
        let multiple = plugins.iter().any(|x| x.id == p && x.multiple);
        if multiple && crate::inputs::add_to(i).is_some() {
            return Ok(String::new());
        }
        let taken = crate::inputs::taken(s, who);
        let Some(i) = taken.iter().find(|(pid, x)| pid == p && x.id == i) else {
            // Une entrée retirée d'un plugin à entrées multiples (annuler) : la relier la recrée.
            return if multiple { Ok(String::new()) } else { Err((StatusCode::NOT_FOUND, "no such input".to_string())) };
        };
        return Ok(if i.1.source.is_empty() { String::new() } else { port_of_key(&i.1.source, &sources, &plugins) });
    }
    Err(bad("this port does not take a link"))
}

/// Une source va-t-elle vers cette destination ? Sans image (son seul, AES67) : seulement vers une
/// destination sans image (un flux ST 2110 son seul).
pub fn fits_dest(src: &Source, d: &Dest) -> bool {
    src.video.is_some() || d.audio_only
}

/// La clé de source d'un port qui envoie (`s:<clé>`, `o:<plugin>/src:<clé>`).
fn key_of(from: &str) -> Option<&str> {
    from.strip_prefix("s:").or_else(|| from.strip_prefix("o:").and_then(|x| x.split_once("/src:")).map(|x| x.1))
}

/// La clé de source que prend une entrée de plugin reliée à ce port : une source, un flux d'un
/// plugin, la sortie d'un plugin (son canal : `plugin/<plugin>/<canal>`).
fn input_key(from: &str) -> Option<String> {
    if let Some((p, ch)) = from.strip_prefix("o:").and_then(|x| x.split_once("/ch:")) {
        return (!p.is_empty()).then(|| crate::sources::output_key(p, ch));
    }
    key_of(from).map(str::to_string)
}

/// Ce qu'un lien fait a changé : le port relié (pour le « + » d'un plugin à entrées multiples,
/// l'entrée créée), d'où venait ce qui y arrivait et, pour une destination, son interrupteur d'avant.
struct Done {
    to: String,
    previous: String,
    was_on: Option<bool>,
}

/// L'interrupteur d'une destination après un lien : déliée, coupée ; reliée, allumée si elle l'était
/// ou si ce qu'on y relie a un signal.
fn switch_after(from: &str, was_on: bool, signal: impl FnOnce() -> bool) -> bool {
    !from.is_empty() && (was_on || signal())
}

/// Ce que ce port envoie a-t-il un signal ? La sortie d'un plugin : il tourne, et ne dit pas que
/// rien ne s'y passe.
fn has_signal(s: &AppState, from: &str) -> bool {
    if let Some((p, ch)) = from.strip_prefix("o:").and_then(|x| x.split_once("/ch:")) {
        return crate::dests::alive(s, p) && !crate::dests::flows_known().iter().any(|c| c.idle && c.plugin == p && c.channel == ch);
    }
    let Some(key) = key_of(from) else { return false };
    let sources = crate::sources::recent(s);
    let Some(src) = sources.iter().find(|x| x.key == key) else { return false };
    // Une entrée : ce qui arrive vraiment (pas « allumée, sans plus de détail »).
    if src.way == "in" && crate::manage::run_state(s, src).0 != "ok" {
        return false;
    }
    let rule = crate::flows::decisions(s);
    crate::sources_api::state_of(s, crate::hardware::mxl_of(s).as_deref(), &rule, src) == St::Active
}

/// Relie `from` à `to` (vide : coupe), tout de suite.
fn link(s: &Shared, who: &Who, b: &LinkBody) -> Result<Done, (StatusCode, String)> {
    let previous = current_from(s, who, &b.to)?;
    let was_on = b.to.strip_prefix("d:").and_then(|id| crate::dests::find(s, id)).map(|d| d.enabled);
    let mut to = b.to.clone();
    if previous == b.from {
        if let (Some(id), Some(on)) = (b.to.strip_prefix("d:"), b.enabled) {
            crate::dests::set_enabled(s, id, on)?;
            s.revs.bump("outputs");
        }
        return Ok(Done { to, previous, was_on });
    }
    if let Some(id) = b.to.strip_prefix("d:") {
        let held = crate::dests::plugin_of(s, id).filter(|p| s.apps.get(p).is_some());
        let all = crate::dests::all(s);
        let d = all.iter().find(|d| d.id == id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
        let feed = if let Some((p, ch)) = b.from.strip_prefix("o:").and_then(|x| x.split_once("/ch:")) {
            // Donnée au canal d'un plugin (avec ses autres sorties) ; une destination qu'il
            // n'alimente pas lui-même (ou un canal à une seule sortie) reçoit le flux du canal.
            // Un plugin qui n'a que du son n'a pas d'image à renvoyer ailleurs.
            let said = crate::dests::flows_known();
            let sound = crate::dests::only_sound(&said, p, ch) || s.apps.get(p).and_then(|a| a.manifest.outputs).is_some_and(|o| o.audio);
            let mirror = mirror_of(&all, &said, p, ch).filter(|_| !sound);
            let direct = (!sound || d.audio_only) && s.apps.get(p).is_some_and(|a| crate::dests::fits(&a.manifest, d));
            let given = if direct {
                let mut outs: Vec<String> = all.iter().filter(|d| d.plugin == p && d.channel == ch).map(|d| d.id.clone()).collect();
                outs.push(id.to_string());
                match crate::dests::give_to_channel(s, p, ch, outs, b.force) {
                    Ok(()) => true,
                    Err(e) if e.0 == StatusCode::BAD_REQUEST && mirror.is_some() => false,
                    Err(e) => return Err(e),
                }
            } else {
                false
            };
            if given {
                crate::appconf::notify(s, p);
                None
            } else {
                let name = s.apps.get(p).map_or(p.to_string(), |a| a.manifest.name);
                Some(Feed::Source(mirror.ok_or_else(|| bad(format!("{name} cannot feed {}", d.name)))?))
            }
        } else if b.from.is_empty() {
            Some(Feed::None)
        } else {
            let key = key_of(&b.from).ok_or_else(|| bad("this port does not send"))?;
            let src = crate::sources::recent(s).iter().find(|x| x.key == key).cloned().ok_or((StatusCode::NOT_FOUND, "no such source".to_string()))?;
            let feed = feed_of(&src).ok_or_else(|| bad(format!("{} cannot go to a destination", src.label)))?;
            if !fits_dest(&src, d) {
                return Err(bad(format!("{} has no picture", src.label)));
            }
            Some(Feed::Source(feed))
        };
        if let Some(feed) = feed {
            if !b.force {
                crate::dests::refuse_if_taken(s, id)?;
            }
            crate::dests::set_feed_with(s, id, feed, b.force)?;
        }
        // Reprise à son plugin : il est prévenu.
        if let Some(p) = held {
            crate::appconf::notify(s, &p);
        }
        s.revs.bump("outputs");
        let on = b.enabled.unwrap_or_else(|| switch_after(&b.from, was_on == Some(true), || has_signal(s, &b.from)));
        crate::dests::set_enabled(s, id, on)?;
    } else if let Some((p, i)) = b.to.strip_prefix("i:").and_then(|x| x.split_once('/')) {
        let key = if b.from.is_empty() { String::new() } else { input_key(&b.from).ok_or_else(|| bad("this port does not send"))? };
        let key = key.as_str();
        // La sortie d'un plugin : seulement quand on sait ce que son canal écrit (il l'annonce, ou il
        // a une destination).
        if let Some((q, ch)) = crate::sources::output_of_key(key) {
            if !crate::sources::recent(s).iter().any(|x| x.key == key) {
                let name = s.apps.get(q).map_or(q.to_string(), |a| a.manifest.name);
                return Err(bad(format!("{name} · {ch} writes no flow yet: give it a destination first")));
            }
        }
        // Entrées multiples : relier au « + » (ou à une entrée retirée entre-temps) en crée une.
        let multiple = s.apps.get(p).is_some_and(|a| crate::inputs::multiple(&a));
        let fresh = multiple && (crate::inputs::add_to(i).is_some() || !crate::inputs::taken(s, who).iter().any(|(pid, x)| pid == p && x.id == i));
        if fresh && !key.is_empty() {
            let (id, made) = crate::inputs::add_input(s, p, who, key, &crate::inputs::block_for(i))?;
            to = format!("i:{p}/{id}");
            if !made {
                // Déjà reliée : rien à annuler.
                return Ok(Done { to, previous: b.from.clone(), was_on });
            }
        } else if !fresh {
            crate::inputs::set_input(s, p, i, who, key, b.force)?;
        }
    } else {
        return Err(bad("this port does not take a link"));
    }
    // Ce que chaque poste peut commander suit ses liens.
    s.stations.set_links(ports(s));
    crate::access::changed(s);
    Ok(Done { to, previous, was_on })
}

async fn post_link(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<LinkBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let s2 = s.clone();
    let from = b.from.clone();
    let Done { to, previous, was_on } = blocking(move || link(&s2, &who, &b)).await??;
    if to.starts_with("d:") {
        crate::nmos::apply(&s).await;
    }
    tracing::info!("routage : {from:?} → {to} (avant {previous:?}, par {})", me.username);
    Ok(Json(json!({ "ok": true, "previous": { "to": to, "from": previous, "enabled": was_on } })))
}

#[derive(Deserialize)]
struct EnableBody {
    node: String,
    enabled: bool,
}

/// Active ou désactive une destination (`d:<id>`), le lien gardé ; rend l'état d'avant.
async fn put_enable(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<EnableBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let id = b.node.strip_prefix("d:").ok_or_else(|| bad("a destination"))?.to_string();
    let s2 = s.clone();
    let on = b.enabled;
    let was = blocking(move || {
        let was = crate::dests::set_enabled(&s2, &id, on)?;
        s2.revs.bump("outputs");
        Ok::<_, (StatusCode, String)>(was)
    })
    .await??;
    crate::nmos::apply(&s).await;
    tracing::info!("routage : {} {} (par {})", b.node, if on { "activée" } else { "désactivée" }, me.username);
    Ok(Json(json!({ "ok": true, "previous": { "node": b.node, "enabled": was } })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::rule::Decision;

    #[test]
    fn linking_a_signal_turns_an_output_on_and_unlinking_cuts_it() {
        assert!(switch_after("s:pattern/bars", false, || true));
        assert!(!switch_after("s:2110in/cam", false, || false), "no signal: it stays cut");
        assert!(switch_after("s:2110in/cam", true, || false), "replaced: it stays on");
        assert!(!switch_after("", true, || true));
    }

    fn src(key: &str, kind: &'static str, way: &'static str, video: &str) -> Source {
        Source {
            key: key.into(),
            label: key.into(),
            name: key.into(),
            logo: None,
            kind,
            way,
            video: Some(video.into()),
            audio: vec![format!("{video}/audio")],
            data: None,
            enabled: false,
            relay: None,
            proxy: None,
            raw: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        }
    }

    fn dest(id: &str, kind: &'static str, plugin: &str, channel: &str, source: &str) -> Dest {
        Dest {
            id: id.into(),
            kind,
            name: id.into(),
            plugin: plugin.into(),
            channel: channel.into(),
            source: source.into(),
            enabled: true,
            audio_only: false,
            own: format!("own/{id}"),
        }
    }

    fn world() -> World {
        let mut mv = src("mxl/abc", "mxl", "app", "uuid:abc");
        mv.app = Some("Multiview".into());
        mv.label = "Multiview · Mosaïque".into();
        let mut w = World {
            sources: vec![
                src("2110in/cam1", "2110", "in", "2110/cam1"),
                src("pattern/bars", "pattern", "in", "pattern/bars"),
                src("ndi-in/GFX", "ndi", "in", "ndi-in/GFX"),
                mv,
            ],
            dests: vec![
                dest("2110:pgm", "2110", "graphics", "pgm", ""),
                dest("yt", "stream", "", "", "pattern/bars"),
                dest("sdi:c0/1", "sdi", "", "", ""),
                dest("ndi:mv", "ndi", "", "", "uuid:abc"),
                dest("fb", "stream", "", "", ""),
            ],
            plugins: vec![
                PluginInfo {
                    id: "graphics".into(),
                    name: "Graphics".into(),
                    service: crate::apps::Service::Running,
                    channels: Some(vec![("pgm".into(), "PGM".into(), false)]),
                    groups: [("pgm".to_string(), "1".to_string())].into(),
                    ..Default::default()
                },
                PluginInfo { id: "multiview".into(), name: "Multiview".into(), service: crate::apps::Service::Running, channels: None, ..Default::default() },
            ],
            inputs: vec![(
                "graphics".into(),
                crate::inputs::Input { id: "cam".into(), name: "Caméra".into(), source: "2110in/cam1".into(), group: "1".into(), ..Default::default() },
            )],
            readers: [("ndi-in/GFX".to_string(), vec!["multiview".to_string()]), ("2110in/cam1".to_string(), vec!["graphics".to_string()])].into(),
            black: vec!["sdi:c0/1".into()],
            ..World::default()
        };
        w.rule.map = [
            ("2110in/cam1".to_string(), Decision::Active(Why::Input("Graphics".into()))),
            ("pattern/bars".to_string(), Decision::Active(Why::Linked)),
            ("ndi-in/GFX".to_string(), Decision::Active(Why::Read("Multiview".into()))),
            ("mxl/abc".to_string(), Decision::Active(Why::Outside)),
        ]
        .into();
        w.runs = [("2110in/cam1", "ok"), ("pattern/bars", "waiting"), ("ndi-in/GFX", "ok")].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        w.dest_runs = [
            ("2110:pgm".to_string(), DestRun { sending: true, live: true, ..Default::default() }),
            ("yt".to_string(), DestRun { sending: true, live: false, ..Default::default() }),
            ("sdi:c0/1".to_string(), DestRun { sending: true, ..Default::default() }),
            ("ndi:mv".to_string(), DestRun { sending: true, live: true, pending: Some("uuid:abc".into()), ..Default::default() }),
        ]
        .into();
        w
    }

    fn find<'a>(v: &'a Value, list: &str, f: impl Fn(&Value) -> bool) -> &'a Value {
        v[list].as_array().unwrap().iter().find(|x| f(x)).unwrap_or_else(|| panic!("not in {list}"))
    }

    #[test]
    fn a_destination_shows_what_it_sends_whoever_feeds_it() {
        let mut w = world();
        let url = "/api/hardware/flows/pgm/preview.jpg";
        w.dest_runs.insert("2110:pgm".into(), DestRun { sending: true, live: true, preview: Some(url.into()), ..Default::default() });
        let of = |w: &World| find(&build(w), "nodes", |n| n["id"] == "d:2110:pgm")["preview"].clone();
        assert_eq!(of(&w), url);
        // Du noir d'attente, ou coupée : rien à montrer.
        w.black.push("2110:pgm".into());
        assert_eq!(of(&w), Value::Null);
        w.black.clear();
        w.dests.iter_mut().find(|d| d.id == "2110:pgm").unwrap().enabled = false;
        assert_eq!(of(&w), Value::Null);
    }

    #[test]
    fn the_format_shows_only_while_a_flow_runs() {
        let mut w = world();
        w.formats.insert("2110in/cam1".into(), "1080i50".into());
        w.dest_runs.insert("2110:pgm".into(), DestRun { sending: true, live: true, format: Some("1080i50".into()), ..Default::default() });
        let of = |w: &World, id: &str| find(&build(w), "nodes", |n| n["id"] == id)["format"].clone();
        assert_eq!((of(&w, "s:2110in/cam1"), of(&w, "d:2110:pgm")), (json!("1080i50"), json!("1080i50")));
        w.rule.map.insert("2110in/cam1".into(), Decision::Off("coupée"));
        w.dests.iter_mut().find(|d| d.id == "2110:pgm").unwrap().enabled = false;
        assert_eq!((of(&w, "s:2110in/cam1"), of(&w, "d:2110:pgm")), (Value::Null, Value::Null));
    }

    #[test]
    fn a_2110_source_is_at_fault_when_mtl_cannot_open() {
        let mut w = world();
        w.runs.insert("2110in/cam1".into(), "nomtl");
        w.mtl_problem = Some(crate::hardware::st2110io::no_address("enp1s0f0np0"));
        let g = build(&w);
        let cam = find(&g, "nodes", |n| n["id"] == "s:2110in/cam1");
        assert_eq!((cam["state"].as_str(), cam["cause"].as_str()), (Some("fault"), Some("adresse du port média manquante (DPDK)")));
        // Pas en veille ni « démarre » : la cause, telle quelle, sans MTL voulu.
        assert_eq!(source_state(Some(&Decision::Active(Why::On)), "nomtl").0, St::Fault);
        assert_eq!(source_state(Some(&Decision::Active(Why::On)), "on").0, St::Active);
        // Une destination en défaut : sa cause courte.
        let err =
            DestRun { sending: true, error: Some(crate::hardware::st2110io::problem_cause("enp1s0f0np0: its PCI address is unknown")), ..Default::default() };
        assert_eq!(dest_state(&dest("2110:pgm", "2110", "", "", "pattern/bars"), false, &err), (St::Fault, "port média introuvable".into()));
    }

    #[test]
    fn the_graph_shows_every_link_with_its_state() {
        let g = build(&world());
        let link = |to: &str| find(&g, "links", |l| l["to"] == to).clone();
        // Graphics PGM → 2110 PGM : le canal du plugin.
        assert_eq!((link("d:2110:pgm")["from"].as_str(), link("d:2110:pgm")["kind"].as_str()), (Some("o:graphics/ch:pgm"), Some("plugin")));
        assert_eq!(link("d:2110:pgm")["state"], "active");
        // La mire démarre : son lien est en préchauffe.
        assert_eq!((link("d:yt")["from"].as_str(), link("d:yt")["state"].as_str()), (Some("s:pattern/bars"), Some("warming")));
        // La mosaïque de Multiview, sa sortie, vers NDI : en préchauffe (la sortie attend son image).
        assert_eq!((link("d:ndi:mv")["from"].as_str(), link("d:ndi:mv")["state"].as_str()), (Some("o:multiview/src:mxl/abc"), Some("warming")));
        // CAM 1 → l'entrée de Graphics ; lue aussi par Graphics : pas de lien de lecteur en double.
        assert_eq!(link("i:graphics/cam")["from"], "s:2110in/cam1");
        assert_eq!(g["links"].as_array().unwrap().iter().filter(|l| l["from"] == "s:2110in/cam1").count(), 1);
        // GFX lue par Multiview : un lien fin vers le plugin.
        assert_eq!((link("p:multiview")["from"].as_str(), link("p:multiview")["kind"].as_str()), (Some("s:ndi-in/GFX"), Some("reader")));
        // Rien vers SDI 1 (noir) ni Facebook (non reliée).
        assert!(!g["links"].as_array().unwrap().iter().any(|l| l["to"] == "d:sdi:c0/1" || l["to"] == "d:fb"));
    }

    #[test]
    fn a_plugin_with_many_inputs_has_a_plus_port() {
        let mut w = world();
        w.plugins.push(PluginInfo { id: "probe".into(), name: "Probe".into(), service: crate::apps::Service::Running, multiple: true, ..Default::default() });
        w.inputs.push(("probe".into(), crate::inputs::Input { id: "1".into(), name: "GFX".into(), source: "ndi-in/GFX".into(), ..Default::default() }));
        let g = build(&w);
        let probe = find(&g, "nodes", |n| n["id"] == "p:probe").clone();
        assert_eq!(probe["multiple"], true);
        let ports: Vec<&str> = probe["inputs"].as_array().unwrap().iter().map(|i| i["port"].as_str().unwrap()).collect();
        assert_eq!(ports, ["i:probe/1", "i:probe/+"], "its inputs, then the + port");
        assert_eq!(probe["inputs"][1]["add"], true);
        assert_eq!(find(&g, "links", |l| l["to"] == "i:probe/1")["from"], "s:ndi-in/GFX");
        assert!(!g["links"].as_array().unwrap().iter().any(|l| l["to"] == "i:probe/+"), "the + port is always free");
        // Sans entrée, le plugin est montré pour son « + ».
        w.inputs.retain(|(p, _)| p != "probe");
        let g = build(&w);
        assert_eq!(find(&g, "nodes", |n| n["id"] == "p:probe")["inputs"].as_array().unwrap().len(), 1);
        // Un plugin à entrées fixes n'en a pas.
        assert!(find(&g, "nodes", |n| n["id"] == "p:graphics")["inputs"].as_array().unwrap().iter().all(|i| i["add"].is_null()));
    }

    #[test]
    fn a_plugin_in_blocks_has_a_card_for_each() {
        let mut w = world();
        let i =
            |id: &str, block: &str| ("studio".to_string(), crate::inputs::Input { id: id.into(), name: id.into(), block: block.into(), ..Default::default() });
        w.plugins.push(PluginInfo {
            id: "studio".into(),
            name: "Studio".into(),
            service: crate::apps::Service::Running,
            multiple: true,
            takes: true,
            channels: Some(vec![("pgm".into(), "Programme".into(), true), ("b.pgm".into(), "Programme".into(), true)]),
            blocks: vec![("a".into(), "Plateau".into()), ("b".into(), "Podcast".into())],
            in_block: HashMap::from([("b.pgm".to_string(), "b".to_string())]),
            ..Default::default()
        });
        w.inputs.extend([i("1", "a"), i("2", "b"), i("3", "gone")]);
        w.readers.insert("ndi-in/GFX".into(), vec!["studio".into()]);
        let g = build(&w);
        let ports = |id: &str, side: &str| -> Vec<String> {
            find(&g, "nodes", |n| n["id"] == id)[side].as_array().unwrap().iter().map(|x| x["port"].as_str().unwrap().to_string()).collect()
        };
        // Ce qui ne dit pas de studio connu est au premier ; un « + » chacun.
        assert_eq!(ports("p:studio/a", "inputs"), ["i:studio/1", "i:studio/3", "i:studio/+a"]);
        assert_eq!(ports("p:studio/b", "inputs"), ["i:studio/2", "i:studio/+b"]);
        assert_eq!(
            (ports("p:studio/a", "outputs"), ports("p:studio/b", "outputs")),
            (vec!["o:studio/ch:pgm".to_string()], vec!["o:studio/ch:b.pgm".to_string()])
        );
        let b = find(&g, "nodes", |n| n["id"] == "p:studio/b");
        assert_eq!((b["plugin"].as_str(), b["block"].as_str(), b["label"].as_str()), (Some("studio"), Some("b"), Some("Podcast")));
        assert!(!g["nodes"].as_array().unwrap().iter().any(|n| n["id"] == "p:studio"));
        assert_eq!(find(&g, "links", |l| l["to"] == "p:studio/a")["kind"], "reader");
        assert_eq!((crate::inputs::add_to("+b"), crate::inputs::add_to("2")), (Some("b"), None));
    }

    #[test]
    fn the_output_of_a_plugin_goes_to_the_input_of_another() {
        let mut w = world();
        w.plugins.push(PluginInfo {
            id: "air".into(),
            name: "Air".into(),
            service: crate::apps::Service::Running,
            channels: Some(vec![("A".into(), "Player A".into(), true), ("B".into(), "Player B".into(), true)]),
            ..Default::default()
        });
        w.plugins.push(PluginInfo { id: "probe".into(), name: "Probe".into(), service: crate::apps::Service::Running, multiple: true, ..Default::default() });
        w.dests.push(dest("ndi:air", "ndi", "air", "A", "air/A"));
        let mut a = src("plugin/air/A", "mxl", "app", "air/A");
        a.app = Some("Air".into());
        a.label = "Air · Player A".into();
        w.sources.push(a);
        w.inputs.push((
            "probe".into(),
            crate::inputs::Input { id: "1".into(), name: "Air · Player A".into(), source: "plugin/air/A".into(), ..Default::default() },
        ));
        w.inputs.push((
            "probe".into(),
            crate::inputs::Input { id: "2".into(), name: "Air · Player B".into(), source: "plugin/air/B".into(), ..Default::default() },
        ));
        w.readers.insert("plugin/air/A".into(), vec!["probe".into()]);
        let g = build(&w);
        // Ni un nœud source, ni un flux de plus : le canal du plugin.
        assert!(!g["nodes"].as_array().unwrap().iter().any(|n| n["key"] == "plugin/air/A"));
        let air = find(&g, "nodes", |n| n["id"] == "p:air");
        let ports: Vec<&str> = air["outputs"].as_array().unwrap().iter().map(|o| o["port"].as_str().unwrap()).collect();
        assert_eq!(ports, ["o:air/ch:A", "o:air/ch:B"]);
        let l = find(&g, "links", |l| l["to"] == "i:probe/1");
        assert_eq!((l["from"].as_str(), l["kind"].as_str(), l["state"].as_str()), (Some("o:air/ch:A"), Some("input"), Some("active")));
        // Player B n'écrit plus rien (plus de destination) : en défaut.
        assert_eq!(find(&g, "links", |l| l["to"] == "i:probe/2")["state"], "fault");
        assert!(!g["links"].as_array().unwrap().iter().any(|l| l["to"] == "p:probe"), "read by its input: no reader link");
        // Air arrêté : le lien est en défaut avec lui.
        w.plugins.iter_mut().find(|p| p.id == "air").unwrap().service = crate::apps::Service::Silent;
        assert_eq!(find(&build(&w), "links", |l| l["to"] == "i:probe/1")["state"], "fault");
        // Ce que prend l'entrée reliée au canal.
        assert_eq!(input_key("o:air/ch:A").as_deref(), Some("plugin/air/A"));
        assert_eq!(input_key("o:air/ch:").as_deref(), Some("plugin/air/"));
        assert_eq!(input_key("o:mv/src:mxl/abc").as_deref(), Some("mxl/abc"));
        assert_eq!(input_key("s:pattern/bars").as_deref(), Some("pattern/bars"));
        assert_eq!(input_key("d:yt"), None);
        assert_eq!(port_of_key("plugin/air/A", &w.sources, &w.plugins), "o:air/ch:A");
        assert_eq!(port_of_key("plugin/gone/A", &w.sources, &w.plugins), "s:plugin/gone/A", "an unknown plugin");
    }

    #[test]
    fn a_plugin_with_nothing_to_link_is_not_in_the_graph() {
        // Probe : ni entrées ni sorties, il lit des sources directement.
        let mut w = world();
        w.plugins.push(PluginInfo { id: "probe".into(), name: "Probe".into(), service: crate::apps::Service::Running, ..Default::default() });
        w.readers.insert("pattern/bars".into(), vec!["probe".into()]);
        let g = build(&w);
        assert!(!g.to_string().contains(":probe"), "neither a node, a port nor a link: {g}");
        // L'entrée d'un plugin parti (ou de Probe d'avant, le temps d'une relecture) : pas de lien.
        w.inputs.push(("gone".into(), crate::inputs::Input { id: "1".into(), source: "2110in/cam1".into(), ..Default::default() }));
        assert!(!build(&w).to_string().contains(":gone"));
        // Un plugin qui déclare des entrées est montré pour ce qu'il lit.
        w.plugins.last_mut().unwrap().takes = true;
        assert_eq!(find(&build(&w), "links", |l| l["to"] == "p:probe")["from"], "s:pattern/bars");
    }

    #[test]
    fn a_channel_that_says_its_flow_needs_no_destination() {
        let mut w = world();
        w.plugins.push(PluginInfo {
            id: "air".into(),
            name: "Air".into(),
            service: crate::apps::Service::Running,
            channels: Some(vec![("A".into(), "Player A".into(), true), ("B".into(), "Player B".into(), true)]),
            ..Default::default()
        });
        w.flows = vec![ChannelFlow { plugin: "air".into(), channel: "B".into(), name: "Player B".into(), flow: "air/B".into(), idle: false, audio: false }];
        let g = build(&w);
        let out = &find(&g, "nodes", |n| n["id"] == "p:air")["outputs"];
        assert!(out[0]["feed"].is_null(), "Player A: neither a flow nor a destination");
        assert_eq!(out[1]["feed"], "air/B");
        // Ce qu'il annonce l'emporte sur ce que dit sa destination.
        let held = [dest("ndi:b", "ndi", "air", "B", "")];
        assert_eq!(mirror_of(&held, &w.flows, "air", "B").as_deref(), Some("air/B"));
        assert_eq!(mirror_of(&held, &[], "air", "B").as_deref(), Some("own/ndi:b"));
    }

    #[test]
    fn the_nodes_and_their_ports() {
        let g = build(&world());
        let node = |id: &str| find(&g, "nodes", |n| n["id"] == id).clone();
        assert_eq!((node("s:2110in/cam1")["state"].as_str(), node("s:2110in/cam1")["cause"].as_str()), (Some("active"), Some("entrée de Graphics")));
        assert_eq!(node("s:pattern/bars")["state"], "warming");
        assert_eq!(node("s:pattern/bars")["feed"], "pattern/bars");
        assert_eq!(node("s:ndi-in/GFX")["feed"], "ndi-in/GFX", "NDI goes to a destination: the flow the Core writes for it");
        assert_eq!(node("s:ndi-in/GFX")["audioOnly"], false);
        assert!(!g["nodes"].as_array().unwrap().iter().any(|n| n["id"] == "s:mxl/abc"), "a known plugin's flow is one of its outputs");
        let mv = node("p:multiview");
        assert_eq!(mv["outputs"][0]["port"], "o:multiview/src:mxl/abc");
        assert_eq!(mv["outputs"][0]["name"], "Mosaïque");
        let gfx = node("p:graphics");
        assert_eq!((gfx["inputs"][0]["port"].as_str(), gfx["outputs"][0]["port"].as_str()), (Some("i:graphics/cam"), Some("o:graphics/ch:pgm")));
        // Ce qui va ensemble : l'entrée et le canal du même groupe.
        assert_eq!((gfx["inputs"][0]["group"].as_str(), gfx["outputs"][0]["group"].as_str()), (Some("1"), Some("1")));
        assert_eq!((node("d:sdi:c0/1")["state"].as_str(), node("d:sdi:c0/1")["cause"].as_str()), (Some("active"), Some("noir")));
        assert_eq!((node("d:fb")["state"].as_str(), node("d:fb")["kind"].as_str()), (Some("standby"), Some("ip")));
        assert_eq!(node("d:ndi:mv")["state"], "warming");
    }

    fn aes67() -> Source {
        let mut a = src("aes67/239.69.1.1:5004", "audio", "in", "");
        a.video = None;
        a.audio = vec!["aes67/239.69.1.1:5004/audio".into()];
        a
    }

    #[test]
    fn an_ndi_or_aes67_source_goes_straight_to_a_destination() {
        let mut w = world();
        let cam = src("ndi-in/STUDIO (CAM 2)", "ndi", "in", "ndi-in/STUDIO (CAM 2)");
        w.sources.extend([cam.clone(), aes67()]);
        w.dests.push(dest("sdi:c0/2", "sdi", "", "", "ndi-in/STUDIO (CAM 2)"));
        w.dests.push(Dest { audio_only: true, ..dest("2110:snd", "2110", "", "", "aes67/239.69.1.1:5004") });
        w.rule.map.insert(cam.key.clone(), Decision::Active(Why::Linked));
        w.runs.insert(cam.key.clone(), "waiting");
        w.dest_runs.insert("sdi:c0/2".into(), DestRun { sending: true, pending: Some("ndi-in/STUDIO (CAM 2)".into()), ..Default::default() });
        let g = build(&w);
        let node = |id: &str| find(&g, "nodes", |n| n["id"] == id).clone();
        let link = |to: &str| find(&g, "links", |l| l["to"] == to).clone();
        assert_eq!(node("s:ndi-in/STUDIO (CAM 2)")["feed"], "ndi-in/STUDIO (CAM 2)");
        assert_eq!(
            (node("s:aes67/239.69.1.1:5004")["feed"].as_str(), node("s:aes67/239.69.1.1:5004")["audioOnly"].as_bool()),
            (Some("aes67/239.69.1.1:5004"), Some(true))
        );
        // Reliée : la source démarre, la sortie garde l'ancienne image jusqu'à la première.
        assert_eq!((link("d:sdi:c0/2")["from"].as_str(), link("d:sdi:c0/2")["kind"].as_str()), (Some("s:ndi-in/STUDIO (CAM 2)"), Some("route")));
        assert_eq!(link("d:sdi:c0/2")["state"], "warming");
        assert_eq!(link("d:2110:snd")["from"], "s:aes67/239.69.1.1:5004");
        // Le son seul ne va que vers une destination sans image.
        let snd = Dest { audio_only: true, ..dest("2110:snd", "2110", "", "", "") };
        assert!(fits_dest(&aes67(), &snd) && !fits_dest(&aes67(), &dest("sdi:c0/2", "sdi", "", "", "")));
        assert!(fits_dest(&cam, &dest("ndi:x", "ndi", "", "", "")) && fits_dest(&cam, &snd));
        assert_eq!(super::super::source_of("ndi-in/STUDIO (CAM 2)", &w.sources).map(|x| x.key.as_str()), Some("ndi-in/STUDIO (CAM 2)"));
    }

    #[test]
    fn the_ndi_output_of_a_plugin_goes_to_another_destination() {
        // Graphics tient une destination NDI par son canal PGM : son flux va aussi vers une sortie
        // SDI qu'il n'alimente pas lui-même.
        let mut ndi = dest("ndi:gfx", "ndi", "graphics", "pgm", "");
        ndi.own = "ndi-out/gfx".into();
        let all = vec![dest("2110:pgm", "2110", "graphics", "pgm", ""), ndi.clone(), dest("sdi:c0/1", "sdi", "", "", "ndi-out/gfx")];
        assert_eq!(mirror_of(&all, &[], "graphics", "pgm").as_deref(), Some("ndi-out/gfx"), "not the 2110 one: its sound is elsewhere");
        assert_eq!(mirror_of(&all[..1], &[], "graphics", "pgm").as_deref(), Some("own/2110:pgm"));
        assert_eq!(mirror_of(&all, &[], "graphics", "clean"), None, "a channel without a destination writes nothing");
        assert_eq!(mirror_of(&[dest("ndi:a", "ndi", "graphics", "pgm", "pattern/bars")], &[], "graphics", "pgm").as_deref(), Some("pattern/bars"));
        // Le lien est montré depuis le canal du plugin.
        assert_eq!(from_of_dest(&all[2], &all, &[], &[]), "o:graphics/ch:pgm");
        let mut w = world();
        w.dests = all;
        w.dest_runs = [("sdi:c0/1".to_string(), DestRun { sending: true, live: true, format: Some("1080i50".into()), ..Default::default() })].into();
        // Le plugin sait où part son canal : ce qu'il alimente, et ce que le Core lui prend.
        let l = sent_of(&w, "graphics", |_| Value::Null);
        assert_eq!(l.len(), 3);
        assert_eq!((l[2]["id"].as_str(), l[2]["channel"].as_str(), l[2]["state"].as_str()), (Some("sdi:c0/1"), Some("pgm"), Some("active")));
        assert_eq!((l[2]["format"].as_str(), l[0]["state"].as_str()), (Some("1080i50"), Some("standby")));
        assert_eq!(sent_of(&w, "graphics", |_| json!({ "page": "/output/x" }))[0]["page"], "/output/x");
        assert!(sent_of(&w, "graph", |_| Value::Null).is_empty(), "another plugin");
        w.plugins[0].kinds = vec!["ndi".into(), "2110".into()];
        let g = build(&w);
        let out = &find(&g, "nodes", |n| n["id"] == "p:graphics")["outputs"][0];
        assert_eq!((out["feed"].as_str(), out["kinds"][0].as_str(), out["audio"].as_bool()), (Some("ndi-out/gfx"), Some("ndi"), Some(false)));
        assert_eq!(find(&g, "links", |l| l["to"] == "d:sdi:c0/1")["from"], "o:graphics/ch:pgm");
    }

    #[test]
    fn previews_only_when_there_is_something_to_show() {
        let mut cam = src("sdi/c0/1", "sdi", "in", "sdi/c0/1");
        cam.enabled = true;
        let active = Decision::Active(Why::Sdi);
        assert_eq!(preview_for(&cam, Some(&active), "ok").as_deref(), Some("/api/hardware/inputs/c0/1/preview.jpg"), "received: its page's preview");
        assert_eq!(preview_for(&cam, Some(&active), "nosignal"), None, "no picture yet");
        let bars = src("pattern/bars", "pattern", "in", "pattern/bars");
        assert_eq!(preview_for(&bars, Some(&Decision::Off("coupée")), "off"), None);
        let mut sound = src("aes67/a", "audio", "in", "");
        sound.video = None;
        assert_eq!(preview_for(&sound, Some(&active), "ok"), None, "no picture");
    }

    #[test]
    fn states() {
        assert_eq!(source_state(Some(&Decision::Off("coupée")), "ok").0, St::Off);
        assert_eq!(source_state(Some(&Decision::Active(Why::On)), "error").0, St::Fault);
        assert_eq!(source_state(Some(&Decision::Active(Why::On)), "ok"), (St::Active, String::new()));
        let mut d = dest("x", "ndi", "", "", "pattern/bars");
        d.enabled = false;
        assert_eq!(dest_state(&d, false, &DestRun::default()), (St::Off, "coupée".into()));
        d.enabled = true;
        let err = DestRun { error: Some("cannot open the card: busy".into()), ..Default::default() };
        assert_eq!(dest_state(&d, false, &err), (St::Fault, "cannot open the card".into()));
        assert_eq!(dest_state(&dest("p", "ndi", "air", "", ""), false, &DestRun::default()).1, "attend le plugin");
        // Allumée sans source : du noir, dès qu'elle est partie.
        assert_eq!(dest_state(&dest("fb", "stream", "", "", ""), true, &DestRun::default()), (St::Warming, "démarre".into()));
        assert_eq!(dest_state(&dest("fb", "stream", "", "", ""), true, &DestRun { sending: true, ..Default::default() }), (St::Active, "noir".into()));
        assert_eq!(link_state(St::Off, St::Active), St::Off);
        assert_eq!(link_state(St::Active, St::Standby), St::Warming);
        assert_eq!(link_state(St::Active, St::Fault), St::Fault);
        assert_eq!(link_state(St::Active, St::Active), St::Active);
        assert_eq!(key_of("o:mv/src:mxl/abc"), Some("mxl/abc"));
        assert_eq!(key_of("s:pattern/bars"), Some("pattern/bars"));
        assert_eq!(key_of("o:mv/ch:pgm"), None);
    }

    #[test]
    fn a_switched_off_output_is_off_whatever_it_holds() {
        let off = |mut d: Dest, black: bool, run: DestRun| {
            d.enabled = false;
            dest_state(&d, black, &run)
        };
        let sending = DestRun { sending: true, ..Default::default() };
        let coupee = (St::Off, "coupée".to_string());
        // 2110 tenue par un plugin (du noir) ; NDI tenue par un plugin ; SDI qui ne fait que
        // sortir (du noir) ; IP reliée.
        assert_eq!(off(dest("2110:pgm", "2110", "air", "pgm", ""), true, sending.clone()), coupee);
        assert_eq!(off(dest("ndi:prog", "ndi", "air", "pgm", ""), false, DestRun::default()), coupee);
        assert_eq!(off(dest("sdi:c0/4", "sdi", "", "", ""), true, sending.clone()), coupee);
        assert_eq!(off(dest("yt", "stream", "", "", "pattern/bars"), false, sending.clone()), coupee);
        // Allumées : chacune son état vrai.
        assert_eq!(dest_state(&dest("sdi:c0/4", "sdi", "", "", ""), true, &sending), (St::Active, "noir".into()));
        assert_eq!(dest_state(&dest("sdi:c0/7", "sdi", "", "", ""), false, &DestRun::default()), (St::Standby, "non reliée".into()));
        assert_eq!(dest_state(&dest("2110:pgm", "2110", "", "", ""), true, &sending), (St::Active, "noir".into()));
        assert_eq!(dest_state(&dest("ndi:prog", "ndi", "air", "pgm", ""), false, &DestRun::default()), (St::Standby, "attend le plugin".into()));
        // Le noir qui ne part pas : en défaut, avec sa cause.
        let broken = DestRun { sending: true, error: Some("cannot open the card: busy".into()), ..Default::default() };
        assert_eq!(dest_state(&dest("sdi:c0/4", "sdi", "", "", ""), true, &broken), (St::Fault, "cannot open the card".into()));
        // Une appli qui écrit le flux d'une sortie non reliée : son image part.
        let live = DestRun { sending: true, live: true, ..Default::default() };
        assert_eq!(dest_state(&dest("sdi:c0/8", "sdi", "", "", ""), false, &live), (St::Active, String::new()));
        assert_eq!(dest_state(&dest("ndi:prog", "ndi", "air", "pgm", ""), false, &live), (St::Active, String::new()));
        assert_eq!(dest_state(&dest("yt", "stream", "", "", "pattern/bars"), false, &live), (St::Active, String::new()));
    }

    #[test]
    fn a_plugin_has_the_state_the_library_shows() {
        use crate::apps::{service, Service};
        use crate::supervisor::RunState;
        // Lancé à part du Core, son port ne répond pas : « Ne répond pas », pas « en marche ».
        assert_eq!(service(true, false, false, RunState::Stopped), Service::Silent);
        assert_eq!(service(true, true, false, RunState::Stopped), Service::Running);
        assert_eq!(service(true, false, true, RunState::Starting), Service::Starting);
        assert_eq!(service(true, false, true, RunState::Crashed), Service::Restarting);
        assert_eq!(service(true, false, true, RunState::Running), Service::Silent);
        assert_eq!(service(false, true, true, RunState::Running), Service::Inactive);
        let mut w = world();
        w.plugins[0].service = Service::Silent;
        let g = build(&w);
        let gfx = find(&g, "nodes", |n| n["id"] == "p:graphics");
        assert_eq!((gfx["state"].as_str(), gfx["cause"].as_str()), (Some("fault"), Some("ne répond pas")));
        // Ce qu'il envoie, ce qu'il reçoit : en défaut avec lui.
        assert_eq!(find(&g, "links", |l| l["to"] == "d:2110:pgm")["state"], "fault");
        assert_eq!(find(&g, "links", |l| l["to"] == "i:graphics/cam")["state"], "fault");
        w.plugins[0].service = Service::Inactive;
        let g = build(&w);
        assert_eq!(find(&g, "nodes", |n| n["id"] == "p:graphics")["state"], "off");
        assert_eq!(find(&g, "links", |l| l["to"] == "i:graphics/cam")["state"], "standby");
    }
}
