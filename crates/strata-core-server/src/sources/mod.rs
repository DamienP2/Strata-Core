//! Les sources du serveur, pour les applis (`/api/sources`, voir sources_api.rs) : ce qu'on peut
//! lire en MXL, la réception à la demande des sources NDI et AES67 du réseau, et l'état IP d'un
//! flux ST 2110. La sonde et le générateur de mire sont dans l'appli Strata Probe.
pub mod cost;
pub mod meta;
pub mod ondemand;
pub mod quota;
pub mod relay;
pub mod usage;
pub mod written;

use serde::Serialize;
use serde_json::{json, Value};

use crate::{
    hardware::{Direction, Essence, Function, HardwareConfig},
    state::Shared,
};

/// Une source du serveur.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub key: String,
    /// Le libellé donné dans le Core, sinon son nom d'origine.
    pub label: String,
    /// Son nom d'origine (la carte et le connecteur, le nom du flux…).
    pub name: String,
    /// Le logo donné dans le Core (`data:image/…`), s'il y en a un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// `sdi`, `2110`, `audio` (son seul), `stream`, `ndi`, `pattern` (une mire du Core), `mxl`.
    pub kind: &'static str,
    /// Reçue (`in`) ou envoyée (`out`).
    pub way: &'static str,
    pub video: Option<String>,
    pub audio: Vec<String>,
    pub data: Option<String>,
    /// Active : écrite en MXL en permanence, offerte aux applis. Inactive : elle n'existe pas
    /// pour les applis (seul le Core la montre, pour l'activer).
    pub enabled: bool,
    /// Son flux encodé, servi à toutes les applis (`tcp://127.0.0.1:<port>`, MPEG-TS) : le flux
    /// d'origine d'un flux réseau, sinon le H.264 pleine qualité que le Core encode une fois pour
    /// toutes (entrée SDI, ST 2110, NDI, mire). Une appli le prend au lieu d'encoder elle-même.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// L'aperçu 540p de son relais (même forme d'adresse), quand le Core encode la source : les
    /// mêmes images aux mêmes instants, à recopier à côté de l'enregistrement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// Le flux d'origine d'une entrée UDP ou RTP multicast, octet pour octet (le relais est un
    /// nouveau multiplex) : pour analyser son transport (`tcp://127.0.0.1:<port>`, paquets TS).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    /// Sa réception n'est pas encore stable (elle part, ou sa lecture vient d'être relancée) : à
    /// montrer comme « réception en cours », et à ne pas enregistrer encore.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub settling: bool,
    /// ST 2110 reçu : ce qui arrive, le nom de l'émetteur et sa norme (« CAM 1 (2110-20) »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// Un récepteur ST 2110 que le contrôleur NMOS a débranché : gardé dans la liste (les applis
    /// le gardent choisi), sans image tant qu'on ne le rebranche pas. Montré « Non connecté ».
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disconnected: bool,
    /// Une source NDI choisie mais absente du réseau : gardée, elle revient seule.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub offline: bool,
    /// Une source écrite par une appli (`way` = `app`) : le nom de l'appli. Son libellé est alors
    /// « <appli> · <flux> » (voir [`split_app`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// Une source du réseau (NDI choisie, AES67 entendue) : inactive tant qu'on ne l'active pas, et
/// reçue par le Core (en permanence) une fois active.
pub fn discovered(key: &str) -> bool {
    key.starts_with("ndi-in/") || key.starts_with("aes67/")
}

/// L'interrupteur d'une source jamais réglée : allumée (une entrée NDI a été choisie), sauf un flux
/// AES67, seulement entendu sur le réseau.
pub fn default_on(key: &str) -> bool {
    !key.starts_with("aes67/")
}

/// Un flux AES67 annoncé en ce moment.
pub fn heard(s: &crate::state::AppState, key: &str) -> bool {
    s.sap.heard().iter().any(|h| format!("aes67/{}:{}", h.group, h.port) == key)
}

/// Une source dont l'état actif est gardé dans `source-meta.json` (les autres ont le leur :
/// un flux réseau, une mire, un flux ST 2110).
pub fn state_in_meta(key: &str) -> bool {
    discovered(key) || key.starts_with("sdi/")
}

/// L'appli qui appelle le Core (`X-Strata-App`, son `STRATA_APP_ID`), si elle se nomme.
pub fn app_of(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get("x-strata-app")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && v.len() <= 64 && v.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
}

/// Le format qu'une source écrit en ce moment (« 1080i50 »), s'il est connu.
pub fn format_now(s: &crate::state::AppState, key: &str) -> Option<String> {
    if let Some(rest) = key.strip_prefix("sdi/") {
        return s.captures.list().into_iter().find(|c| format!("{}/{}", c.card, c.connector) == rest).and_then(|c| c.format);
    }
    if let Some(id) = key.strip_prefix("stream-in/") {
        return s.streams.input_status(id).and_then(|x| x.format);
    }
    if let Some(id) = key.strip_prefix("pattern/") {
        return s.patterns.status_of(id).and_then(|x| x.format);
    }
    s.ondemand.status(key).and_then(|x| x.format)
}

/// Ce que coûte (ou coûterait) une source active, sous ses plafonds.
pub fn cost_of(s: &crate::state::AppState, src: &Source, limits: &meta::Limits) -> cost::Cost {
    let gpu = crate::hardware::gpu_tasks::can(crate::hardware::gpu_tasks::Work::Decode);
    cost::estimate(src, format_now(s, &src.key).as_deref(), limits, gpu)
}

