//! Les destinations du Core et ce qui les alimente : les flux réseau envoyés (Flux › IP), les
//! destinations NDI, les sorties des cartes SDI et les flux ST 2110 envoyés (un par flux : sa vidéo,
//! ou son premier son quand il n'a pas d'image).
//!
//! Une destination est alimentée par un plugin ou par une source du serveur. Le plugin se choisit
//! dans ses réglages (Réglages › le plugin › Flux) : chacun de ses canaux (un player, un canal
//! d'habillage…) prend ses sorties parmi toutes celles du serveur ; la prendre la lui réserve, la
//! retirer la libère. Le plugin est porté par la destination elle-même (`plugin` dans ses
//! réglages), son canal par `<données>/dest-channels.json` ; lui seul la lance et l'arrête
//! (`/api/apps/<id>/destinations`). Sinon elle envoie la source choisie dans sa fenêtre (Flux), en
//! continu.
//!
//! L'interrupteur d'une destination (`PUT /api/flows/enable`, voir `flows::rule`) : allumée, elle
//! bascule sans coupure d'une source à l'autre, et envoie du noir sans source ; coupée, rien n'en
//! sort. Le Routage l'allume en y reliant un signal et la coupe en la déliant (`flows::graph`), ou
//! quand ce qu'elle envoyait est supprimé. Réserver une sortie SDI ou ST 2110 à un plugin (hors du
//! Routage) l'allume : il ne touche pas à son interrupteur.
//!
//! Verrou : quand le plugin réservé s'en sert (il tourne et l'a lancée, ou écrit son flux), on ne
//! change plus ce qui l'alimente sans le confirmer ; on peut toujours la couper (son interrupteur).
//!
//! Identifiants : `<id>` (flux réseau), `ndi:<id>`, `sdi:<carte>/<n>`, `2110:<flux>`.
//!
//! Les canaux d'un plugin : `[outputs] channels` de sa fiche, lus chez lui. Ce qu'un canal y dit
//! envoyer déjà (`outputs`) est repris quand la sortie lui est réservée sans canal (les réservations
//! d'avant les canaux) : rien ne change à l'antenne.
//!
//! Avant, la réservation était dans les réglages des plugins (`outputs` de `app-config.json`, leur
//! onglet Accès) et un plugin pouvait créer ses propres destinations : `migrate` reporte les deux
//! sur les destinations, une fois, au démarrage.
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::SocketAddr;

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    hardware::{Direction, Essence, Function, HardwareConfig},
    state::{AppState, Shared},
    streams::StreamsConfig,
};

/// Une destination, quel que soit son type.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Dest {
    pub id: String,
    /// `stream`, `ndi`, `sdi` ou `2110`.
    pub kind: &'static str,
    pub name: String,
    /// Le plugin à qui elle est réservée ; vide : elle envoie `source`.
    pub plugin: String,
    /// Le canal du plugin qui l'a prise ; vide : aucun (une réservation d'avant les canaux).
    pub channel: String,
    /// Ce qui part : la source choisie, ou celle que le plugin a donnée en la lançant.
    pub source: String,
    pub enabled: bool,
    /// Sans image : un flux ST 2110 son seul.
    pub audio_only: bool,
    /// Le flux que le plugin écrit lui-même pour elle.
    #[serde(skip)]
    pub own: String,
}

/// Les flux ST 2110 envoyés, un par groupe : sa vidéo, ou son premier son quand il n'a pas d'image.
pub fn st2110_senders(hw: &HardwareConfig) -> impl Iterator<Item = &crate::hardware::Flow> {
    let sent = |f: &&crate::hardware::Flow| f.direction == Direction::Output;
    hw.flows
        .iter()
        .enumerate()
        .filter(move |(i, f)| {
            sent(f)
                && match f.essence {
                    Essence::Video => true,
                    Essence::Audio => {
                        let g = f.group_key();
                        let same = |x: &&crate::hardware::Flow| sent(x) && x.group_key() == g;
                        !hw.flows.iter().any(|x| same(&x) && x.essence == Essence::Video)
                            && !hw.flows[..*i].iter().any(|x| same(&x) && x.essence == Essence::Audio)
                    }
                    Essence::Data => false,
                }
        })
        .map(|(_, f)| f)
}

/// Toutes les destinations de ces réglages.
pub fn list_of(streams: &StreamsConfig, hw: &HardwareConfig) -> Vec<Dest> {
    let mut v: Vec<Dest> = streams
        .outputs
        .iter()
        .map(|o| Dest {
            id: o.id.clone(),
            kind: "stream",
            name: o.name.clone(),
            plugin: o.plugin.clone(),
            channel: String::new(),
            source: o.source.trim().to_string(),
            enabled: o.enabled,
            audio_only: false,
            own: crate::streams::output_flow(&o.id),
        })
        .collect();
    for o in &hw.ndi_outputs {
        v.push(Dest {
            id: format!("ndi:{}", o.id),
            kind: "ndi",
            name: o.name.clone(),
            plugin: o.plugin.clone(),
            channel: String::new(),
            source: o.source.trim().to_string(),
            enabled: o.enabled,
            audio_only: false,
            own: crate::hardware::ndi_out::out_flow(&o.id),
        });
    }
    for c in &hw.cards {
        for (i, k) in c.connectors.iter().enumerate().filter(|(_, k)| k.function == Function::Output) {
            let n = i + 1;
            let name = if k.name.is_empty() { format!("{} · SDI {n}", c.label()) } else { format!("{} · SDI {n} · {}", c.label(), k.name) };
            v.push(Dest {
                id: format!("sdi:{}/{n}", c.id),
                kind: "sdi",
                name,
                plugin: k.plugin.clone(),
                channel: String::new(),
                source: k.source.trim().to_string(),
                enabled: !k.off,
                audio_only: false,
                own: format!("sdi-out/{}/{n}", c.id),
            });
        }
    }
    for f in st2110_senders(hw) {
        let g = f.group_key();
        let on = hw.flows.iter().any(|x| x.direction == Direction::Output && x.group_key() == g && x.enabled);
        v.push(Dest {
            id: crate::hardware::st2110_dest(g),
            kind: "2110",
            name: f.name.clone(),
            plugin: f.plugin.clone(),
            channel: String::new(),
            source: f.feed.trim().to_string(),
            enabled: on,
            audio_only: f.essence == Essence::Audio,
            own: format!("2110/{}", f.id),
        });
    }
    v
}

pub fn all(s: &AppState) -> Vec<Dest> {
    seen(with_channels(usable(s, &StreamsConfig::load(&s.data_dir), &HardwareConfig::load(&s.data_dir)), &given(&s.data_dir)))
}

/// Les destinations de ces réglages qui peuvent servir : sans les sorties NDI quand NDI est coupé
/// (Réglages › Fonctions) ; gardées dans les réglages, elles reviennent avec lui.
pub fn usable(s: &AppState, streams: &StreamsConfig, hw: &HardwareConfig) -> Vec<Dest> {
    let ndi = s.features.on(crate::features::NDI);
    list_of(streams, hw).into_iter().filter(|d| ndi || d.kind != "ndi").collect()
}

/// Vide ce qui alimente ces destinations (une source ou une sortie supprimée), même tenues par un
/// plugin ou cachées ; rend celles qui n'ont plus rien (pas tenues par un plugin).
pub fn cut(s: &AppState, which: &dyn Fn(&Dest) -> bool) -> Result<Vec<String>, (StatusCode, String)> {
    let hit: Vec<Dest> = list_of(&StreamsConfig::load(&s.data_dir), &HardwareConfig::load(&s.data_dir)).into_iter().filter(|d| which(d)).collect();
    for d in &hit {
        // Tenue par un plugin, elle le reste : elle n'a plus rien à envoyer.
        write_feed(s, d, if d.plugin.is_empty() { Feed::None } else { Feed::Plugin(d.plugin.clone()) })?;
    }
    Ok(hit.into_iter().filter(|d| d.plugin.is_empty()).map(|d| d.id).collect())
}

/// Sans les sorties SDI d'une carte qui n'est plus vue : cachées, gardées dans les réglages.
fn seen(mut v: Vec<Dest>) -> Vec<Dest> {
    let cards = crate::hardware::seen_cards();
    v.retain(|d| d.kind != "sdi" || d.id.trim_start_matches("sdi:").rsplit_once('/').is_some_and(|(card, _)| cards.contains(card)));
    v
}

