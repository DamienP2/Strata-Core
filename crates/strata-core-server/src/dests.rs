//! Les destinations du Core et ce qui les alimente : les flux réseau envoyés (Flux › IP), les
//! destinations NDI, les sorties des cartes SDI et les flux ST 2110 envoyés (un par flux : sa vidéo,
//! ou son premier son quand il n'a pas d'image).
//!
//! Une destination est alimentée par un plugin ou par une source du serveur, choisi dans sa fenêtre
//! (« Alimentée par »). Le plugin est porté par la destination elle-même (`plugin` dans ses
//! réglages) : elle lui est réservée, et lui seul la lance et l'arrête
//! (`/api/apps/<id>/destinations`). Sinon elle envoie la source choisie, en continu.
//!
//! Verrou : quand le plugin réservé s'en sert (il tourne et l'a lancée, ou écrit son flux), on ne
//! change plus ce qui l'alimente ; on peut toujours la couper (son interrupteur).
//!
//! Identifiants : `<id>` (flux réseau), `ndi:<id>`, `sdi:<carte>/<n>`, `2110:<flux>`.
//!
//! Avant, la réservation était dans les réglages des plugins (`outputs` de `app-config.json`, leur
//! onglet Accès) et un plugin pouvait créer ses propres destinations : `migrate` reporte les deux
//! sur les destinations, une fois, au démarrage.
use axum::{extract::State, http::StatusCode, routing, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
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
            source: f.feed.trim().to_string(),
            enabled: on,
            audio_only: f.essence == Essence::Audio,
            own: format!("2110/{}", f.id),
        });
    }
    v
}

pub fn all(s: &AppState) -> Vec<Dest> {
    list_of(&StreamsConfig::load(&s.data_dir), &HardwareConfig::load(&s.data_dir))
}

pub fn find(s: &AppState, id: &str) -> Option<Dest> {
    all(s).into_iter().find(|d| d.id == id)
}

/// Le plugin à qui cette destination est réservée.
pub fn plugin_of(s: &AppState, id: &str) -> Option<String> {
    find(s, id).map(|d| d.plugin).filter(|p| !p.is_empty())
}

/// Les destinations réservées à ce plugin.
pub fn reserved_for(s: &AppState, app: &str) -> Vec<Dest> {
    all(s).into_iter().filter(|d| d.plugin == app).collect()
}

/// Le plugin tourne-t-il ? (Lancé par le Core, ou lancé à part et actif.)
fn alive(s: &AppState, app: &str) -> bool {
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
}

/// Une source du serveur acceptable (`pattern/<id>`, `sdi/<carte>/<n>`…).
fn valid_source(x: &str) -> bool {
    !x.is_empty() && x.len() <= 200 && x.chars().all(|c| c.is_ascii_alphanumeric() || "-_/:.".contains(c))
}