/// Ce dont dépend la liste des sources : leurs fichiers de réglages (date, taille, inode : chaque
/// écriture est un nouveau fichier) et le dossier des flux MXL (un flux créé ou retiré).
fn sources_stamp(s: &crate::state::AppState) -> Vec<Option<(std::time::SystemTime, u64, u64)>> {
    use std::os::unix::fs::MetadataExt;
    let stamp = |p: &std::path::Path| std::fs::metadata(p).ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), m.ino()));
    let mut v: Vec<_> = ["hardware.json", "streams.json", "patterns.json", "source-meta.json", "features.json", "studios.json"]
        .iter()
        .map(|f| stamp(&s.data_dir.join(f)))
        .collect();
    v.push(crate::hardware::mxl_of(s).and_then(|m| stamp(m.domain())));
    v
}

/// Les sources, pour les aperçus et les états qui les demandent une par une à chaque image
/// (8 vignettes à 1 image/s : 8 listes complètes par seconde sinon). Relues dès qu'une source
/// change (réglages, nom, logo, flux MXL), et au plus tard après une seconde (l'état des relais
/// et des sources du réseau).
pub fn recent(s: &crate::state::AppState) -> std::sync::Arc<Vec<Source>> {
    type Stamp = Vec<Option<(std::time::SystemTime, u64, u64)>>;
    type Last = Option<(std::time::Instant, std::path::PathBuf, Stamp, std::sync::Arc<Vec<Source>>)>;
    static LAST: std::sync::Mutex<Last> = std::sync::Mutex::new(None);
    let stamp = sources_stamp(s);
    if let Some((at, dir, was, v)) = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(1) && *dir == s.data_dir && *was == stamp {
            return v.clone();
        }
    }
    let v = std::sync::Arc::new(sources(s));
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), s.data_dir.clone(), stamp, v.clone()));
    v
}

/// Les sources actives : celles que voient les applis.
pub fn active(s: &crate::state::AppState) -> Vec<Source> {
    sources(s).into_iter().filter(|x| x.enabled).collect()
}

/// Les entrées SDI rendues inactives (leur capture ne tourne pas). Une entrée apparue d'elle-même
/// (un signal arrivé) est active d'office.
pub fn inactive_sdi(data_dir: &std::path::Path) -> std::collections::HashSet<String> {
    meta::shared(data_dir).iter().filter(|(k, m)| k.starts_with("sdi/") && m.enabled == Some(false)).map(|(k, _)| k.clone()).collect()
}

fn group_of(f: &crate::hardware::Flow) -> &str {
    if f.group.is_empty() {
        &f.id
    } else {
        &f.group
    }
}

/// Un récepteur ST 2110 que le contrôleur NMOS a coupé (et pas quelqu'un dans le Core).
pub fn unplugged(f: &crate::hardware::Flow) -> bool {
    !f.enabled && !f.off && f.direction == Direction::Input && f.set_by == "nmos" && !f.unset()
}

/// Un récepteur ST 2110 sans aucune adresse : gardé dans la liste, coupé, pour lui en donner (dans sa
/// fenêtre, ou par NMOS).
pub fn unset_receiver(hw: &HardwareConfig, group: &str) -> bool {
    let mut members = hw.flows.iter().filter(|f| f.direction == Direction::Input && group_of(f) == group).peekable();
    members.peek().is_some() && members.all(crate::hardware::Flow::unset)
}

/// Les flux ST 2110, groupe par groupe : avec une vidéo, ou du son seul (sans image : `audio`).
fn st2110_sources(hw: &HardwareConfig) -> Vec<Source> {
    let mut v = Vec::new();
    // Les flux ST 2110, groupe par groupe : avec une vidéo, ou du son seul. Un récepteur que NMOS
    // a débranché reste (« Non connecté ») : il revient tel quel quand le contrôleur le rebranche.
    let mut seen = std::collections::HashSet::new();
    let empty = |f: &crate::hardware::Flow| f.direction == Direction::Input && unset_receiver(hw, group_of(f));
    // Coupé par son interrupteur, il reste aussi : c'est de là qu'on le rallume.
    let cut = |f: &crate::hardware::Flow| f.off && f.direction == Direction::Input && !f.unset();
    let listed = |f: &crate::hardware::Flow| f.enabled || unplugged(f) || cut(f) || empty(f);
    for f in hw.flows.iter().filter(|f| listed(f)) {
        let (g, dir) = (group_of(f).to_string(), f.direction);
        if !seen.insert((g.clone(), dir == Direction::Input)) {
            continue;
        }
        let members: Vec<_> = hw.flows.iter().filter(|x| listed(x) && x.direction == dir && group_of(x) == g).collect();
        let unset = members.iter().all(|x| empty(x));
        // Coupé par le contrôleur NMOS (pas par son interrupteur) : montré « Non connecté ».
        let disconnected = !unset && members.iter().all(|x| !x.enabled) && members.iter().any(|x| !x.off);
        let video = members.iter().find(|x| x.essence == Essence::Video);
        let label = video.map(|x| x.name.clone()).unwrap_or_else(|| members.first().map(|x| x.name.clone()).unwrap_or_default());
        let main = video.or(members.first());
        let sender = main.filter(|x| dir == Direction::Input && !x.sender.is_empty()).map(|x| format!("{} ({})", x.sender, x.standard()));
        v.push(Source {
            key: format!("2110{}/{g}", if dir == Direction::Input { "in" } else { "out" }),
            name: label.clone(),
            label,
            logo: None,
            kind: if video.is_some() { "2110" } else { "audio" },
            way: if dir == Direction::Input { "in" } else { "out" },
            video: video.map(|x| format!("2110/{}", x.id)),
            audio: members.iter().filter(|x| x.essence == Essence::Audio).map(|x| format!("2110/{}", x.id)).collect(),
            data: members.iter().find(|x| x.essence == Essence::Data && !x.unused).map(|x| format!("2110/{}", x.id)),
            enabled: !unset && members.iter().any(|x| x.enabled),
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender,
            disconnected,
            offline: false,
            app: None,
        });
    }
    v
}