pub fn find(s: &AppState, id: &str) -> Option<Dest> {
    all(s).into_iter().find(|d| d.id == id)
}

/// Le plugin à qui cette destination est réservée.
pub fn plugin_of(s: &AppState, id: &str) -> Option<String> {
    find(s, id).map(|d| d.plugin).filter(|p| !p.is_empty())
}

/// Une sortie prise par un plugin installé : « Nom · canal » (le nom seul sans canal) ; None : libre,
/// ou son plugin n'est plus installé.
pub fn taken_by(s: &AppState, id: &str) -> Option<String> {
    let d = find(s, id)?;
    let name = s.apps.get(&d.plugin).filter(|_| !d.plugin.is_empty())?.manifest.name;
    Some(if d.channel.is_empty() { name } else { format!("{name} · {}", channel_name(s, &d.plugin, &d.channel)) })
}

/// Une source sur une sortie prise par un plugin installé : refusée (409), avec le plugin et son
/// canal. Toutes les routes qui y routent une source passent par là.
pub fn refuse_if_taken(s: &AppState, id: &str) -> Result<(), (StatusCode, String)> {
    match taken_by(s, id) {
        Some(who) => {
            let name = who.split(" · ").next().unwrap_or(&who).to_string();
            Err((StatusCode::CONFLICT, format!("this destination is reserved for {who} (Settings › {name} › Flows)")))
        }
        None => Ok(()),
    }
}

/// Les destinations réservées à ce plugin.
pub fn reserved_for(s: &AppState, app: &str) -> Vec<Dest> {
    all(s).into_iter().filter(|d| d.plugin == app).collect()
}

/// Le plugin tourne-t-il ? (Lancé par le Core, ou lancé à part et actif.)
pub(crate) fn alive(s: &AppState, app: &str) -> bool {
    s.apps.get(app).is_some_and(|a| a.active && (a.manifest.run.is_none() || s.supervisor.running().iter().any(|x| x == app)))
}

/// Le plugin réservé s'en sert : il tourne, et l'a lancée (allumée, une source donnée) ou écrit son
/// flux. Coupée (interrupteur), elle ne l'est plus : on peut la donner à un autre.
pub fn used(s: &AppState, d: &Dest, mxl: Option<&strata_mxl::Mxl>) -> bool {
    !d.plugin.is_empty() && alive(s, &d.plugin) && ((d.enabled && !d.source.is_empty()) || mxl.is_some_and(|m| m.is_active(crate::sources::flow_of(&d.own))))
}

/// Le plugin peut-il alimenter cette destination (d'après `[outputs]` de sa fiche) ?
pub fn fits(m: &strata_core::manifest::AppManifest, d: &Dest) -> bool {
    m.outputs.as_ref().is_some_and(|o| o.feeds(d.kind, d.audio_only))
}

/// Ce qui alimente une destination.
#[derive(Debug, Clone, PartialEq)]
pub enum Feed {
    /// Réservée à ce plugin : elle attend qu'il la lance.
    Plugin(String),
    /// Cette source du serveur, en continu.
    Source(String),
    /// Rien : libre.
    None,
}

/// Une source du serveur acceptable (`pattern/<id>`, `sdi/<carte>/<n>`…) ; une source NDI garde
/// son nom NDI (`ndi-in/MACHINE (Caméra 1)` : espaces, parenthèses, accents).
fn valid_source(x: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_/:.".contains(c);
    let ndi = x.strip_prefix("ndi-in/").is_some_and(|n| !n.trim().is_empty() && !n.chars().any(char::is_control));
    !x.is_empty() && x.len() <= 200 && (ndi || x.chars().all(plain))
}

/// Change ce qui alimente une destination. Refusé quand son plugin s'en sert.
pub fn set_feed(s: &AppState, id: &str, feed: Feed) -> Result<(), (StatusCode, String)> {
    set_feed_with(s, id, feed, false)
}

/// Comme [`set_feed`] ; `force` : même quand son plugin s'en sert (on la lui reprend).
pub fn set_feed_with(s: &AppState, id: &str, feed: Feed, force: bool) -> Result<(), (StatusCode, String)> {
    let d = find(s, id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
    let same = match &feed {
        Feed::Plugin(p) => d.plugin == *p,
        Feed::Source(x) => d.plugin.is_empty() && d.source == *x,
        Feed::None => d.plugin.is_empty() && d.source.is_empty(),
    };
    if same {
        return Ok(());
    }
    if !force && used(s, &d, crate::hardware::mxl_of(s).as_deref()) {
        let name = s.apps.get(&d.plugin).map_or(d.plugin.clone(), |a| a.manifest.name);
        return Err((StatusCode::CONFLICT, format!("this destination is used by {name}")));
    }
    match &feed {
        Feed::Plugin(p) => {
            let a = s.apps.get(p).ok_or_else(|| bad(format!("no such plugin: {p}")))?;
            if !fits(&a.manifest, &d) {
                return Err(bad(format!("{} cannot feed this destination", a.manifest.name)));
            }
        }
        Feed::Source(x) => {
            if !valid_source(x) {
                return Err(bad("bad source"));
            }
            if *x == d.own || (d.kind == "2110" && is_own_2110(s, &d, x)) {
                return Err(bad("a destination cannot send itself"));
            }
        }
        Feed::None => {}
    }
    write_feed(s, &d, feed)
}

/// Écrit ce qui alimente une destination, sans rien vérifier ; son canal est oublié.
fn write_feed(s: &AppState, d: &Dest, feed: Feed) -> Result<(), (StatusCode, String)> {
    let (plugin, source) = match feed {
        Feed::Plugin(p) => (p, String::new()),
        Feed::Source(x) => (String::new(), x),
        Feed::None => (String::new(), String::new()),
    };
    let id = d.id.as_str();
    if d.kind == "stream" {
        let _w = crate::streams::write_lock();
        let mut cfg = StreamsConfig::load(&s.data_dir);
        let o = cfg.outputs.iter_mut().find(|o| o.id == id).ok_or_else(|| bad("no such destination"))?;
        o.source = source.clone();
        o.plugin = plugin.clone();
        cfg.save(&s.data_dir).map_err(bad)?;
        drop(_w);
        crate::streams::reconcile(s);
    } else {
        {
            let _w = crate::hardware::write_lock();
            let mut hw = HardwareConfig::load(&s.data_dir);
            apply(&mut hw, id, &plugin, &source)?;
            strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &hw, false)
                .map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
        }
        crate::hardware::reconcile_inputs(s);
    }
    forget_channel(s, id);
    Ok(())
}

/// Active ou désactive une destination (son interrupteur ; une sortie SDI désactivée est coupée) ;
/// rend l'état d'avant. Même réservée à un plugin : une coupure doit toujours passer.
pub fn set_enabled(s: &Shared, id: &str, on: bool) -> Result<bool, (StatusCode, String)> {
    let d = find(s, id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
    if d.enabled == on {
        return Ok(on);
    }
    if d.kind == "stream" {
        let _w = crate::streams::write_lock();
        let mut cfg = StreamsConfig::load(&s.data_dir);
        let o = cfg.outputs.iter_mut().find(|o| o.id == id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
        o.enabled = on;
        if on {
            crate::loadtest::plan::check_core(s, None, Some(&cfg), &[])?;
        }
        cfg.save(&s.data_dir).map_err(bad)?;
        drop(_w);
        crate::streams::reconcile(s);
    } else {
        {
            let _w = crate::hardware::write_lock();
            let mut hw = HardwareConfig::load(&s.data_dir);
            switch(&mut hw, id, on)?;
            if on {
                crate::loadtest::plan::check_core(s, Some(&hw), None, &[])?;
            }
            strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &hw, false)
                .map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
        }
        crate::hardware::reconcile_inputs(s);
        crate::hardware::sap::apply(s);
    }
    Ok(d.enabled)
}

/// L'interrupteur d'une sortie NDI, SDI (`off`) ou ST 2110 (toutes ses essences), sans
/// l'enregistrer.
fn switch(hw: &mut HardwareConfig, id: &str, on: bool) -> Result<(), (StatusCode, String)> {
    let missing = || (StatusCode::NOT_FOUND, "no such destination".to_string());
    if let Some(n) = id.strip_prefix("ndi:") {
        hw.ndi_outputs.iter_mut().find(|o| o.id == n).ok_or_else(missing)?.enabled = on;
    } else if let Some(rest) = id.strip_prefix("sdi:") {
        let (card, n) = rest.rsplit_once('/').ok_or_else(missing)?;
        let n: usize = n.parse().map_err(|_| missing())?;
        let k = hw
            .cards
            .iter_mut()
            .find(|c| c.id == card)
            .and_then(|c| c.connectors.get_mut(n.saturating_sub(1)))
            .filter(|k| k.function == Function::Output)
            .ok_or_else(missing)?;
        k.off = !on;
    } else if let Some(g) = id.strip_prefix("2110:") {
        let mut found = false;
        for f in hw.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.group_key() == g) {
            f.enabled = on;
            found = true;
        }
        if !found {
            return Err(missing());
        }
    } else {
        return Err(missing());
    }
    Ok(())
}

