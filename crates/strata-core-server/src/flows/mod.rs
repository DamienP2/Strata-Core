//! Le routage vu comme un graphe (Flux › Routage) et la règle d'activation : chaque entrée et
//! chaque sortie a son interrupteur, allumée elle tourne en permanence (voir [`rule`]).
//!
//! - [`graph`] : `GET /api/flows/graph` (les nœuds, leurs ports, les liens et leur état), `POST
//!   /api/flows/link` (relier ou couper tout de suite, l'état d'avant rendu pour l'annuler), `PUT
//!   /api/flows/enable` (allumer ou couper une sortie réseau).
//! - [`remove`] : `POST /api/flows/delete` (supprimer un flux et ses liaisons, tout de suite).
//! - La règle est appliquée là où les flux sont tenus : `hardware::reconcile_inputs` (receivers et
//!   senders ST 2110, sorties SDI et NDI), `streams::reconcile` (entrées et sorties réseau),
//!   `patterns::reconcile` (mires) et `sources::keep_active` (sources NDI et AES67).
//!
//! Avant (Core ≤ 0.5.195), une source coupée tournait quand même dès qu'elle était reliée, et une
//! épingle la gardait active : [`migrate`] allume, une fois, celles dont on se sert.
pub mod graph;
mod remove;
pub mod rule;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use crate::{
    dests::Dest,
    hardware::{Direction, HardwareConfig},
    sources::Source,
    state::AppState,
    streams::StreamsConfig,
};

pub use graph::routes;

// ---------- La reprise des réglages d'avant ----------

/// `dest-pins.json` : les épingles d'avant, qui ne servent plus ; il dit que la reprise est faite.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
struct Pins {
    pins: BTreeSet<String>,
    /// Les interrupteurs ont été repris (une fois).
    switches: bool,
}

fn pins_path(dir: &Path) -> PathBuf {
    dir.join("dest-pins.json")
}

/// Une fois, au premier démarrage avec un interrupteur par flux, pour que rien ne change à
/// l'antenne :
/// - une mire, une entrée réseau, une source AES67 coupée mais dont on se sert (reliée, ou prise
///   par un plugin) tournait : allumée ;
/// - une sortie NDI épinglée envoyait du noir : allumée ; une sortie IP ou NDI allumée sans rien à
///   envoyer n'envoyait rien : coupée (elle enverrait du noir).
pub fn migrate(s: &AppState) {
    if let Err(e) = migrate_in(&s.data_dir) {
        tracing::warn!("flux : la reprise des interrupteurs attendra le prochain démarrage : {e}");
    }
}