/// Les sources du serveur.
pub fn sources(s: &crate::state::AppState) -> Vec<Source> {
    let hw = HardwareConfig::load(&s.data_dir);
    let streams = crate::streams::StreamsConfig::load(&s.data_dir);
    let mut v = Vec::new();
    let plain = |key: String, label: String, kind: &'static str, way: &'static str, base: String| Source {
        key,
        name: label.clone(),
        label,
        logo: None,
        kind,
        way,
        audio: vec![crate::streams::audio_of(&base)],
        video: Some(base),
        data: None,
        enabled: true,
        relay: None,
        raw: None,
        proxy: None,
        settling: false,
        sender: None,
        disconnected: false,
        offline: false,
        app: None,
    };
    // Une carte qui n'est plus vue : ses entrées et ses sorties sont cachées (gardées dans les
    // réglages, elles reviennent avec elle).
    let seen = crate::hardware::seen_cards();
    for c in hw.cards.iter().filter(|c| seen.contains(&c.id)) {
        for (i, k) in c.connectors.iter().enumerate() {
            let name = if k.name.is_empty() { format!("{} · SDI {}", c.label(), i + 1) } else { format!("{} · SDI {} · {}", c.label(), i + 1, k.name) };
            match k.function {
                Function::Input => v.push(plain(format!("sdi/{}/{}", c.id, i + 1), name, "sdi", "in", format!("sdi/{}/{}", c.id, i + 1))),
                // Le flux qu'écrit le plugin à qui la sortie est réservée (une sortie qui envoie une
                // source du serveur n'en est pas une autre).
                Function::Output if k.source.trim().is_empty() && !k.plugin.is_empty() => {
                    v.push(plain(format!("sdi-out/{}/{}", c.id, i + 1), name, "sdi", "out", format!("sdi-out/{}/{}", c.id, i + 1)))
                }
                Function::Output => {}
                Function::Unused => {}
            }
        }
    }
    v.extend(st2110_sources(&hw));
    // Les mires : des sources comme les autres (actives quand elles tournent).
    for g in &crate::patterns::PatternsConfig::load(&s.data_dir).generators {
        let flow = crate::patterns::flow(&g.id);
        let data = Some(crate::patterns::data_of(&flow));
        v.push(Source { enabled: g.enabled, data, ..plain(format!("pattern/{}", g.id), g.name.clone(), "pattern", "in", flow) });
    }
    for i in &streams.inputs {
        v.push(Source { enabled: i.enabled, ..plain(format!("stream-in/{}", i.id), i.name.clone(), "stream", "in", crate::streams::input_flow(&i.id)) });
    }
    // Le flux qu'un plugin écrit pour une destination qui lui est réservée.
    for o in streams.outputs.iter().filter(|o| !o.plugin.is_empty()) {
        v.push(plain(format!("stream-out/{}", o.id), o.name.clone(), "stream", "out", crate::streams::output_flow(&o.id)));
    }
    // NDI coupé (Réglages › Fonctions) : ni entrées ni sorties, gardées dans les réglages.
    let ndi = s.features.on(crate::features::NDI);
    for o in hw.ndi_outputs.iter().filter(|o| ndi && !o.plugin.is_empty()) {
        v.push(plain(format!("ndi-out/{}", o.id), o.name.clone(), "ndi", "out", crate::hardware::ndi_out::out_flow(&o.id)));
    }
    // Les sources NDI choisies (`hardware::ndi_in`), reçues par le Core quand on s'en sert.
    let chosen = hw.ndi_inputs.as_deref().filter(|l| ndi && !l.is_empty()).unwrap_or_default();
    let on_air = if chosen.is_empty() { Vec::new() } else { ondemand::ndi_names() };
    for i in chosen {
        let key = format!("{}{}", crate::hardware::ndi_in::KEY, i.id);
        let offline = !on_air.contains(&i.id) && s.ondemand.status(&key).is_none_or(|r| r.state != "running");
        v.push(Source { offline, ..plain(key.clone(), i.id.clone(), "ndi", "in", key) });
    }
    // Les flux audio annoncés (AES67, Dante en AES67) : reçus à la demande aussi.
    for h in s.sap.heard().into_iter().filter(|h| h.channels.is_some() && !h.group.is_empty()) {
        let key = format!("aes67/{}:{}", h.group, h.port);
        let label = if h.name.is_empty() { format!("{}:{}", h.group, h.port) } else { h.name.clone() };
        v.push(Source {
            key: key.clone(),
            name: label.clone(),
            label,
            logo: None,
            kind: "audio",
            way: "in",
            video: None,
            audio: vec![crate::streams::audio_of(&key)],
            data: None,
            enabled: true,
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        });
    }
    let given = meta::shared(&s.data_dir);
    // Les sources AES67 actives mais plus vues (une annonce SAP qui manque) : toujours là pour les
    // applis, reçues dès qu'elles reviennent.
    for (key, m) in given.iter().filter(|(k, m)| k.starts_with("aes67/") && m.enabled == Some(true)) {
        if v.iter().any(|x| &x.key == key) {
            continue;
        }
        let name = key.split_once('/').map(|x| x.1).unwrap_or(key).to_string();
        let name = sdp_name(&m.sdp).unwrap_or(name);
        v.push(Source {
            key: key.clone(),
            name: name.clone(),
            label: name,
            logo: None,
            kind: "audio",
            way: "in",
            video: None,
            audio: vec![crate::streams::audio_of(key)],
            data: None,
            enabled: true,
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        });
    }
    // Les flux MXL écrits par les applis (que le Core ne connaît pas autrement).
    v.extend(app_flows(s, &v));
    // Les sorties des plugins : le flux de chacun de leurs canaux (« Air · Player A »), à la place
    // du flux d'appli qui est le même.
    let apps: Vec<(String, String, String)> = s.apps.all().iter().map(|a| (a.manifest.id.clone(), a.manifest.name.clone(), a.manifest.icon.clone())).collect();
    let outs = plugin_outputs(&crate::dests::all(s), &crate::dests::flows_known(), &v, &apps, &crate::dests::channel_name_known);
    with_outputs(&mut v, outs);
    // Ce qu'on a donné dans le Core : libellé, logo, état.
    for src in &mut v {
        if state_in_meta(&src.key) {
            src.enabled = given.get(&src.key).and_then(|m| m.enabled).unwrap_or(default_on(&src.key));
        }
        if let Some(m) = given.get(&src.key) {
            if !m.label.is_empty() {
                src.label = m.label.clone();
            }
            if !m.logo.is_empty() {
                src.logo = Some(m.logo.clone());
            }
        }
    }
    // Le flux encodé de chacune : celui d'origine d'un flux réseau, sinon celui du Core.
    let taped = crate::studios::taped(s);
    for src in &mut v {
        if let Some(id) = src.key.strip_prefix("stream-in/") {
            src.relay =
                streams.inputs.iter().find(|i| i.id == id && i.enabled && i.relay && i.relay_port != 0).map(|i| format!("tcp://127.0.0.1:{}", i.relay_port));
            // Son aperçu, quand le ffmpeg qui la reçoit le sort (pas un flux à plusieurs programmes).
            let st = s.streams.input_status(id);
            if src.relay.is_some() && st.as_ref().is_some_and(|st| st.proxy) {
                src.proxy = s.relays.proxy_url(&s.data_dir, &src.key);
            }
            src.raw = crate::streams::tap::url(&src.key);
            src.settling = src.enabled && st.as_ref().is_none_or(crate::streams::engine::InputStatus::unsettled);
        } else if relay::eligible(src) || (taped.contains(&src.key) && src.enabled && !src.disconnected && src.video.is_some()) {
            src.relay = s.relays.url(&s.data_dir, &src.key);
            src.proxy = s.relays.proxy_url(&s.data_dir, &src.key);
        }
    }
    // Ce qui est reçu d'abord (ce qu'on vérifie le plus souvent).
    v.sort_by_key(|s| s.way != "in");
    v
}