/// Un flux du même flux ST 2110 envoyé : il s'enverrait lui-même.
fn is_own_2110(s: &AppState, d: &Dest, x: &str) -> bool {
    let g = d.id.trim_start_matches("2110:");
    HardwareConfig::load(&s.data_dir).flows.iter().any(|f| f.direction == Direction::Output && f.group_key() == g && x == format!("2110/{}", f.id))
}

/// Règle le plugin et la source d'une sortie NDI, SDI ou ST 2110, sans l'enregistrer.
fn apply(hw: &mut HardwareConfig, id: &str, plugin: &str, source: &str) -> Result<(), (StatusCode, String)> {
    if let Some(n) = id.strip_prefix("ndi:") {
        let o = hw.ndi_outputs.iter_mut().find(|o| o.id == n).ok_or_else(|| bad("no such NDI destination"))?;
        o.plugin = plugin.to_string();
        o.source = source.to_string();
        o.key.clear();
    } else if let Some(rest) = id.strip_prefix("sdi:") {
        let (card, n) = rest.rsplit_once('/').ok_or_else(|| bad("no such SDI output"))?;
        let n: usize = n.parse().map_err(|_| bad("no such SDI output"))?;
        let k = hw
            .cards
            .iter_mut()
            .find(|c| c.id == card)
            .and_then(|c| c.connectors.get_mut(n.saturating_sub(1)))
            .filter(|k| k.function == Function::Output)
            .ok_or_else(|| bad("no such SDI output"))?;
        // Réservée à un plugin : allumée, il l'alimente quand il veut (il ne touche pas à son
        // interrupteur, comme il le fait pour une sortie réseau ou NDI).
        k.off &= plugin.is_empty();
        k.plugin = plugin.to_string();
        k.source = source.to_string();
        k.key.clear();
    } else if let Some(g) = id.strip_prefix("2110:") {
        let mut found = false;
        for f in hw.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.group_key() == g) {
            f.enabled |= !plugin.is_empty();
            f.plugin = plugin.to_string();
            f.feed = source.to_string();
            found = true;
        }
        if !found {
            return Err(bad("no such ST 2110 flow"));
        }
    } else {
        return Err(bad("no such destination"));
    }
    Ok(())
}

// ---------- Ce qui était ailleurs ----------

/// Reporte sur les destinations, une fois, au démarrage :
/// - les destinations qu'un plugin avait créées lui-même (`app`) : réservées à lui, elles envoient
///   le flux qu'il écrit pour elles ;
/// - les réservations des réglages des plugins (`outputs`, leur ancien onglet Accès) : la
///   destination porte le plugin. Réservée à deux plugins (un flux réseau pouvait l'être) : au
///   premier, l'autre est noté dans le journal.
pub fn migrate(s: &AppState) {
    let confs = crate::appconf::all(&s.data_dir);
    let wanted: Vec<(String, String)> = confs.iter().flat_map(|(app, c)| c.outputs.iter().map(move |id| (app.clone(), id.clone()))).collect();
    let _ws = crate::streams::write_lock();
    let _wh = crate::hardware::write_lock();
    let mut streams = StreamsConfig::load(&s.data_dir);
    let mut hw = HardwareConfig::load(&s.data_dir);
    let (streams_changed, hw_changed) = carry_over(&mut streams, &mut hw, &wanted);
    if streams_changed {
        if let Err(e) = streams.save(&s.data_dir) {
            tracing::warn!("destinations : impossible d'enregistrer les flux réseau : {e}");
            return;
        }
    }
    if hw_changed {
        if let Err(e) = strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &hw, false) {
            tracing::warn!("destinations : impossible d'enregistrer les réglages du matériel : {e}");
            return;
        }
    }
    drop((_ws, _wh));
    // Reportées : plus rien dans les réglages des plugins.
    for (app, c) in &confs {
        if !c.outputs.is_empty() {
            if let Err(e) = crate::appconf::clear_outputs(&s.data_dir, app) {
                tracing::warn!("{app} : {e}");
            }
        }
    }
    if streams_changed || hw_changed {
        tracing::info!("destinations : réservations reportées sur les destinations");
        crate::streams::reconcile(s);
    }
}

/// Le report lui-même, sur des réglages chargés : (flux réseau changés, matériel changé).
fn carry_over(streams: &mut StreamsConfig, hw: &mut HardwareConfig, wanted: &[(String, String)]) -> (bool, bool) {
    let (mut sc, mut hc) = (false, false);
    for o in &mut streams.outputs {
        if let Some(app) = o.app.take() {
            if o.plugin.is_empty() {
                o.plugin = app;
            }
            if o.source.trim().is_empty() {
                o.source = crate::streams::output_flow(&o.id);
            }
            sc = true;
        }
    }
    for o in &mut hw.ndi_outputs {
        if let Some(app) = o.app.take() {
            if o.plugin.is_empty() {
                o.plugin = app;
            }
            if o.source.trim().is_empty() {
                o.source = crate::hardware::ndi_out::out_flow(&o.id);
            }
            hc = true;
        }
    }
    for (app, id) in wanted {
        let current = list_of(streams, hw).into_iter().find(|d| d.id == *id);
        let Some(d) = current else { continue };
        if !d.plugin.is_empty() {
            if d.plugin != *app {
                tracing::warn!("destinations : {id} était réservée à {} et à {app} : gardée pour {}", d.plugin, d.plugin);
            }
            continue;
        }
        if d.kind == "stream" {
            if let Some(o) = streams.outputs.iter_mut().find(|o| o.id == *id) {
                o.plugin = app.clone();
                sc = true;
            }
        } else if let Some(n) = id.strip_prefix("ndi:") {
            if let Some(o) = hw.ndi_outputs.iter_mut().find(|o| o.id == n) {
                o.plugin = app.clone();
                hc = true;
            }
        } else if let Some(rest) = id.strip_prefix("sdi:") {
            let Some((card, n)) = rest.rsplit_once('/') else { continue };
            let Ok(n) = n.parse::<usize>() else { continue };
            if let Some(k) = hw.cards.iter_mut().find(|c| c.id == card).and_then(|c| c.connectors.get_mut(n.saturating_sub(1))) {
                k.plugin = app.clone();
                hc = true;
            }
        } else if let Some(g) = id.strip_prefix("2110:") {
            for f in hw.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.group_key() == g) {
                f.plugin = app.clone();
                hc = true;
            }
        }
    }
    (sc, hc)
}

// ---------- Les canaux des plugins ----------

/// Le canal d'un plugin à qui une destination est donnée.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
struct Given {
    plugin: String,
    channel: String,
}

/// Destination → le canal qui l'a prise (valable tant qu'elle est réservée au même plugin).
type GivenMap = BTreeMap<String, Given>;

/// Une écriture des canaux à la fois.
static GIVEN_LOCK: Mutex<()> = Mutex::new(());

fn given_path(dir: &Path) -> PathBuf {
    dir.join("dest-channels.json")
}

fn given(dir: &Path) -> GivenMap {
    (*crate::cached::json::<GivenMap>(&given_path(dir))).clone()
}

fn save_given(dir: &Path, g: &GivenMap) -> Result<(), (StatusCode, String)> {
    strata_core::files::write_json(&given_path(dir), g, false).map_err(|e| bad(format!("cannot save the channels of the destinations: {e}")))
}

/// Le canal de chaque destination réservée, quand il a été donné au plugin qui la tient.
fn with_channels(mut v: Vec<Dest>, g: &GivenMap) -> Vec<Dest> {
    for d in &mut v {
        if let Some(x) = g.get(&d.id).filter(|x| !d.plugin.is_empty() && x.plugin == d.plugin) {
            d.channel = x.channel.clone();
        }
    }
    v
}