fn migrate_in(dir: &Path) -> Result<(), String> {
    use strata_core::files::{read_json, write_json};
    let path = pins_path(dir);
    let mut done = read_json::<Pins>(&path).unwrap_or_default();
    if done.switches {
        return Ok(());
    }
    // Des réglages illisibles ne disent pas « rien » : la reprise attend qu'ils se lisent.
    fn readable<T: serde::de::DeserializeOwned>(p: PathBuf) -> Result<bool, String> {
        match (p.exists(), read_json::<T>(&p).is_some()) {
            (false, _) => Ok(false),
            (true, true) => Ok(true),
            _ => Err(format!("{} illisible", p.display())),
        }
    }
    let failed = |e: std::io::Error| e.to_string();
    let used = used_in_files(dir);
    let mut on: Vec<String> = Vec::new();
    let mut cut: Vec<String> = Vec::new();
    let hw_path = HardwareConfig::path(dir);
    if readable::<HardwareConfig>(hw_path.clone())? {
        let _w = crate::hardware::write_lock();
        let mut hw = HardwareConfig::load(dir);
        for o in &mut hw.ndi_outputs {
            let empty = o.source.trim().is_empty() && o.plugin.is_empty();
            let run = if empty { done.pins.contains(&format!("ndi:{}", o.id)) } else { o.enabled };
            if run != o.enabled {
                if run { &mut on } else { &mut cut }.push(o.name.clone());
                o.enabled = run;
            }
        }
        write_json(&hw_path, &hw, false).map_err(failed)?;
    }
    if readable::<StreamsConfig>(dir.join("streams.json"))? {
        let _w = crate::streams::write_lock();
        let mut c = StreamsConfig::load(dir);
        for i in c.inputs.iter_mut().filter(|i| !i.enabled && !listens(i) && used.contains(&format!("stream-in/{}", i.id))) {
            i.enabled = true;
            on.push(i.name.clone());
        }
        for o in c.outputs.iter_mut().filter(|o| o.enabled && o.source.trim().is_empty() && o.plugin.is_empty()) {
            o.enabled = false;
            cut.push(o.name.clone());
        }
        c.save(dir)?;
    }
    if readable::<crate::patterns::PatternsConfig>(crate::patterns::PatternsConfig::path(dir))? {
        let _w = crate::patterns::write_lock();
        let mut c = crate::patterns::PatternsConfig::load(dir);
        for g in c.generators.iter_mut().filter(|g| !g.enabled && used.contains(&format!("pattern/{}", g.id))) {
            g.enabled = true;
            on.push(g.name.clone());
        }
        c.save(dir).map_err(failed)?;
    }
    for key in used.iter().filter(|k| k.starts_with("aes67/")) {
        crate::sources::meta::update(dir, key, |m| m.enabled = Some(true))?;
        on.push(key.clone());
    }
    if !on.is_empty() || !cut.is_empty() {
        tracing::info!("flux : interrupteurs repris ; allumés : [{}] ; coupés (rien à envoyer) : [{}]", on.join(", "), cut.join(", "));
    }
    done.switches = true;
    write_json(&path, &done, false).map_err(failed)
}

/// Les clés de sources écrites dans les réglages du Core et des plugins : reliées à une sortie,
/// prises par une entrée.
fn used_in_files(dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    crate::hardware::ndi_in::each_text(dir, &mut |x| {
        if ["pattern/", "stream-in/", "aes67/"].iter().any(|p| x.starts_with(p)) {
            // Le son d'une source est `<clé>/audio`.
            out.insert(x.strip_suffix("/audio").unwrap_or(x).to_string());
        }
    });
    out
}

// ---------- Les entrées des plugins, vues en dernier ----------

/// (plugin, entrée, source) : ce que les entrées des plugins ont pris, à leur dernière lecture
/// (`inputs::taken`). La règle s'en sert sans demander aux plugins (jamais d'attente).
static INPUTS: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
/// Celles qui ne font que mesurer (`Input::monitor`) : (plugin, entrée).
static MONITORS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Les entrées des plugins viennent d'être lues.
pub fn note_inputs(v: &[(String, crate::inputs::Input)]) {
    *INPUTS.lock().unwrap_or_else(|e| e.into_inner()) = v.iter().map(|(p, i)| (p.clone(), i.id.clone(), i.source.clone())).collect();
    *MONITORS.lock().unwrap_or_else(|e| e.into_inner()) = v.iter().filter(|(_, i)| i.monitor).map(|(p, i)| (p.clone(), i.id.clone())).collect();
}

/// Une entrée vient de changer de source (ici) : vue tout de suite.
pub fn note_input(plugin: &str, input: &str, source: &str) {
    let mut g = INPUTS.lock().unwrap_or_else(|e| e.into_inner());
    match g.iter_mut().find(|(p, i, _)| p == plugin && i == input) {
        Some(x) => x.2 = source.to_string(),
        None => g.push((plugin.to_string(), input.to_string(), source.to_string())),
    }
}