/// La clé de la sortie d'un plugin (un de ses canaux) : `plugin/<plugin>/<canal>`.
pub fn output_key(plugin: &str, channel: &str) -> String {
    format!("plugin/{plugin}/{channel}")
}

/// Le plugin et le canal d'une clé de sortie de plugin.
pub fn output_of_key(key: &str) -> Option<(&str, &str)> {
    key.strip_prefix("plugin/")?.split_once('/').filter(|(p, _)| !p.is_empty())
}

/// Les sorties des plugins, des sources comme les autres pour les entrées des autres plugins : le
/// flux qu'écrit chaque canal qui l'annonce (`flows`) ou qui a une destination
/// (`flows::graph::mirror_of`), sous le nom
/// « <plugin> · <canal> », le type de son flux, le logo du plugin (une icône `data:`). `apps` :
/// (id, nom, icône) ; `channel_name` : le nom d'un canal, s'il est connu.
pub fn plugin_outputs(
    dests: &[crate::dests::Dest],
    flows: &[crate::dests::ChannelFlow],
    known: &[Source],
    apps: &[(String, String, String)],
    channel_name: &dyn Fn(&str, &str) -> Option<String>,
) -> Vec<Source> {
    let mut seen = std::collections::HashSet::new();
    let mut v = Vec::new();
    let held = dests.iter().filter(|d| !d.plugin.is_empty()).map(|d| (d.plugin.as_str(), d.channel.as_str()));
    for (plugin, channel) in held.chain(flows.iter().map(|c| (c.plugin.as_str(), c.channel.as_str()))) {
        if !seen.insert((plugin, channel)) {
            continue;
        }
        let Some((id, name, icon)) = apps.iter().find(|a| a.0 == plugin) else { continue };
        let Some(flow) = crate::flows::graph::mirror_of(dests, flows, plugin, channel) else { continue };
        // Un flux que le Core connaît (la sortie NDI du plugin, son flux ST 2110, le flux MXL qu'il
        // écrit en ce moment) : ses essences ; sinon son nom, son son à côté (`<flux>/audio`). Un
        // flux annoncé garde toujours son nom, qu'il soit écrit ou pas : la source ne change pas
        // quand il paraît ou s'arrête, ceux qui la lisent la reprennent seuls.
        let says = flows.iter().find(|c| c.plugin == plugin && c.channel == channel);
        let announced = says.is_some();
        let (video, audio) = match crate::flows::source_of(&flow, known).filter(|x| !announced || x.video.is_none()) {
            _ if says.is_some_and(|c| c.audio) => (None, vec![crate::streams::audio_of(&flow)]),
            Some(x) => (x.video.clone(), x.audio.clone()),
            None => (Some(flow.clone()), vec![crate::streams::audio_of(&flow)]),
        };
        let label = match channel {
            "" => name.clone(),
            ch => {
                let announced = || flows.iter().find(|c| c.plugin == plugin && c.channel == ch && !c.name.trim().is_empty()).map(|c| c.name.clone());
                format!("{name} · {}", channel_name(id, ch).or_else(announced).unwrap_or_else(|| ch.to_string()))
            }
        };
        v.push(Source {
            key: output_key(id, channel),
            name: label.clone(),
            label,
            logo: icon.starts_with("data:image/").then(|| icon.clone()),
            kind: if video.is_some() { "mxl" } else { "audio" },
            way: "app",
            video,
            audio,
            data: None,
            enabled: true,
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: Some(name.clone()),
        });
    }
    v
}

/// Ajoute les sorties des plugins aux sources, sans les flux d'appli qu'elles sont déjà (les mêmes
/// flux MXL, écrits par le même plugin ou sans nom d'appli : une seule source).
pub fn with_outputs(v: &mut Vec<Source>, outs: Vec<Source>) {
    let flows = |x: &Source| x.video.iter().chain(x.audio.iter()).map(|n| flow_of(n)).collect::<Vec<_>>();
    let same = |x: &Source| {
        let mine = flows(x);
        outs.iter().any(|o| (x.app.is_none() || x.app == o.app) && flows(o).iter().any(|f| mine.contains(f)))
    };
    v.retain(|x| x.way != "app" || !same(x));
    v.extend(outs);
}