/// Une destination change de main : son canal est oublié.
pub(crate) fn forget_channel(s: &AppState, id: &str) {
    let _g = GIVEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = given(&s.data_dir);
    if g.remove(id).is_some() {
        let _ = save_given(&s.data_dir, &g);
    }
}

/// Un canal d'un plugin, tel qu'il le décrit (`[outputs] channels`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Channel {
    pub id: String,
    pub name: String,
    /// Il prend plusieurs sorties (sinon une seule).
    pub many: bool,
    /// Ce qu'il envoie déjà : repris quand la sortie lui est réservée sans canal.
    #[serde(skip_serializing)]
    pub outputs: Vec<String>,
    /// Le flux MXL qu'il écrit (« air/B »), s'il le dit : il est alors une source même sans
    /// destination (`sources::plugin_outputs`).
    pub flow: Option<String>,
    /// `false` : rien ne s'y passe (un canal d'appel sans invité). Sa source n'est plus proposée,
    /// sauf à l'entrée qui l'a déjà prise (`channel_offered`).
    #[serde(skip_serializing)]
    pub active: Option<bool>,
    /// Ce canal n'a que du son (un retour d'oreillette), dans un plugin qui a des images.
    #[serde(skip_serializing)]
    pub audio: bool,
    /// Ce qui va ensemble : en face des entrées du même groupe (`inputs::Input`).
    #[serde(skip_serializing)]
    pub group: String,
    /// Son bloc dans le Routage (un studio, `studios::blocks_of`) ; vide : le premier.
    #[serde(skip_serializing)]
    pub block: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Channels {
    channels: Vec<Channel>,
}

/// Un identifiant de canal : court, sans caractère de contrôle.
fn valid_channel(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 64 && !id.chars().any(char::is_control)
}

/// Un nom de flux MXL annoncé par un canal, sans espaces autour ; vide, trop long ou avec un
/// caractère de contrôle : ignoré.
fn valid_flow(flow: Option<String>) -> Option<String> {
    flow.map(|f| f.trim().to_string()).filter(|f| !f.is_empty() && f.len() <= 256 && !f.chars().any(char::is_control))
}

/// Les canaux lus chez le plugin ; `None` : il ne répond pas.
fn fetch_channels(port: u16, path: &str) -> Option<Vec<Channel>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(1500))).http_status_as_error(false).build().into();
    let mut res = agent.get(&format!("http://127.0.0.1:{port}{path}")).call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body = res.body_mut().with_config().limit(1024 * 1024).read_to_vec().ok()?;
    let mut c = serde_json::from_slice::<Channels>(&body).ok()?.channels;
    c.retain(|c| valid_channel(&c.id));
    let mut seen = std::collections::HashSet::new();
    c.retain(|c| seen.insert(c.id.clone()));
    c.truncate(200);
    for x in &mut c {
        x.flow = valid_flow(x.flow.take());
    }
    Some(c)
}

/// Ce qu'un plugin dit de ses canaux.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginChannels {
    /// Il n'en déclare pas : ses sorties, sans canal.
    None,
    /// Il en déclare, mais ne répond pas (arrêté).
    Silent,
    Listed(Vec<Channel>),
}

/// Les flux que les canaux de chaque plugin ont annoncés à leur dernière réponse. Un plugin qui ne
/// répond plus (arrêté) les garde : ses canaux restent des sources, sans signal.
static FLOWS: Mutex<Option<HashMap<String, Vec<ChannelFlow>>>> = Mutex::new(None);

/// Un canal qui dit le flux MXL qu'il écrit.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelFlow {
    pub plugin: String,
    pub channel: String,
    pub name: String,
    pub flow: String,
    /// Le plugin dit que rien ne s'y passe.
    pub idle: bool,
    /// Le plugin n'a que du son (`[outputs] audio`) : seul `<flux>/audio` est écrit.
    pub audio: bool,
}

/// Une source à montrer : pas la sortie d'un canal où rien ne se passe, sauf si une entrée d'un
/// plugin l'a prise (`taken`).
pub fn channel_offered(key: &str, flows: &[ChannelFlow], taken: &[(String, String, String)]) -> bool {
    let Some((plugin, channel)) = crate::sources::output_of_key(key) else { return true };
    !flows.iter().any(|c| c.idle && c.plugin == plugin && c.channel == channel) || taken.iter().any(|(_, _, src)| src == key)
}

/// Ce canal n'a que du son, d'après ce que le plugin a dit.
pub fn only_sound(flows: &[ChannelFlow], plugin: &str, channel: &str) -> bool {
    flows.iter().any(|c| c.audio && c.plugin == plugin && c.channel == channel)
}

fn note_flows(app: &str, channels: &[Channel], audio: bool) {
    let l = channels
        .iter()
        .filter_map(|c| {
            Some(ChannelFlow {
                plugin: app.to_string(),
                channel: c.id.clone(),
                name: c.name.clone(),
                flow: c.flow.clone()?,
                idle: c.active == Some(false),
                audio: audio || c.audio,
            })
        })
        .collect();
    FLOWS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(app.to_string(), l);
}

/// Les canaux qui annoncent leur flux, d'après leur dernière lecture (sans rien demander aux
/// plugins), par plugin.
pub fn flows_known() -> Vec<ChannelFlow> {
    let g = FLOWS.lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<ChannelFlow> = g.iter().flat_map(|m| m.values().flatten().cloned()).collect();
    // L'ordre des plugins, stable ; celui des canaux est le leur.
    v.sort_by(|a, b| a.plugin.cmp(&b.plugin));
    v
}

/// Relit les canaux des plugins qui tournent, au plus toutes les 10 s chacun, tous en même temps :
/// un canal qui annonce son flux est une source sans qu'aucune page ne soit ouverte.
pub fn refresh_flows(s: &AppState) {
    let ids: Vec<String> =
        s.apps.all().iter().filter(|a| a.active && a.manifest.outputs.as_ref().is_some_and(|o| o.channels.is_some())).map(|a| a.manifest.id.clone()).collect();
    std::thread::scope(|sc| {
        for id in &ids {
            sc.spawn(move || channels_of(s, id, Duration::from_secs(10)));
        }
    });
}

static CHANNELS: Mutex<Option<HashMap<String, (Instant, PluginChannels)>>> = Mutex::new(None);

/// Les canaux d'un plugin, lus il y a moins de `age` (sinon relus chez lui, et ce qu'il envoie déjà
/// repris).
pub fn channels_of(s: &AppState, app: &str, age: Duration) -> PluginChannels {
    let Some(a) = s.apps.get(app) else { return PluginChannels::None };
    let Some(path) = a.manifest.outputs.as_ref().and_then(|o| o.channels.clone()) else { return PluginChannels::None };
    if let Some((at, v)) = CHANNELS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(app)) {
        if at.elapsed() < age {
            return v.clone();
        }
    }
    let up = a.active && (a.manifest.run.is_none() || s.supervisor.running().iter().any(|x| x == app));
    let v = match up.then(|| fetch_channels(a.manifest.port, &path)).flatten() {
        Some(l) => {
            adopt(s, app, &l);
            follow_rename(s, app, &l);
            note_flows(app, &l, a.manifest.outputs.as_ref().is_some_and(|o| o.audio));
            PluginChannels::Listed(l)
        }
        None => PluginChannels::Silent,
    };
    CHANNELS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(app.to_string(), (Instant::now(), v.clone()));
    v
}

/// Relit les canaux du plugin s'ils datent, sans attendre (il lit ses destinations : ce qu'il envoie
/// déjà est repris peu après son démarrage).
pub fn refresh_soon(s: &crate::state::Shared, app: &str) {
    static BUSY: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
    let fresh =
        CHANNELS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(app)).is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(30));
    if fresh || !BUSY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(app.to_string()) {
        return;
    }
    let (s, app) = (s.clone(), app.to_string());
    std::thread::spawn(move || {
        channels_of(&s, &app, Duration::from_secs(30));
        BUSY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).remove(&app);
    });
}