pub(crate) fn inputs_seen() -> Vec<(String, String, String)> {
    INPUTS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Les entrées dont le plugin renvoie quelque chose : sans celles qui ne font que mesurer.
pub(crate) fn inputs_sent_on() -> Vec<(String, String, String)> {
    let m = MONITORS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    inputs_seen().into_iter().filter(|(p, i, _)| !m.iter().any(|(a, b)| a == p && b == i)).collect()
}

// ---------- La règle, sur l'état du serveur ----------

/// Une entrée réseau que le Core attend (l'émetteur se connecte à lui).
pub fn listens(i: &crate::streams::InputCfg) -> bool {
    crate::streams::listens(i)
}

/// La source d'une destination ou d'une entrée de plugin : celle dont c'est la clé, l'image ou un
/// son (par son nom, puis par son flux MXL : `air/A` et `uuid:<id>` sont le même).
pub fn source_of<'a>(feed: &str, sources: &'a [Source]) -> Option<&'a Source> {
    if feed.is_empty() {
        return None;
    }
    let named = |x: &&Source| x.video.as_deref() == Some(feed) || x.audio.iter().any(|a| a == feed);
    sources.iter().find(|x| x.key == feed).or_else(|| sources.iter().find(named)).or_else(|| {
        let id = crate::sources::flow_of(feed);
        sources.iter().find(|x| x.video.iter().chain(x.audio.iter()).any(|n| crate::sources::flow_of(n) == id))
    })
}

/// Ce qu'est une source pour la règle.
pub fn kind_of(src: &Source, hw: &HardwareConfig, streams: &StreamsConfig) -> rule::Kind {
    let (head, rest) = src.key.split_once('/').unwrap_or((src.key.as_str(), ""));
    match head {
        "sdi" => rule::Kind::Sdi,
        "2110in" if crate::sources::unset_receiver(hw, rest) => rule::Kind::Unset,
        "2110in" => {
            let members: Vec<_> = hw.flows.iter().filter(|f| f.direction == Direction::Input && f.group_key() == rest).collect();
            rule::Kind::Rx2110 { nmos: members.iter().any(|f| f.set_by == "nmos" && !f.off) }
        }
        "stream-in" => rule::Kind::Ip { listens: streams.inputs.iter().find(|i| i.id == rest).is_some_and(listens) },
        "ndi-in" | "aes67" => rule::Kind::Network,
        "pattern" => rule::Kind::Pattern,
        _ => rule::Kind::Outside,
    }
}

/// Qui se sert des sources : les destinations reliées, les entrées des plugins, les plugins qui
/// les lisent (par leur nom).
pub fn uses_of(s: &AppState, sources: &[Source], dests: &[Dest]) -> rule::Uses {
    let mut u = rule::Uses { linked: linked_of(sources, dests), ..rule::Uses::default() };
    let name = |app: &str| s.apps.get(app).map_or(app.to_string(), |a| a.manifest.name);
    for (p, _, source) in inputs_seen() {
        if !source.is_empty() {
            u.inputs.entry(source).or_insert_with(|| name(&p));
        }
    }
    for (key, apps) in crate::sources::quota::readers() {
        if let Some(a) = apps.first() {
            u.readers.insert(key, name(a));
        }
    }
    u
}

/// Les sources reliées à une destination, allumée ou non.
pub fn linked_of(sources: &[Source], dests: &[Dest]) -> HashSet<String> {
    dests.iter().filter_map(|d| source_of(&d.source, sources)).map(|src| src.key.clone()).collect()
}

/// Ce que la règle décide pour chaque source du serveur, par clé.
#[derive(Clone, Debug, Default)]
pub struct Decisions {
    pub map: HashMap<String, rule::Decision>,
}

impl Decisions {
    pub fn get(&self, key: &str) -> Option<&rule::Decision> {
        self.map.get(key)
    }

    /// Active d'après la règle ; inconnue : comme son interrupteur le dit (`default`).
    pub fn runs(&self, key: &str, default: bool) -> bool {
        self.map.get(key).map_or(default, rule::Decision::active)
    }
}

/// La règle sur ces sources et ces destinations.
pub fn decide_all(s: &AppState, sources: &[Source], dests: &[Dest], hw: &HardwareConfig, streams: &StreamsConfig) -> Decisions {
    let uses = uses_of(s, sources, dests);
    let map = sources.iter().map(|src| (src.key.clone(), rule::decide(kind_of(src, hw, streams), src.enabled, &src.key, &uses))).collect();
    Decisions { map }
}