/// Le nom d'un flux d'après son SDP (`s=`).
fn sdp_name(sdp: &str) -> Option<String> {
    sdp.lines().find_map(|l| l.strip_prefix("s=")).map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && x != "-")
}

/// Les sons des flux d'image écrits par les applis (`uuid:<image>` → `uuid:<son>`…), vus à la
/// dernière lecture des sources : une sortie qui envoie l'image d'une appli prend ses sons (ils
/// ne s'appellent pas `<image>/audio`).
static APP_SOUNDS: std::sync::Mutex<Option<std::collections::HashMap<String, Vec<String>>>> = std::sync::Mutex::new(None);

fn note_app_sounds(v: impl Iterator<Item = (String, Vec<String>)>) {
    *APP_SOUNDS.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.filter(|(_, a)| !a.is_empty()).collect());
}

/// Les sons de l'image d'une appli (`uuid:<image>`), si on les connaît.
pub fn app_sounds(video: &str) -> Option<Vec<String>> {
    if !video.starts_with("uuid:") {
        return None;
    }
    APP_SOUNDS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(video).cloned()
}

/// L'identifiant MXL d'un flux de source : son nom Strata, ou `uuid:<id>` (un flux d'appli).
pub fn flow_of(name: &str) -> strata_mxl::Uuid {
    name.strip_prefix("uuid:").and_then(|u| u.parse().ok()).unwrap_or_else(|| strata_mxl::flow_id(name))
}

/// Les flux MXL actifs que les applis écrivent et qu'aucune source connue ne couvre, groupés
/// comme MXL les groupe (l'étiquette de groupe : une image et ses sons).
fn app_flows(s: &crate::state::AppState, known: &[Source]) -> Vec<Source> {
    let Some(mxl) = crate::hardware::mxl_of(s) else { return Vec::new() };
    let mut seen: std::collections::HashSet<strata_mxl::Uuid> = std::collections::HashSet::new();
    for k in known {
        seen.extend(k.video.iter().chain(k.audio.iter()).chain(k.data.iter()).map(|n| flow_of(n)));
    }
    let Ok(dir) = std::fs::read_dir(mxl.domain()) else { return Vec::new() };
    // groupe → (étiquette, image, sons)
    let mut groups: std::collections::BTreeMap<String, (String, Option<String>, Vec<String>)> = Default::default();
    for e in dir.flatten() {
        let path = e.path();
        let Some(id) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".mxl-flow")).and_then(|n| n.parse::<strata_mxl::Uuid>().ok())
        else {
            continue;
        };
        if seen.contains(&id) || !mxl.is_active(id) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path.join("flow_def.json")) else { continue };
        let Ok(def) = serde_json::from_str::<Value>(&text) else { continue };
        let group = app_group(&def);
        let entry = groups.entry(group.clone()).or_insert_with(|| (group.clone(), None, Vec::new()));
        match def["format"].as_str() {
            Some("urn:x-nmos:format:video") if def["media_type"] == "video/v210" => entry.1 = Some(format!("uuid:{id}")),
            Some("urn:x-nmos:format:audio") => entry.2.push(format!("uuid:{id}")),
            _ => {}
        }
    }
    let names: Vec<String> = s.apps.all().iter().map(|a| a.manifest.name.clone()).collect();
    note_app_sounds(groups.values().filter_map(|(_, v, a)| v.clone().map(|v| (v, a.clone()))));
    groups
        .into_values()
        .filter(|(_, v, a)| v.is_some() || !a.is_empty())
        .map(|(label, video, audio)| {
            let first = video.clone().or_else(|| audio.first().cloned()).unwrap_or_default();
            let (app, label) = match split_app(&label, &names) {
                Some((app, flow)) => (Some(app.clone()), format!("{app} · {flow}")),
                None => (None, label),
            };
            Source {
                key: format!("mxl/{}", first.trim_start_matches("uuid:")),
                name: label.clone(),
                label,
                logo: None,
                kind: if video.is_some() { "mxl" } else { "audio" },
                way: "app",
                video,
                audio,
                data: None,
                enabled: true,
                relay: None,
                raw: None,
                proxy: None,
                settling: false,
                sender: None,
                disconnected: false,
                offline: false,
                app,
            }
        })
        .collect()
}

/// Le groupe d'un flux MXL d'appli : une image et ses sons portent le même. Strata écrit
/// `Strata:<libellé>` (`strata_mxl`) : le libellé fait le groupe ; un autre écrivain,
/// `<groupe>:<rôle>` (NMOS) : le groupe. Sans étiquette : le libellé.
fn app_group(def: &Value) -> String {
    let label = def["label"].as_str().unwrap_or("");
    let group = match def["tags"]["urn:x-nmos:tag:grouphint/v1.0"][0].as_str() {
        Some(g) => g.strip_prefix("Strata:").unwrap_or_else(|| g.split(':').next().unwrap_or(g)),
        None => "",
    };
    if group.is_empty() { label } else { group }.trim().to_string()
}

/// Le libellé d'un flux d'appli, « <appli> · <flux> », en deux : `(appli, flux)`. Repli pour
/// une appli qui écrit « <appli> <flux> » : un nom d'appli installée (`apps`) en tête. Une appli
/// installée est rendue sous le nom de sa fiche, que son flux dise « Call » ou « Strata Call ».
pub fn split_app(label: &str, apps: &[String]) -> Option<(String, String)> {
    let short = |a: &str| a.strip_prefix("Strata ").unwrap_or(a).trim().to_string();
    if let Some((app, flow)) = label.split_once(" · ") {
        let (app, flow) = (app.trim(), flow.trim());
        let known = apps.iter().find(|a| short(a).eq_ignore_ascii_case(&short(app)));
        return (!app.is_empty() && !flow.is_empty()).then(|| (known.map_or(app, |a| a.as_str()).to_string(), flow.to_string()));
    }
    apps.iter().find_map(|a| {
        [a.clone(), short(a)].iter().filter(|n| !n.is_empty()).find_map(|n| {
            let head = label.get(..n.len()).filter(|h| h.eq_ignore_ascii_case(n))?;
            let flow = label[head.len()..].strip_prefix(' ')?.trim();
            (!flow.is_empty()).then(|| (a.clone(), flow.to_string()))
        })
    })
}