/// Le nom d'un canal d'un plugin (son id s'il ne le dit pas).
fn channel_name(s: &AppState, app: &str, channel: &str) -> String {
    match channels_of(s, app, Duration::from_secs(10)) {
        PluginChannels::Listed(l) => l.into_iter().find(|c| c.id == channel).map_or(channel.to_string(), |c| c.name),
        _ => channel.to_string(),
    }
}

/// Le nom d'un canal d'un plugin d'après sa dernière lecture, sans le lui demander ; inconnu : rien.
pub fn channel_name_known(app: &str, channel: &str) -> Option<String> {
    let g = CHANNELS.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref()?.get(app)? {
        (_, PluginChannels::Listed(l)) => l.iter().find(|c| c.id == channel).map(|c| c.name.clone()).filter(|n| !n.trim().is_empty()),
        _ => None,
    }
}

/// Reprend ce que les canaux envoient déjà, sur les destinations réservées au plugin sans canal.
fn adopt(s: &AppState, app: &str, channels: &[Channel]) {
    let _g = GIVEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = given(&s.data_dir);
    if adopt_in(&all(s), &mut g, app, channels) {
        if let Err(e) = save_given(&s.data_dir, &g) {
            tracing::warn!("{app} : {}", e.1);
            return;
        }
        tracing::info!("{app} : les canaux de ses sorties repris");
    }
}

/// Le seul canal d'un plugin a changé de nom (Sound : sa régie d'office, puis la première du Core ;
/// une régie renommée) : ses sorties le suivent. Un canal qui est une régie seulement (son nom est
/// son identifiant).
fn follow_rename(s: &AppState, app: &str, now: &[Channel]) {
    let old = match CHANNELS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(app)) {
        Some((_, PluginChannels::Listed(l))) => renamed(l, now),
        _ => None,
    };
    let Some((old, new)) = old else { return };
    let _g = GIVEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = given(&s.data_dir);
    let mut n = 0;
    for x in g.values_mut().filter(|x| x.plugin == app && x.channel == old) {
        x.channel = new.clone();
        n += 1;
    }
    if n == 0 {
        return;
    }
    if let Err(e) = save_given(&s.data_dir, &g) {
        tracing::warn!("{app} : {}", e.1);
        return;
    }
    tracing::info!("{app} : le canal {old:?} est devenu {new:?}, ses sorties le suivent");
    s.revs.bump("outputs");
    crate::appconf::notify(s, app);
}

/// L'ancien et le nouveau nom du seul canal.
fn renamed(before: &[Channel], now: &[Channel]) -> Option<(String, String)> {
    let ([a], [b]) = (before, now) else { return None };
    (a.id != b.id && a.id == a.name && b.id == b.name).then(|| (a.id.clone(), b.id.clone()))
}

/// La reprise elle-même : une destination réservée à `app`, sans canal, que dit un de ses canaux.
fn adopt_in(dests: &[Dest], g: &mut GivenMap, app: &str, channels: &[Channel]) -> bool {
    let mut changed = false;
    for c in channels {
        for id in &c.outputs {
            let Some(d) = dests.iter().find(|d| d.id == *id) else { continue };
            let taken = g.get(id).is_some_and(|x| x.plugin == app);
            if d.plugin == app && d.channel.is_empty() && !taken {
                g.insert(id.clone(), Given { plugin: app.to_string(), channel: c.id.clone() });
                changed = true;
            }
        }
    }
    changed
}

/// Ce que demande un canal : ses sorties, toutes ; `force` : en retirer une à l'antenne.
#[derive(Deserialize)]
struct ChannelBody {
    #[serde(default)]
    channel: String,
    #[serde(default)]
    outputs: Vec<String>,
    #[serde(default)]
    force: bool,
}

/// Une sortie qu'un canal veut prendre.
#[derive(Debug, PartialEq)]
enum Admit {
    /// Libre, ou déjà au plugin sans canal.
    Free,
    /// Prise ailleurs (un autre plugin, un autre canal) ou routée : reprise (`force`).
    Replaces,
    /// Prise par un autre plugin ou un autre canal (sans `force`).
    Held,
    /// Une source du serveur y part (sans `force`).
    Sends,
}

/// Le canal du plugin `app` peut-il prendre `d` ? `force` : la reprendre à qui s'en sert.
fn admit(app: &str, d: &Dest, force: bool) -> Admit {
    let held = !d.plugin.is_empty() && (d.plugin != app || !d.channel.is_empty());
    let sends = d.plugin.is_empty() && !d.source.is_empty();
    match (held || sends, force) {
        (false, _) => Admit::Free,
        (true, true) => Admit::Replaces,
        (true, false) if held => Admit::Held,
        _ => Admit::Sends,
    }
}

/// Donne au canal `channel` du plugin exactement ces sorties : celles ajoutées lui sont réservées
/// (libres, ou déjà au plugin sans canal), celles retirées sont libérées (à l'antenne : `force`).
fn set_channel(s: &AppState, app: &str, b: ChannelBody) -> Result<(), (StatusCode, String)> {
    let a = s.apps.get(app).ok_or_else(|| bad(format!("no such plugin: {app}")))?;
    if a.manifest.outputs.is_none() {
        return Err(bad("this plugin does not declare [outputs]"));
    }
    let channel = b.channel.trim().to_string();
    let mut outputs: Vec<String> = Vec::new();
    for o in b.outputs.iter().map(|o| o.trim().to_string()) {
        if !o.is_empty() && !outputs.contains(&o) {
            outputs.push(o);
        }
    }
    let dests = all(s);
    let current: Vec<&Dest> = dests.iter().filter(|d| d.plugin == app && d.channel == channel).collect();
    let adding: Vec<&String> = outputs.iter().filter(|o| !current.iter().any(|d| d.id == **o)).collect();
    // Le canal : un de ceux du plugin, ou un qui a encore des sorties (on peut les retirer).
    let many = match channels_of(s, app, Duration::from_secs(2)) {
        PluginChannels::None => {
            if !channel.is_empty() {
                return Err(bad("this plugin has no channels"));
            }
            true
        }
        PluginChannels::Listed(l) => match l.iter().find(|c| c.id == channel) {
            Some(c) => c.many,
            None if adding.is_empty() => true,
            None => return Err(bad(format!("no such channel: {channel}"))),
        },
        PluginChannels::Silent if adding.is_empty() => true,
        PluginChannels::Silent => return Err((StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name))),
    };
    if !many && outputs.len() > 1 {
        return Err(bad("this channel takes one output"));
    }
    let mxl = crate::hardware::mxl_of(s);
    let removing: Vec<&Dest> = current.iter().copied().filter(|d| !outputs.contains(&d.id)).collect();
    if !b.force && removing.iter().any(|d| used(s, d, mxl.as_deref())) {
        return Err((StatusCode::CONFLICT, "on air".into()));
    }
    let mut others: Vec<String> = Vec::new();
    for id in &adding {
        let d = dests.iter().find(|d| d.id == **id).ok_or((StatusCode::NOT_FOUND, format!("no such destination: {id}")))?;
        if !fits(&a.manifest, d) {
            return Err(bad(format!("{} cannot feed {}", a.manifest.name, d.name)));
        }
        match admit(app, d, b.force) {
            Admit::Free => {}
            Admit::Replaces => {
                if !d.plugin.is_empty() && d.plugin != app && !others.contains(&d.plugin) {
                    others.push(d.plugin.clone());
                }
            }
            Admit::Held => {
                let name = s.apps.get(&d.plugin).map_or(d.plugin.clone(), |x| x.manifest.name);
                return Err((StatusCode::CONFLICT, format!("output {} is used by {name}", d.name)));
            }
            Admit::Sends => return Err((StatusCode::CONFLICT, format!("output {} sends {}", d.name, d.source))),
        }
    }
    for d in &removing {
        write_feed(s, d, Feed::None)?;
        tracing::info!("{app} : {} rendue", d.id);
    }
    for id in &adding {
        let d = dests.iter().find(|d| d.id == **id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
        if d.plugin != app {
            write_feed(s, d, Feed::Plugin(app.to_string()))?;
        }
        tracing::info!("{app} : {} prise par son canal {channel:?}", d.id);
    }
    // Ceux à qui on en a repris une : prévenus.
    for p in &others {
        crate::appconf::notify(s, p);
    }
    let _g = GIVEN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = given(&s.data_dir);
    for id in &adding {
        if channel.is_empty() {
            g.remove(*id);
        } else {
            g.insert((*id).clone(), Given { plugin: app.to_string(), channel: channel.clone() });
        }
    }
    save_given(&s.data_dir, &g)
}