/// Change ce qui alimente une destination. Refusé quand son plugin s'en sert.
pub fn set_feed(s: &AppState, id: &str, feed: Feed) -> Result<(), (StatusCode, String)> {
    let d = find(s, id).ok_or((StatusCode::NOT_FOUND, "no such destination".to_string()))?;
    let same = match &feed {
        Feed::Plugin(p) => d.plugin == *p,
        Feed::Source(x) => d.plugin.is_empty() && d.source == *x,
    };
    if same {
        return Ok(());
    }
    if used(s, &d, crate::hardware::mxl_of(s).as_deref()) {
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
    }
    let (plugin, source) = match feed {
        Feed::Plugin(p) => (p, String::new()),
        Feed::Source(x) => (String::new(), x),
    };
    if d.kind == "stream" {
        let _w = crate::streams::write_lock();
        let mut cfg = StreamsConfig::load(&s.data_dir);
        let o = cfg.outputs.iter_mut().find(|o| o.id == id).ok_or_else(|| bad("no such destination"))?;
        o.source = source.clone();
        // Réservée : rien ne part avant que le plugin la lance.
        if !plugin.is_empty() {
            o.enabled = false;
        }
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
        // Réservée : rien ne part avant que le plugin la lance.
        if !plugin.is_empty() {
            o.enabled = false;
        }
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
        k.plugin = plugin.to_string();
        k.source = source.to_string();
        k.key.clear();
    } else if let Some(g) = id.strip_prefix("2110:") {
        let mut found = false;
        for f in hw.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.group_key() == g) {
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
            tracing::warn!("destinations: cannot save the network streams: {e}");
            return;
        }
    }
    if hw_changed {
        if let Err(e) = strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &hw, false) {
            tracing::warn!("destinations: cannot save the hardware settings: {e}");
            return;
        }
    }
    drop((_ws, _wh));
    // Reportées : plus rien dans les réglages des plugins.
    for (app, c) in &confs {
        if !c.outputs.is_empty() {
            if let Err(e) = crate::appconf::clear_outputs(&s.data_dir, app) {
                tracing::warn!("{app}: {e}");
            }
        }
    }
    if streams_changed || hw_changed {
        tracing::info!("destinations: reservations moved onto the destinations");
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
                tracing::warn!("destinations: {id} was reserved for {} and {app}: kept for {}", d.plugin, d.plugin);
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

// ---------- API ----------

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/destinations", routing::get(list)).route("/api/destinations/feed", routing::put(put_feed))
}

/// Toutes les destinations, ce qui les alimente, si leur plugin s'en sert ; les plugins qui
/// peuvent en alimenter (`fit` : ceux de chaque destination).
async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        let mxl = crate::hardware::mxl_of(&s2);
        let apps = s2.apps.all();
        let plugins: Vec<_> = apps.iter().filter(|a| a.manifest.outputs.is_some()).collect();
        let list: Vec<Value> = all(&s2)
            .into_iter()
            .map(|d| {
                let used = used(&s2, &d, mxl.as_deref());
                let fit: Vec<&str> = plugins.iter().filter(|a| fits(&a.manifest, &d)).map(|a| a.manifest.id.as_str()).collect();
                let mut v = json!(d);
                v["used"] = json!(used);
                v["fit"] = json!(fit);
                v
            })
            .collect();
        let plugins: Vec<Value> = apps
            .iter()
            .map(|a| json!({ "id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "feeds": a.manifest.outputs.is_some() }))
            .collect();
        Json(json!({ "destinations": list, "plugins": plugins }))
    })
    .await
}

#[derive(Deserialize)]
struct FeedBody {
    id: String,
    #[serde(default)]
    plugin: String,
    #[serde(default)]
    source: String,
}

/// Réserve la destination à un plugin, ou lui fait envoyer une source.
async fn put_feed(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<FeedBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let (plugin, source) = (b.plugin.trim().to_string(), b.source.trim().to_string());
    let feed = match (plugin.is_empty(), source.is_empty()) {
        (false, true) => Feed::Plugin(plugin),
        (true, false) => Feed::Source(source),
        _ => return Err(bad("a plugin or a source")),
    };
    let s2 = s.clone();
    let what = format!("{feed:?}");
    let id = b.id.clone();
    blocking(move || set_feed(&s2, &id, feed)).await??;
    tracing::info!("destination {}: {what} (set by {})", b.id, me.username);
    crate::access::changed(&s);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{ndi_out::NdiOutput, Card, Connector, Flow};
    use crate::streams::OutputCfg;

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
        assert_eq!((o.plugin.as_str(), o.source.as_str(), o.enabled), ("air", "", false), "reserved: waits for the plugin");
        apply(&mut hw, "sdi:c0/1", "", "pattern/bars").unwrap();
        let k = &hw.cards[0].connectors[0];
        assert_eq!((k.plugin.as_str(), k.source.as_str(), k.key.as_str()), ("", "pattern/bars", ""));
        assert!(apply(&mut hw, "sdi:c0/2", "air", "").is_err());
        assert!(apply(&mut hw, "2110:none", "air", "").is_err());
    }
}