/// Une source du réseau que le Core reçoit lui-même (NDI, AES67) : la recevoir (encore). Une
/// source inactive n'est reçue que regardée dans le Core (un aperçu), le temps qu'on la regarde.
pub(crate) fn keep_receiving(app: &Shared, src: &Source) {
    let Some(mxl) = crate::hardware::mxl_of(app) else { return };
    let want = if let Some(name) = src.key.strip_prefix("ndi-in/") {
        ondemand::Want::Ndi(name.to_string())
    } else if src.key.starts_with("aes67/") {
        match app.sap.heard().into_iter().find(|h| format!("aes67/{}:{}", h.group, h.port) == src.key) {
            Some(h) => ondemand::Want::Aes67 { sdp: h.sdp, channels: h.channels.unwrap_or(2) },
            // L'annonce manque : le SDP gardé à l'activation.
            None => {
                let sdp = meta::shared(&app.data_dir).get(&src.key).map(|m| m.sdp.clone()).unwrap_or_default();
                if sdp.is_empty() {
                    return;
                }
                let channels = crate::hardware::sap::channels_of(&sdp).unwrap_or(2);
                ondemand::Want::Aes67 { sdp, channels }
            }
        }
    } else {
        return;
    };
    let limits = meta::shared(&app.data_dir).get(&src.key).map(|m| m.limits.clone()).unwrap_or_default();
    app.ondemand.touch(&src.key, want, limits, !src.enabled, mxl, &app.data_dir);
}

/// Les sources du réseau (NDI, AES67) allumées sont reçues en permanence, les autres sont arrêtées.
/// Toutes les 5 s, pour toute la vie du Core.
pub fn keep_active(app: &Shared) {
    let a = app.clone();
    let _ = std::thread::Builder::new().name("sources-on".into()).spawn(move || loop {
        if a.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        usage::sample();
        // Les entrées des plugins relues (la règle s'en sert sans leur demander).
        crate::inputs::taken(&a, &crate::access::Who::core());
        // Les canaux des plugins aussi : ceux qui annoncent leur flux sont des sources.
        crate::dests::refresh_flows(&a);
        // Les flux de chaque plugin, pour les accès des postes.
        crate::stations::refresh(&a);
        crate::studios::adopt(&a);
        let all = sources(&a);
        for src in all.iter().filter(|x| x.enabled && discovered(&x.key)) {
            keep_receiving(&a, src);
        }
        // Coupées : plus reçues (sauf un aperçu demandé dans le Core, qui s'arrête seul).
        a.ondemand.keep_only(|k| all.iter().any(|x| x.key == k && x.enabled));
        // Un relais à l'écoute pour chaque source qu'une appli peut vouloir encodée.
        let wanted: Vec<Source> = all.iter().filter(|x| x.relay.is_some() && !x.key.starts_with("stream-in/")).cloned().collect();
        a.relays.keep(&a, &wanted);
        std::thread::sleep(std::time::Duration::from_secs(5));
    });
}

/// Le détail IP d'une source ST 2110 : chaque flux du groupe (paquets, pertes par réseau,
/// latence de l'émetteur), et l'horloge PTP du serveur.
pub(crate) fn ip_view(s: &crate::state::AppState, src: &Source) -> Value {
    let hw = HardwareConfig::load(&s.data_dir);
    let names: Vec<&String> = src.video.iter().chain(src.audio.iter()).chain(src.data.iter()).collect();
    let flows: Vec<Value> = names
        .iter()
        .filter_map(|n| n.strip_prefix("2110/"))
        .filter_map(|id| hw.flows.iter().find(|f| f.id == id))
        .map(|f| {
            json!({
                "id": f.id,
                "name": f.name,
                "sender": (!f.sender.is_empty()).then_some(&f.sender),
                "standard": f.standard(),
                "essence": f.essence,
                "red": f.red.to_string(),
                "blue": f.blue.map(|b| b.to_string()),
                "io": s.st2110.status_of(&f.id),
            })
        })
        .collect();
    json!({ "flows": flows, "ptp": s.clock.read().ptp, "redundant": hw.network.media_mode == crate::hardware::MediaMode::Redundant })
}

#[cfg(test)]
mod app_flow_tests {
    use super::*;

    #[test]
    fn the_flows_of_each_app_are_their_own_sources() {
        // Écrits par strata_mxl : le libellé fait le groupe (pas « Strata » pour tous).
        let def = |label: &str| json!({ "label": label, "tags": { "urn:x-nmos:tag:grouphint/v1.0": [format!("Strata:{label}")] } });
        assert_eq!(app_group(&def("Air A")), "Air A");
        assert_eq!(app_group(&def("Sound · Régie 1")), "Sound · Régie 1");
        assert_ne!(app_group(&def("Air A")), app_group(&def("Air B")));
        // Un autre écrivain (NMOS : « groupe:rôle ») ; sans étiquette : le libellé.
        assert_eq!(app_group(&json!({ "label": "x", "tags": { "urn:x-nmos:tag:grouphint/v1.0": ["Cam 1:Video 1"] } })), "Cam 1");
        assert_eq!(app_group(&json!({ "label": "Tout seul" })), "Tout seul");
    }