/// Donne au canal `channel` du plugin `app` exactement ces sorties (`outputs`) ; `force` : en
/// reprendre une à qui s'en sert (Flux › Routage).
pub(crate) fn give_to_channel(s: &AppState, app: &str, channel: &str, outputs: Vec<String>, force: bool) -> Result<(), (StatusCode, String)> {
    set_channel(s, app, ChannelBody { channel: channel.to_string(), outputs, force })
}

/// Ce qui se sert d'une destination, pour la montrer : le plugin et son canal, ou la source.
fn user_of(s: &AppState, d: &Dest, sources: &[crate::sources::Source]) -> Value {
    if !d.plugin.is_empty() {
        let a = s.apps.get(&d.plugin);
        let channel = if d.channel.is_empty() { String::new() } else { channel_name(s, &d.plugin, &d.channel) };
        return json!({
            "plugin": d.plugin,
            "name": a.as_ref().map_or(d.plugin.clone(), |a| a.manifest.name.clone()),
            "icon": a.as_ref().map(|a| a.manifest.icon.clone()),
            "channelName": channel,
        });
    }
    if !d.source.is_empty() {
        let name = sources.iter().find(|x| x.key == d.source).map_or(d.source.clone(), |x| x.label.clone());
        return json!({ "source": d.source, "name": name });
    }
    Value::Null
}

/// Un administrateur, ou le plugin lui-même depuis la machine (`X-Strata-App` : ses pages, qui
/// règlent les sorties de ses canaux ou la source de ses entrées) ; rend le nom de qui change, pour
/// le journal.
pub(crate) fn owner(s: &Shared, peer: SocketAddr, headers: &HeaderMap, me: Option<crate::auth::User>, app: &str) -> ApiResult<String> {
    if let Some(u) = me.filter(|u| u.admin) {
        return Ok(u.username);
    }
    match crate::hardware::gpu_queue::caller(s, peer, headers) {
        Ok(a) if a == app => Ok(format!("the plugin {app}")),
        Ok(_) => Err((StatusCode::FORBIDDEN, "another plugin".into())),
        Err(e) => Err(e),
    }
}

/// Réglages › le plugin › Flux (ou sa page, depuis la machine) : ses canaux, et toutes les sorties
/// du serveur avec qui s'en sert.
async fn plugin_outputs(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(me): MaybeUser,
    UrlPath(app): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    owner(&s, peer, &headers, me, &app)?;
    let s2 = s.clone();
    blocking(move || {
        let a = s2.apps.get(&app).ok_or((StatusCode::NOT_FOUND, "no such plugin".to_string()))?;
        if a.manifest.outputs.is_none() {
            return Err(bad("this plugin does not declare [outputs]"));
        }
        let listed = channels_of(&s2, &app, Duration::from_secs(1));
        let dests = all(&s2);
        let mxl = crate::hardware::mxl_of(&s2);
        let sources = crate::sources::recent(&s2);
        let mut channels: Vec<Value> = match &listed {
            PluginChannels::Listed(l) => l.iter().map(|c| json!({ "id": c.id, "name": c.name, "many": c.many })).collect(),
            _ => Vec::new(),
        };
        // Un canal qui a encore des sorties (disparu, ou le plugin arrêté) ; sans canal : les
        // sorties réservées au plugin avant les canaux (et toutes, s'il n'en déclare pas).
        let mut extra: Vec<String> = dests.iter().filter(|d| d.plugin == app).map(|d| d.channel.clone()).collect();
        if listed == PluginChannels::None {
            extra.push(String::new());
        }
        for c in extra {
            if !channels.iter().any(|x| x["id"] == c.as_str()) {
                channels.push(json!({ "id": c, "name": c, "many": true, "gone": listed != PluginChannels::None }));
            }
        }
        let outputs: Vec<Value> = dests
            .iter()
            .map(|d| {
                json!({
                    "id": d.id, "kind": d.kind, "name": d.name, "audioOnly": d.audio_only, "enabled": d.enabled,
                    "plugin": d.plugin, "channel": d.channel, "fits": fits(&a.manifest, d),
                    "used": used(&s2, d, mxl.as_deref()), "user": user_of(&s2, d, &sources),
                })
            })
            .collect();
        Ok(Json(json!({
            "declared": listed != PluginChannels::None,
            "answers": !matches!(listed, PluginChannels::Silent),
            "channels": channels,
            "outputs": outputs,
        })))
    })
    .await?
}

async fn put_plugin_outputs(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(me): MaybeUser,
    UrlPath(app): UrlPath<String>,
    Json(b): Json<ChannelBody>,
) -> ApiResult<Json<Value>> {
    let by = owner(&s, peer, &headers, me, &app)?;
    let s2 = s.clone();
    let (a2, what) = (app.clone(), format!("{:?} → {:?}", b.channel, b.outputs));
    blocking(move || set_channel(&s2, &a2, b)).await??;
    tracing::info!("{app} : sorties de {what} (par {by})");
    crate::appconf::notify(&s, &app);
    s.revs.bump("outputs");
    Ok(Json(json!({ "ok": true })))
}

// ---------- API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/destinations", routing::get(list))
        .route("/api/destinations/feed", routing::put(put_feed))
        .route("/api/apps/{id}/outputs", routing::get(plugin_outputs).put(put_plugin_outputs))
}

/// Toutes les destinations, ce qui les alimente (le plugin et le nom de son canal, ou la source),
/// si leur plugin s'en sert ; les plugins qui peuvent en alimenter (`fit` : ceux de chaque
/// destination).
async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        let mxl = crate::hardware::mxl_of(&s2);
        let apps = s2.apps.all();
        let plugins: Vec<_> = apps.iter().filter(|a| a.manifest.outputs.is_some()).collect();
        let streams = StreamsConfig::load(&s2.data_dir);
        let hw = HardwareConfig::load(&s2.data_dir);
        let dests = seen(with_channels(usable(&s2, &streams, &hw), &given(&s2.data_dir)));
        let list: Vec<Value> = dests
            .iter()
            .map(|d| {
                let used = used(&s2, d, mxl.as_deref());
                let fit: Vec<&str> = plugins.iter().filter(|a| fits(&a.manifest, d)).map(|a| a.manifest.id.as_str()).collect();
                let mut v = json!(d);
                v["used"] = json!(used);
                v["fit"] = json!(fit);
                v["channelName"] = json!(if d.channel.is_empty() { String::new() } else { channel_name(&s2, &d.plugin, &d.channel) });
                let (preview, detail, tag, sending) = shown(&s2, d, &streams, &hw, mxl.as_deref());
                v["preview"] = json!(preview);
                v["detail"] = json!(detail);
                v["tag"] = json!(tag);
                v["sending"] = json!(sending);
                v
            })
            .collect();
        // Les canaux des plugins qui sortent, avec leurs sorties (Flux › Gestion des flux › Sorties les attribue).
        let mut channels: Vec<Value> = Vec::new();
        for a in &plugins {
            let id = a.manifest.id.as_str();
            let outs = |c: &str| dests.iter().filter(|d| d.plugin == id && d.channel == c).map(|d| d.id.clone()).collect::<Vec<_>>();
            match channels_of(&s2, id, Duration::from_secs(10)) {
                PluginChannels::Listed(l) => {
                    channels.extend(l.iter().map(|c| json!({ "plugin": id, "id": c.id, "name": c.name, "many": c.many, "outputs": outs(&c.id) })));
                }
                PluginChannels::None => channels.push(json!({ "plugin": id, "id": "", "name": "", "many": true, "outputs": outs("") })),
                PluginChannels::Silent => {}
            }
        }
        let plugins: Vec<Value> = apps
            .iter()
            .map(|a| json!({ "id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "feeds": a.manifest.outputs.is_some() }))
            .collect();
        Json(json!({ "destinations": list, "plugins": plugins, "channels": channels, "sources": crate::streams::api::sources(&s2, &streams) }))
    })
    .await
}