/// La règle maintenant (sur la liste des sources gardée une seconde, relue dès qu'un réglage
/// change).
pub fn decisions(s: &AppState) -> Decisions {
    let hw = HardwareConfig::load(&s.data_dir);
    let streams = StreamsConfig::load(&s.data_dir);
    let sources = crate::sources::recent(s);
    let dests = crate::dests::usable(s, &streams, &hw);
    decide_all(s, &sources, &dests, &hw, &streams)
}

/// Applique la règle aux réglages du matériel avant de les donner aux flux (sans les écrire) :
/// une destination NDI réservée à un plugin attend qu'il la lance ; le reste suit son interrupteur.
pub fn effective_hw(cfg: &mut HardwareConfig) {
    for o in cfg.ndi_outputs.iter_mut() {
        o.enabled = rule::output_runs(o.enabled, &o.source, &o.plugin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{ndi_out::NdiOutput, Essence, Flow};

    fn flow(id: &str, dir: Direction, enabled: bool) -> Flow {
        Flow { id: id.into(), name: id.into(), direction: dir, essence: Essence::Video, enabled, red: "239.1.1.1:5004".parse().unwrap(), ..Flow::default() }
    }

    #[test]
    fn an_input_that_only_measures_sends_nothing_on() {
        let i = |id: &str, monitor| crate::inputs::Input { id: id.into(), source: "plugin/gfx/pgm".into(), monitor, ..Default::default() };
        note_inputs(&[("t-probe".into(), i("return", true)), ("t-mv".into(), i("1", false))]);
        let of = |l: Vec<(String, String, String)>| l.into_iter().map(|x| x.0).filter(|p| p.starts_with("t-")).collect::<Vec<_>>();
        assert_eq!((of(inputs_seen()), of(inputs_sent_on())), (vec!["t-probe".to_string(), "t-mv".into()], vec!["t-mv".to_string()]));
        note_inputs(&[]);
    }

    #[test]
    fn every_flow_follows_its_switch() {
        let mut cfg = HardwareConfig {
            flows: vec![flow("cam1", Direction::Input, true), flow("cam2", Direction::Input, false), flow("pgm", Direction::Output, true)],
            ndi_outputs: vec![
                NdiOutput { id: "a".into(), enabled: true, source: "pattern/bars".into(), ..Default::default() },
                NdiOutput { id: "b".into(), enabled: true, ..Default::default() },
                NdiOutput { id: "c".into(), ..Default::default() },
                NdiOutput { id: "d".into(), enabled: true, plugin: "air".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        effective_hw(&mut cfg);
        assert_eq!(cfg.flows.iter().map(|f| f.enabled).collect::<Vec<_>>(), [true, false, true], "linked or not");
        let ndi: Vec<bool> = cfg.ndi_outputs.iter().map(|o| o.enabled).collect();
        assert_eq!(ndi, [true, true, false, false], "on: black without a source; held by a plugin: it starts it");
    }

    #[test]
    fn the_switches_are_carried_over_once() {
        use crate::{
            patterns::PatternsConfig,
            streams::{InputCfg, OutputCfg},
        };
        let dir = std::env::temp_dir().join(format!("strata-flows-switches-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("app-data/livecut")).unwrap();
        let hw = HardwareConfig {
            flows: vec![Flow { feed: "pattern/bars".into(), ..flow("pgm", Direction::Output, true) }],
            ndi_outputs: vec![
                NdiOutput { id: "black".into(), name: "Noir".into(), ..Default::default() },
                NdiOutput { id: "idle".into(), name: "Rien".into(), enabled: true, ..Default::default() },
                NdiOutput { id: "air".into(), name: "Air".into(), enabled: true, plugin: "air".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        strata_core::files::write_json(&HardwareConfig::path(&dir), &hw, false).unwrap();
        let web = |id: &str| InputCfg { id: id.into(), name: id.into(), url: "https://x/live.m3u8".into(), enabled: false, ..Default::default() };
        let srt = InputCfg { url: "srt://0.0.0.0:9000?mode=listener".into(), ..web("srt") };
        let out = |id: &str, source: &str| OutputCfg {
            id: id.into(),
            name: id.into(),
            enabled: true,
            source: source.into(),
            url: "rtmp://x/live".into(),
            ..Default::default()
        };
        StreamsConfig { inputs: vec![web("used"), web("unused"), srt], outputs: vec![out("fb", ""), out("yt", "stream-in/srt")], ..Default::default() }
            .save(&dir)
            .unwrap();
        let mut p = PatternsConfig::default();
        for id in ["bars", "alone"] {
            p.generators.push(crate::patterns::Generator { id: id.into(), name: id.into(), enabled: false, ..Default::default() });
        }
        p.save(&dir).unwrap();
        std::fs::write(dir.join("app-data/livecut/settings.json"), r#"{"cams": [{"source": "stream-in/used"}, "aes67/239.1.1.1:5004/audio"]}"#).unwrap();
        std::fs::write(pins_path(&dir), r#"{"pins": ["ndi:black", "2110:pgm"], "receivers_pinned": true}"#).unwrap();

        migrate_in(&dir).unwrap();
        let ndi = |d: &Path| HardwareConfig::load(d).ndi_outputs.iter().map(|o| o.enabled).collect::<Vec<_>>();
        assert_eq!(ndi(&dir), [true, false, true], "pinned: its black goes on; nothing to send: cut; held: as it was");
        let s = StreamsConfig::load(&dir);
        assert_eq!(s.inputs.iter().map(|i| i.enabled).collect::<Vec<_>>(), [true, false, false], "used by a plugin; unused; cut by hand (listens)");
        assert_eq!(s.outputs.iter().map(|o| o.enabled).collect::<Vec<_>>(), [false, true]);
        let on = |d: &Path| PatternsConfig::load(d).generators.iter().map(|g| (g.id.clone(), g.enabled)).collect::<HashMap<_, _>>();
        assert_eq!((on(&dir)["bars"], on(&dir)["alone"]), (true, false), "linked to an output; unused");
        assert_eq!(crate::sources::meta::load(&dir)["aes67/239.1.1.1:5004"].enabled, Some(true));

        // Coupée ensuite : un nouveau démarrage ne la rallume pas.
        let mut p = PatternsConfig::load(&dir);
        p.generators.iter_mut().for_each(|g| g.enabled = false);
        p.save(&dir).unwrap();
        migrate_in(&dir).unwrap();
        assert!(!on(&dir)["bars"], "once");
        // Illisible : rien n'est touché, la reprise attend.
        std::fs::remove_file(pins_path(&dir)).unwrap();
        std::fs::write(HardwareConfig::path(&dir), b"{ not json").unwrap();
        assert!(migrate_in(&dir).is_err());
        assert!(!pins_path(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_source_of_a_feed() {
        let src = |key: &str, video: &str, audio: &[&str]| Source {
            key: key.into(),
            label: key.into(),
            name: key.into(),
            logo: None,
            kind: "2110",
            way: "in",
            video: (!video.is_empty()).then(|| video.to_string()),
            audio: audio.iter().map(|a| a.to_string()).collect(),
            data: None,
            enabled: true,
            relay: None,
            proxy: None,
            raw: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        };
        let all = vec![src("2110in/cam1", "2110/cam1-v", &["2110/cam1-a"]), src("pattern/bars", "pattern/bars", &["pattern/bars/audio"])];
        assert_eq!(source_of("2110/cam1-v", &all).map(|x| x.key.as_str()), Some("2110in/cam1"));
        assert_eq!(source_of("2110/cam1-a", &all).map(|x| x.key.as_str()), Some("2110in/cam1"), "a sound of it");
        assert_eq!(source_of("pattern/bars", &all).map(|x| x.key.as_str()), Some("pattern/bars"));
        assert!(source_of("sdi/c0/1", &all).is_none() && source_of("", &all).is_none());
    }
}