    #[test]
    fn an_app_flow_is_named_app_then_flow() {
        let apps = ["Air".to_string(), "LiveCut".to_string()];
        let s = |l: &str| split_app(l, &apps);
        let p = |a: &str, f: &str| Some((a.to_string(), f.to_string()));
        assert_eq!(s("Sound · Régie 1"), p("Sound", "Régie 1"));
        assert_eq!(s("Graphics · Ch 1 · Clean"), p("Graphics", "Ch 1 · Clean"));
        // Repli : « <appli> <flux> », l'appli installée en tête.
        assert_eq!(s("Air A"), p("Air", "A"));
        assert_eq!(s("livecut prog"), p("LiveCut", "prog"));
        assert_eq!(s("Airport"), None);
        assert_eq!(s("Air"), None);
        assert_eq!(s("Programme"), None);
    }

    #[test]
    fn a_flow_named_without_strata_is_still_its_plugin_s() {
        let apps = ["Strata Call".to_string(), "Strata Probe".to_string()];
        let s = |l: &str| split_app(l, &apps);
        let p = |a: &str, f: &str| Some((a.to_string(), f.to_string()));
        assert_eq!(s("Call 2"), p("Strata Call", "2"));
        assert_eq!(s("Strata Call 2"), p("Strata Call", "2"));
        assert_eq!(s("Probe · Test"), p("Strata Probe", "Test"));
        assert_eq!(s("Strata Probe · Test"), p("Strata Probe", "Test"));
        assert_eq!(s("Caller 2"), None);
        // Le flux de Probe, annoncé par son canal : une seule source, celle de sa sortie.
        let mut v = vec![app_flow("Strata Probe · Test", Some("Strata Probe"), "probe/test")];
        let says = [crate::dests::ChannelFlow {
            plugin: "probe".into(),
            channel: "test".into(),
            name: "Test".into(),
            flow: "probe/test".into(),
            idle: false,
            audio: false,
        }];
        let ids = [("probe".to_string(), "Strata Probe".to_string(), String::new())];
        let outs = plugin_outputs(&[], &says, &v, &ids, &|_, _| None);
        with_outputs(&mut v, outs);
        assert_eq!(v.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), ["plugin/probe/test"]);
    }

    fn dest(id: &str, kind: &'static str, plugin: &str, channel: &str, source: &str, own: &str) -> crate::dests::Dest {
        crate::dests::Dest {
            id: id.into(),
            kind,
            name: id.into(),
            plugin: plugin.into(),
            channel: channel.into(),
            source: source.into(),
            enabled: true,
            audio_only: false,
            own: own.into(),
        }
    }

    fn app_flow(label: &str, app: Option<&str>, flow: &str) -> Source {
        let id = flow_of(flow);
        Source {
            key: format!("mxl/{id}"),
            label: label.into(),
            name: label.into(),
            logo: None,
            kind: "mxl",
            way: "app",
            video: Some(format!("uuid:{id}")),
            audio: vec![format!("uuid:{}", flow_of(&format!("{flow}/audio")))],
            data: None,
            enabled: true,
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: app.map(str::to_string),
        }
    }

    #[test]
    fn the_output_of_a_plugin_is_a_source() {
        let apps = [
            ("air".to_string(), "Air".to_string(), "data:image/svg+xml;base64,PHN2Zy8+".to_string()),
            ("gfx".to_string(), "Graphics".to_string(), "layers".to_string()),
        ];
        let names = |p: &str, c: &str| (p == "air").then(|| format!("Player {c}"));
        let dests = vec![
            // Player A : la sortie NDI qu'il a lancée avec son flux ; Player B : rien encore.
            dest("ndi:pgm", "ndi", "air", "A", "air/A", "ndi-out/pgm"),
            dest("sdi:c0/1", "sdi", "air", "A", "air/A", "sdi-out/c0/1"),
            dest("ndi:b", "ndi", "air", "B", "", "ndi-out/b"),
            // Graphics : sa sortie ST 2110 seule, son flux est celui du sender.
            dest("2110:pgm", "2110", "gfx", "pgm", "", "2110/v1"),
            dest("yt", "stream", "", "", "pattern/bars", "stream-out/yt"),
        ];
        let sender = Source {
            key: "2110out/pgm".into(),
            kind: "2110",
            way: "out",
            video: Some("2110/v1".into()),
            audio: vec!["2110/a1".into()],
            ..app_flow("PGM", None, "x")
        };
        let mut v = vec![app_flow("Air A", None, "air/A"), app_flow("Multiview · Mosaïque", Some("Multiview"), "mv/1"), sender];
        let outs = plugin_outputs(&dests, &[], &v, &apps, &names);
        let keys: Vec<&str> = outs.iter().map(|x| x.key.as_str()).collect();
        assert_eq!(keys, ["plugin/air/A", "plugin/air/B", "plugin/gfx/pgm"], "one per channel with a destination");
        let a = &outs[0];
        assert_eq!((a.label.as_str(), a.app.as_deref(), a.way, a.kind), ("Air · Player A", Some("Air"), "app", "mxl"));
        assert_eq!(a.logo.as_deref(), Some(apps[0].2.as_str()), "the plugin's logo");
        // Le flux qu'Air écrit : celui que le Core voit (par son flux MXL), avec son son.
        assert_eq!((a.video.clone(), a.audio.clone()), (v[0].video.clone(), v[0].audio.clone()));
        // Player B envoie le flux de sa sortie NDI ; Graphics, celui de son sender (ses sons).
        assert_eq!((outs[1].video.as_deref(), outs[1].audio.clone()), (Some("ndi-out/b"), vec!["ndi-out/b/audio".to_string()]));
        assert_eq!((outs[2].video.as_deref(), outs[2].audio.clone(), outs[2].logo.clone()), (Some("2110/v1"), vec!["2110/a1".to_string()], None));
        assert_eq!(outs[2].label, "Graphics · pgm", "a channel not read yet: its id");
        assert_eq!(output_of_key("plugin/air/A"), Some(("air", "A")));
        assert_eq!(output_of_key("plugin/air/"), Some(("air", "")));
        assert_eq!(output_of_key("mxl/x"), None);
        // « Air A » est Player A : une seule source ; la mosaïque reste.
        with_outputs(&mut v, outs);
        let keys: Vec<&str> = v.iter().map(|x| x.key.as_str()).collect();
        assert!(!keys.contains(&format!("mxl/{}", flow_of("air/A")).as_str()));
        assert!(keys.contains(&format!("mxl/{}", flow_of("mv/1")).as_str()) && keys.contains(&"plugin/air/A"));
        // Une destination qui envoie le flux d'Air (par son nom) : Player A.
        assert_eq!(crate::flows::source_of("air/A", &v).map(|x| x.key.as_str()), Some("plugin/air/A"));
    }

    #[test]
    fn a_channel_that_says_its_flow_is_a_source_without_a_destination() {
        let apps = [("air".to_string(), "Air".to_string(), "clapperboard".to_string())];
        let says = |ch: &str, flow: &str| crate::dests::ChannelFlow {
            plugin: "air".into(),
            channel: ch.into(),
            name: format!("Player {ch}"),
            flow: flow.into(),
            idle: false,
            audio: false,
        };
        let gone = crate::dests::ChannelFlow { plugin: "gone".into(), ..says("A", "gone/A") };
        let flows = [says("A", "air/A"), says("B", "air/B"), gone];
        let dests = [dest("ndi:pgm", "ndi", "air", "A", "air/A", "ndi-out/pgm")];
        let mut v = vec![app_flow("Air B", None, "air/B")];
        let outs = plugin_outputs(&dests, &flows, &v, &apps, &|_, _| None);
        let keys: Vec<&str> = outs.iter().map(|x| x.key.as_str()).collect();
        assert_eq!(keys, ["plugin/air/A", "plugin/air/B"], "one per channel; not an uninstalled plugin's");
        assert_eq!(outs[1].label, "Air · Player B");
        assert_eq!(outs[1].video.as_deref(), Some("air/B"), "the same whether it is written or not");
        with_outputs(&mut v, outs);
        assert_eq!(v.len(), 2, "one source for Player B");
        // Il n'écrit pas encore : son flux par son nom.
        let outs = plugin_outputs(&[], &flows, &[], &apps, &|_, _| None);
        assert_eq!((outs[1].video.as_deref(), outs[1].audio.clone()), (Some("air/B"), vec!["air/B/audio".to_string()]));
        // Un plugin qui n'a que du son (Sound) : une source sans image, une seule avec son flux écrit.
        let sound = [crate::dests::ChannelFlow { audio: true, ..says("A", "air/A") }];
        let outs = plugin_outputs(&[], &sound, &[], &apps, &|_, _| None);
        assert_eq!((outs[0].kind, outs[0].video.clone(), outs[0].audio.clone()), ("audio", None, vec!["air/A/audio".to_string()]));
        let mut v = vec![Source { video: None, audio: vec![format!("uuid:{}", flow_of("air/A/audio"))], ..app_flow("Air · A", Some("Air"), "air/A") }];
        with_outputs(&mut v, outs);
        assert_eq!(v.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), ["plugin/air/A"]);
        // Sans rien annoncer ni destination : pas une source.
        assert!(plugin_outputs(&[], &[], &[], &apps, &|_, _| None).is_empty());
    }

    #[test]
    fn an_output_sending_an_app_picture_takes_its_sounds() {
        let (v, a) = ("uuid:11111111-2222-4333-8444-555555555555", "uuid:66666666-7777-4888-8999-aaaaaaaaaaaa");
        note_app_sounds([(v.to_string(), vec![a.to_string()])].into_iter());
        assert_eq!(app_sounds(v), Some(vec![a.to_string()]));
        assert_eq!(HardwareConfig::default().feed_sounds(v), [a], "not <image>/audio: its own sound flow");
        assert_eq!(app_sounds("pattern/bars"), None);
        assert_eq!(HardwareConfig::default().feed_sounds("pattern/bars"), ["pattern/bars/audio"]);
    }
}