/// Ce que montre Flux › Gestion des flux › Sorties d'une destination : son aperçu, son format, son protocole (flux
/// réseau), et si elle envoie.
pub(crate) fn shown(s: &AppState, d: &Dest, streams: &StreamsConfig, hw: &HardwareConfig, mxl: Option<&strata_mxl::Mxl>) -> (String, String, String, bool) {
    let enc = |x: &str| x.replace('%', "%25").replace('/', "%2F").replace(' ', "%20").replace('#', "%23").replace('?', "%3F");
    let writing = mxl.is_some_and(|m| m.is_active(crate::sources::flow_of(&d.own)));
    let fed = d.enabled && (!d.source.is_empty() || writing);
    let format = if d.source.is_empty() { None } else { crate::sources::format_now(s, &d.source) };
    match d.kind {
        "stream" => {
            let st = s.streams.output_status(&d.id);
            let o = streams.outputs.iter().find(|o| o.id == d.id);
            let url = o.map(|o| o.url.trim().to_ascii_lowercase()).unwrap_or_default();
            let tag = url.split_once("://").map_or(url.as_str(), |(p, _)| p).to_ascii_uppercase();
            let format = st.as_ref().and_then(|x| x.format.clone()).or(format).or_else(|| o.map(|o| o.format.clone()).filter(|f| !f.is_empty()));
            let sending = d.enabled && st.is_some_and(|x| x.state == crate::streams::engine::State::Running);
            (format!("/api/streams/outputs/{}/preview.jpg", enc(&d.id)), format.unwrap_or_default(), tag, sending)
        }
        "ndi" => {
            let id = d.id.trim_start_matches("ndi:");
            (format!("/api/hardware/ndi/outputs/{}/preview.jpg", enc(id)), format.unwrap_or_default(), String::new(), fed)
        }
        "sdi" => {
            let (card, n) = d.id.trim_start_matches("sdi:").rsplit_once('/').unwrap_or_default();
            (format!("/api/hardware/outputs/{}/{n}/preview.jpg", enc(card)), format.unwrap_or_default(), String::new(), fed)
        }
        _ => {
            let flow = d.own.trim_start_matches("2110/");
            let f = hw.flows.iter().find(|f| f.id == flow);
            let preview = if d.audio_only { String::new() } else { format!("/api/hardware/flows/{}/preview.jpg", enc(flow)) };
            let detail = format.or_else(|| f.map(|f| f.red.to_string())).unwrap_or_default();
            // Tenu par le Core (MTL) : il part dès que ses essences tournent, même sans source ni
            // appli qui écrit (du noir et du silence partent alors).
            let sending = if s.st2110.active() {
                let g = d.id.trim_start_matches("2110:");
                d.enabled
                    && hw.flows.iter().filter(|f| f.direction == Direction::Output && f.group_key() == g && f.enabled).any(|f| {
                        s.st2110
                            .status_of(&f.id)
                            .is_some_and(|x| matches!(x.state, crate::hardware::st2110io::IoState::Running | crate::hardware::st2110io::IoState::Idle))
                    })
            } else {
                fed
            };
            (preview, detail, String::new(), sending)
        }
    }
}

#[derive(Deserialize)]
struct FeedBody {
    id: String,
    #[serde(default)]
    plugin: String,
    #[serde(default)]
    source: String,
    /// La reprendre au plugin qui la tient (même s'il s'en sert).
    #[serde(default)]
    force: bool,
}

/// Fait envoyer une source à la destination (vide : rien). Un plugin la prend dans ses réglages
/// (`/api/apps/<id>/outputs`) ; tant qu'elle lui est réservée, sa source ne change pas ici (sauf
/// pour un plugin qui n'est plus installé).
async fn put_feed(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<FeedBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if !b.plugin.trim().is_empty() {
        return Err(bad("a plugin takes its outputs in its settings (Settings › the plugin › Flows)"));
    }
    let source = b.source.trim().to_string();
    let feed = if source.is_empty() { Feed::None } else { Feed::Source(source) };
    let s2 = s.clone();
    let what = format!("{feed:?}");
    let (id, force) = (b.id.clone(), b.force);
    let held = blocking(move || {
        let held = plugin_of(&s2, &id).filter(|p| s2.apps.get(p).is_some());
        if !force {
            refuse_if_taken(&s2, &id)?;
        }
        set_feed_with(&s2, &id, feed, force).map(|_| held)
    })
    .await??;
    tracing::info!("destination {} : {what} (par {})", b.id, me.username);
    // Reprise à son plugin : il est prévenu.
    if let Some(p) = held {
        crate::appconf::notify(&s, &p);
        s.revs.bump("outputs");
    }
    crate::access::changed(&s);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{ndi_out::NdiOutput, Card, Connector, Flow};
    use crate::streams::OutputCfg;

    #[test]
    fn the_outputs_follow_the_only_room_renamed() {
        let ch = |id: &str, name: &str| Channel { id: id.into(), name: name.into(), ..Channel::default() };
        let one = [ch("Régie", "Régie")];
        assert_eq!(renamed(&one, &[ch("Régie 1", "Régie 1")]), Some(("Régie".into(), "Régie 1".into())));
        assert_eq!(renamed(&one, &one), None);
        // Plusieurs canaux, ou un canal qui n'est pas une régie : rien n'est deviné.
        assert_eq!(renamed(&one, &[ch("A", "A"), ch("B", "B")]), None);
        assert_eq!(renamed(&[ch("p1", "Player 1")], &[ch("p2", "Player 2")]), None);
    }

    #[test]
    fn an_ndi_source_keeps_its_name() {
        assert!(valid_source("pattern/bars") && valid_source("aes67/239.69.1.1:5004") && valid_source("2110/cam1-v"));
        assert!(valid_source("ndi-in/STUDIO-PC (Caméra 1)"), "spaces, brackets, accents");
        assert!(!valid_source("ndi-in/ ") && !valid_source("ndi-in/a\nb") && !valid_source("sdi/c0 1") && !valid_source(""));
    }

    #[test]
    fn reservations_move_onto_the_destinations() {
        let mut streams = StreamsConfig {
            outputs: vec![
                OutputCfg { id: "yt".into(), name: "YouTube".into(), ..Default::default() },
                OutputCfg { id: "livecut-pgm".into(), name: "PGM".into(), app: Some("livecut".into()), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut hw = HardwareConfig {
            ndi_outputs: vec![NdiOutput { id: "air-pgm".into(), name: "PGM".into(), app: Some("air".into()), ..Default::default() }],
            cards: vec![Card {
                id: "c0".into(),
                name: "Carte".into(),
                connectors: vec![
                    Connector { function: Function::Output, ..Default::default() },
                    Connector { function: Function::Output, source: "pattern/bars".into(), ..Default::default() },
                ],
                ..Default::default()
            }],
            flows: vec![
                Flow { id: "pgm".into(), name: "PGM".into(), direction: Direction::Output, essence: Essence::Video, group: "pgm".into(), ..Default::default() },
                Flow {
                    id: "pgm-a".into(),
                    name: "PGM".into(),
                    direction: Direction::Output,
                    essence: Essence::Audio,
                    group: "pgm".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let wanted = vec![
            ("air".to_string(), "sdi:c0/1".to_string()),
            ("graphics".to_string(), "2110:pgm".to_string()),
            ("restream".to_string(), "yt".to_string()),
            ("sound".to_string(), "yt".to_string()),
            ("air".to_string(), "gone".to_string()),
        ];
        assert_eq!(carry_over(&mut streams, &mut hw, &wanted), (true, true));
        let d = list_of(&streams, &hw);
        let of = |id: &str| d.iter().find(|x| x.id == id).unwrap().clone();
        assert_eq!(of("yt").plugin, "restream", "the first one keeps it");
        assert_eq!((of("livecut-pgm").plugin.as_str(), of("livecut-pgm").source.as_str()), ("livecut", "stream-out/livecut-pgm"));
        assert_eq!((of("ndi:air-pgm").plugin.as_str(), of("ndi:air-pgm").source.as_str()), ("air", "ndi-out/air-pgm"));
        assert_eq!(of("sdi:c0/1").plugin, "air");
        assert_eq!((of("sdi:c0/2").plugin.as_str(), of("sdi:c0/2").source.as_str()), ("", "pattern/bars"));
        assert!(hw.flows.iter().all(|f| f.plugin == "graphics"));
        assert!(streams.outputs.iter().all(|o| o.app.is_none()) && hw.ndi_outputs.iter().all(|o| o.app.is_none()));
        // Une seconde fois : rien ne change.
        assert_eq!(carry_over(&mut streams, &mut hw, &[]), (false, false));
    }

    #[test]
    fn channels_follow_the_reservation_and_carry_over() {
        let hw = HardwareConfig {
            cards: vec![Card {
                id: "c0".into(),
                connectors: vec![
                    Connector { function: Function::Output, plugin: "air".into(), ..Default::default() },
                    Connector { function: Function::Output, plugin: "air".into(), ..Default::default() },
                    Connector { function: Function::Output, plugin: "graphics".into(), ..Default::default() },
                    Connector { function: Function::Output, ..Default::default() },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let streams = StreamsConfig::default();
        let mut g = GivenMap::new();
        // Gardé pour un autre plugin : ne compte pas.
        g.insert("sdi:c0/3".into(), Given { plugin: "air".into(), channel: "a".into() });
        let d = with_channels(list_of(&streams, &hw), &g);
        assert!(d.iter().all(|x| x.channel.is_empty()));
        // Air dit que son player A envoie déjà SDI 1, B SDI 2 et SDI 4 (libre), et Graphics SDI 3.
        let ch = |id: &str, outs: &[&str]| Channel {
            id: id.into(),
            name: id.to_uppercase(),
            many: false,
            outputs: outs.iter().map(|x| x.to_string()).collect(),
            ..Default::default()
        };
        assert!(adopt_in(&d, &mut g, "air", &[ch("a", &["sdi:c0/1"]), ch("b", &["sdi:c0/2", "sdi:c0/4", "sdi:c0/3"])]));
        let d = with_channels(list_of(&streams, &hw), &g);
        let of = |id: &str| d.iter().find(|x| x.id == id).unwrap().channel.clone();
        assert_eq!((of("sdi:c0/1").as_str(), of("sdi:c0/2").as_str()), ("a", "b"));
        assert_eq!((of("sdi:c0/3").as_str(), of("sdi:c0/4").as_str()), ("", ""), "not Air's: nothing taken");
        // Une fois repris, plus rien : un canal qui la dit aussi ne la prend pas.
        assert!(!adopt_in(&d, &mut g, "air", &[ch("c", &["sdi:c0/1"])]));
        assert_eq!(g["sdi:c0/1"].channel, "a");
    }

    #[test]
    fn a_channel_may_say_the_flow_it_writes() {
        let c: Channels = serde_json::from_str(r#"{"channels": [{"id": "A", "name": "Player A"}, {"id": "B", "name": "Player B", "flow": "air/B"}]}"#).unwrap();
        assert_eq!((c.channels[0].flow.clone(), c.channels[1].flow.as_deref()), (None, Some("air/B")));
        assert_eq!(valid_flow(Some(" air/B ".into())).as_deref(), Some("air/B"));
        assert!(valid_flow(Some("  ".into())).is_none() && valid_flow(Some("a\nb".into())).is_none() && valid_flow(None).is_none());
        note_flows("flow-test", &c.channels, false);
        let mine = |l: Vec<ChannelFlow>| l.into_iter().filter(|c| c.plugin == "flow-test").map(|c| (c.channel, c.flow)).collect::<Vec<_>>();
        assert_eq!(mine(flows_known()), [("B".to_string(), "air/B".to_string())]);
    }

    #[test]
    fn a_channel_where_nothing_happens_is_not_offered_unless_taken() {
        let c: Channels = serde_json::from_str(
            r#"{"channels": [{"id": "1", "name": "Call 1", "flow": "call/1", "active": true}, {"id": "2", "name": "Call 2", "flow": "call/2", "active": false}, {"id": "3", "name": "Call 3", "flow": "call/3"}]}"#,
        )
        .unwrap();
        note_flows("idle-test", &c.channels, false);
        let flows = flows_known();
        let taken = [("livecut".to_string(), "1".to_string(), "plugin/idle-test/2".to_string())];
        let on = |key: &str, taken: &[(String, String, String)]| channel_offered(key, &flows, taken);
        assert!(on("plugin/idle-test/1", &[]) && on("plugin/idle-test/3", &[]) && on("2110in/a", &[]));
        assert!(!on("plugin/idle-test/2", &[]) && on("plugin/idle-test/2", &taken));
    }

    #[test]
    fn a_channel_takes_an_output_over_only_with_force() {
        let d = |plugin: &str, channel: &str, source: &str| Dest {
            id: "sdi:c0/1".into(),
            kind: "sdi",
            name: "SDI 1".into(),
            plugin: plugin.into(),
            channel: channel.into(),
            source: source.into(),
            enabled: true,
            audio_only: false,
            own: String::new(),
        };
        assert_eq!(admit("air", &d("", "", ""), false), Admit::Free);
        assert_eq!(admit("air", &d("air", "", ""), false), Admit::Free, "Air's, without a channel");
        assert_eq!(admit("air", &d("air", "a", ""), false), Admit::Held, "another channel of Air");
        assert_eq!(admit("air", &d("graphics", "", ""), false), Admit::Held);
        assert_eq!(admit("air", &d("", "", "pattern/bars"), false), Admit::Sends);
        for x in [d("air", "a", ""), d("graphics", "x", "graphics/pgm"), d("", "", "pattern/bars")] {
            assert_eq!(admit("air", &x, true), Admit::Replaces);
        }
    }

    #[test]
    fn linking_never_touches_the_switch() {
        let mut hw = HardwareConfig {
            ndi_outputs: vec![NdiOutput { id: "n".into(), name: "N".into(), enabled: true, ..Default::default() }],
            cards: vec![Card { id: "c0".into(), connectors: vec![Connector { function: Function::Output, ..Default::default() }], ..Default::default() }],
            flows: vec![
                Flow { id: "pgm".into(), name: "PGM".into(), direction: Direction::Output, essence: Essence::Video, enabled: true, ..Flow::default() },
                Flow {
                    id: "pgm-a".into(),
                    group: "pgm".into(),
                    name: "PGM".into(),
                    direction: Direction::Output,
                    essence: Essence::Audio,
                    enabled: true,
                    ..Flow::default()
                },
            ],
            ..Default::default()
        };
        let enabled = |hw: &HardwareConfig| {
            let d = list_of(&StreamsConfig::default(), hw);
            d.iter().map(|d| (d.id.clone(), d.enabled)).collect::<Vec<_>>()
        };
        // Reliée, une autre source, vidée : allumées elles le restent, coupées aussi.
        for on in [true, false] {
            for id in ["ndi:n", "sdi:c0/1", "2110:pgm"] {
                switch(&mut hw, id, on).unwrap();
            }
            for source in ["pattern/bars", "sdi/c0/2", ""] {
                for id in ["ndi:n", "sdi:c0/1", "2110:pgm"] {
                    apply(&mut hw, id, "", source).unwrap();
                }
                assert!(enabled(&hw).iter().all(|(_, x)| *x == on), "{source}: {:?}", enabled(&hw));
                assert!(hw.flows.iter().all(|f| f.feed == source));
            }
        }
    }

    #[test]
    fn a_plugin_or_a_source() {
        let mut hw = HardwareConfig {
            ndi_outputs: vec![NdiOutput { id: "n".into(), name: "N".into(), enabled: true, source: "pattern/bars".into(), ..Default::default() }],
            cards: vec![Card {
                id: "c0".into(),
                connectors: vec![Connector { function: Function::Output, key: "x/key".into(), ..Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        apply(&mut hw, "ndi:n", "air", "").unwrap();
        let o = &hw.ndi_outputs[0];
        assert_eq!((o.plugin.as_str(), o.source.as_str(), o.enabled), ("air", "", true), "reserved: its switch stays, the plugin starts it");
        apply(&mut hw, "ndi:n", "", "pattern/bars").unwrap();
        assert!(hw.ndi_outputs[0].enabled);
        apply(&mut hw, "sdi:c0/1", "", "pattern/bars").unwrap();
        let k = &hw.cards[0].connectors[0];
        assert_eq!((k.plugin.as_str(), k.source.as_str(), k.key.as_str(), k.off), ("", "pattern/bars", "", false));
        // Coupée puis réservée à un plugin : allumée, il l'alimente quand il veut.
        switch(&mut hw, "sdi:c0/1", false).unwrap();
        apply(&mut hw, "sdi:c0/1", "air", "").unwrap();
        assert!(!hw.cards[0].connectors[0].off);
        assert!(apply(&mut hw, "sdi:c0/2", "air", "").is_err());
        assert!(apply(&mut hw, "2110:none", "air", "").is_err());
    }
}