#[cfg(test)]
mod unplugged_tests {
    use super::*;
    use crate::hardware::Flow;

    #[test]
    fn a_receiver_cut_by_nmos_stays_listed_but_one_switched_off_here_does_not() {
        let rx = Flow { direction: Direction::Input, red: "239.1.1.1:5004".parse().unwrap(), ..Flow::default() };
        let cut = Flow { enabled: false, set_by: "nmos".into(), ..rx.clone() };
        assert!(unplugged(&cut));
        // Coupé par quelqu'un dans le Core, ou jamais branché : pas gardé.
        assert!(!unplugged(&Flow { set_by: "damien".into(), ..cut.clone() }));
        assert!(!unplugged(&Flow { enabled: false, set_by: "nmos".into(), ..Flow::default() }));
        // Branché : listé comme toujours, pas « débranché ».
        assert!(!unplugged(&Flow { enabled: true, ..cut }));
    }

    #[test]
    fn an_audio_only_receiver_is_a_sound_source() {
        let a = |id: &str| Flow {
            id: id.into(),
            name: "ODIN".into(),
            group: "odin".into(),
            direction: Direction::Input,
            essence: Essence::Audio,
            red: "239.69.0.10:5004".parse().unwrap(),
            ..Flow::default()
        };
        let hw = HardwareConfig { flows: vec![a("odin"), a("odin-audio2")], ..HardwareConfig::default() };
        let v = st2110_sources(&hw);
        assert_eq!(v.len(), 1);
        let s = &v[0];
        assert_eq!((s.key.as_str(), s.kind, s.way, s.label.as_str()), ("2110in/odin", "audio", "in", "ODIN"));
        assert_eq!((s.video.as_deref(), s.data.as_deref()), (None, None));
        assert_eq!(s.audio, vec!["2110/odin".to_string(), "2110/odin-audio2".to_string()]);
        // Pas de relais d'image pour lui.
        assert!(!relay::eligible(s));
    }
}
