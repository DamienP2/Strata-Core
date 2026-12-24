//! Le routage vu comme un graphe (Flux › Routage) et la règle d'activation « non relié = non
//! activé » (voir [`rule`]).
//!
//! - [`graph`] : `GET /api/flows/graph` (les nœuds, leurs ports, les liens et leur état), `POST
//!   /api/flows/link` (relier ou couper tout de suite, l'état d'avant rendu pour l'annuler), `PUT
//!   /api/flows/pin` (épingler).
//! - [`remove`] : `POST /api/flows/delete` (supprimer un flux et ses liaisons, tout de suite).
//! - La règle est appliquée là où les flux sont tenus : `hardware::reconcile_inputs` (receivers et
//!   senders ST 2110, sorties SDI et NDI), `streams::reconcile` (entrées réseau),
//!   `patterns::reconcile` (mires) et `sources::keep_active` (sources NDI et AES67). Les réglages
//!   ne sont pas réécrits : la règle choisit ce qui tourne, d'après eux et les liens du moment.
//! - Ce qui fait changer la règle sans toucher aux réglages (un plugin qui se met à lire une
//!   source, une entrée de plugin qui en prend une) est revu toutes les 5 s, et aussitôt quand une
//!   lecture réveille une source en veille ([`touch`]).
//!
//! Les épingles des destinations (« garder le noir » : un sender ST 2110 ou une destination NDI
//! non reliés envoient du noir) sont dans `<données>/dest-pins.json`. À la première mise en route
//! de la règle, les senders ST 2110 allumés et non reliés y sont mis : ils envoyaient du noir, ils
//! continuent. Les épingles des sources sont leurs interrupteurs (voir [`rule`]).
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
    state::{AppState, Shared},
    streams::StreamsConfig,
};

pub use graph::routes;

// ---------- Les épingles des destinations ----------

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
struct Pins {
    pins: BTreeSet<String>,
    /// Les receivers ST 2110 d'avant la règle ont été épinglés (une fois : ni ceux créés ensuite,
    /// ni une épingle retirée depuis).
    receivers_pinned: bool,
}

static PINS_LOCK: Mutex<()> = Mutex::new(());

fn pins_path(dir: &Path) -> PathBuf {
    dir.join("dest-pins.json")
}

/// Les destinations épinglées (leur id dans `/api/destinations`).
pub fn dest_pins(dir: &Path) -> BTreeSet<String> {
    strata_core::files::read_json::<Pins>(&pins_path(dir)).map(|p| p.pins).unwrap_or_default()
}

/// Une destination qu'on peut épingler (garder le noir) : un sender ST 2110 ou une destination NDI.
pub fn pinnable(d: &Dest) -> bool {
    matches!(d.kind, "2110" | "ndi")
}

/// Épingle ou désépingle une destination ; rend l'état d'avant.
pub fn set_dest_pin(dir: &Path, id: &str, on: bool) -> Result<bool, String> {
    let _g = PINS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = strata_core::files::read_json::<Pins>(&pins_path(dir)).unwrap_or_default();
    let was = p.pins.contains(id);
    if on {
        p.pins.insert(id.to_string());
    } else {
        p.pins.remove(id);
    }
    if was != on {
        strata_core::files::write_json(&pins_path(dir), &p, false).map_err(|e| format!("cannot save the pins: {e}"))?;
    }
    Ok(was)
}

/// Une fois, au premier démarrage avec la règle (rien ne change à l'antenne) :
/// - les senders ST 2110 allumés et non reliés envoyaient du noir : épinglés, ils continuent ;
/// - les receivers ST 2110 étaient tous reçus : épinglés (`keepActive`), ils le restent. Un
///   receiver créé ensuite ne l'est pas, une épingle retirée ne revient pas.
pub fn migrate(s: &AppState) {
    // Des réglages du matériel illisibles ne disent pas « aucun receiver » : la migration attend
    // qu'ils se lisent (sinon le marqueur serait posé sans avoir épinglé personne).
    let path = HardwareConfig::path(&s.data_dir);
    if !readable(&path) {
        tracing::warn!("flux : {} illisible, l'épingle des receivers ST 2110 attendra", path.display());
        return;
    }
    migrate_in(&s.data_dir, &HardwareConfig::load(&s.data_dir));
}

/// Absent (un serveur neuf), ou lisible.
fn readable(path: &Path) -> bool {
    !path.exists() || strata_core::files::read_json::<HardwareConfig>(path).is_some()
}

fn migrate_in(dir: &Path, hw: &HardwareConfig) {
    let _g = PINS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = pins_path(dir);
    let mut pins = if path.exists() {
        strata_core::files::read_json::<Pins>(&path).unwrap_or_default()
    } else {
        let p = Pins { pins: first_pins(hw), receivers_pinned: false };
        if !p.pins.is_empty() {
            tracing::info!("flux : {} senders ST 2110 non reliés épinglés (ils gardent le noir)", p.pins.len());
        }
        p
    };
    if !pins.receivers_pinned {
        let receivers = first_receivers(hw);
        for key in &receivers {
            if let Err(e) = crate::sources::meta::update(dir, key, |m| m.keep_active = true) {
                tracing::warn!("flux : impossible d'épingler {key} : {e}");
                return;
            }
        }
        if !receivers.is_empty() {
            tracing::info!("flux : {} receivers ST 2110 épinglés (ils restent reçus)", receivers.len());
        }
        pins.receivers_pinned = true;
    }
    if let Err(e) = strata_core::files::write_json(&path, &pins, false) {
        tracing::warn!("flux : impossible d'enregistrer les épingles : {e}");
    }
}

/// Les receivers ST 2110 réglés (avec leurs adresses), hors NMOS, par clé de source.
fn first_receivers(hw: &HardwareConfig) -> BTreeSet<String> {
    hw.flows.iter().filter(|f| f.direction == Direction::Input && !f.unset() && f.set_by != "nmos").map(|f| format!("2110in/{}", f.group_key())).collect()
}

/// Les senders allumés, ni reliés ni réservés, pas allumés par NMOS.
fn first_pins(hw: &HardwareConfig) -> BTreeSet<String> {
    crate::dests::st2110_senders(hw)
        .filter(|f| {
            let g = f.group_key();
            let members: Vec<_> = hw.flows.iter().filter(|x| x.direction == Direction::Output && x.group_key() == g).collect();
            members.iter().any(|x| x.enabled) && members.iter().all(|x| x.feed.trim().is_empty() && x.plugin.is_empty() && x.set_by != "nmos")
        })
        .map(|f| crate::hardware::st2110_dest(f.group_key()))
        .collect()
}

// ---------- Les entrées des plugins, vues en dernier ----------

/// (plugin, entrée, source) : ce que les entrées des plugins ont pris, à leur dernière lecture
/// (`inputs::taken`). La règle s'en sert sans demander aux plugins (jamais d'attente).
static INPUTS: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

/// Les entrées des plugins viennent d'être lues.
pub fn note_inputs(v: &[(String, crate::inputs::Input)]) {
    *INPUTS.lock().unwrap_or_else(|e| e.into_inner()) = v.iter().map(|(p, i)| (p.clone(), i.id.clone(), i.source.clone())).collect();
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
            let nmos = members.iter().any(|f| f.set_by == "nmos").then(|| members.iter().any(|f| f.enabled));
            rule::Kind::Rx2110 { nmos }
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

/// Les sources reliées à une destination, allumée ou non : relier la réveille (la sortie
/// désactivée n'envoie rien, mais la source se tient prête), couper le lien la remet en veille.
pub fn linked_of(sources: &[Source], dests: &[Dest]) -> HashSet<String> {
    dests.iter().filter_map(|d| source_of(&d.source, sources)).map(|src| src.key.clone()).collect()
}

/// Ce que la règle décide pour chaque source du serveur, par clé.
#[derive(Clone, Debug, Default)]
pub struct Decisions {
    pub map: HashMap<String, rule::Decision>,
    /// Les sources épinglées (`keepActive`) : leur interrupteur allumé, ou pour un receiver ST
    /// 2110 (qui n'en a pas : il est branché dès qu'il a ses adresses) son épingle.
    pub pinned: HashSet<String>,
}

impl Decisions {
    pub fn get(&self, key: &str) -> Option<&rule::Decision> {
        self.map.get(key)
    }

    pub fn pinned(&self, key: &str) -> bool {
        self.pinned.contains(key)
    }

    /// Active d'après la règle ; inconnue : comme son interrupteur le dit (`default`).
    pub fn runs(&self, key: &str, default: bool) -> bool {
        self.map.get(key).map_or(default, rule::Decision::active)
    }

    fn active_set(&self) -> BTreeSet<String> {
        self.map.iter().filter(|(_, d)| d.active()).map(|(k, _)| k.clone()).collect()
    }
}

/// La règle sur ces sources et ces destinations.
pub fn decide_all(s: &AppState, sources: &[Source], dests: &[Dest], hw: &HardwareConfig, streams: &StreamsConfig) -> Decisions {
    let uses = uses_of(s, sources, dests);
    let meta = crate::sources::meta::shared(&s.data_dir);
    let pinned: HashSet<String> = sources.iter().filter(|src| pin_of(src, meta.get(&src.key))).map(|src| src.key.clone()).collect();
    let map = sources.iter().map(|src| (src.key.clone(), rule::decide(kind_of(src, hw, streams), pinned.contains(&src.key), &src.key, &uses))).collect();
    Decisions { map, pinned }
}

/// L'épingle d'une source : son interrupteur ; pour un receiver ST 2110, `keepActive` de
/// `source-meta.json` (sans : en veille tant que rien ne s'en sert).
pub fn pin_of(src: &Source, meta: Option<&crate::sources::meta::Meta>) -> bool {
    if src.key.starts_with("2110in/") {
        meta.is_some_and(|m| m.keep_active)
    } else {
        src.enabled
    }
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

/// La règle, pour l'appliquer (les flux sont remis en accord avec elle) : retenue, [`review`] ne
/// relance rien tant qu'elle ne change pas.
pub fn applying(s: &AppState) -> Decisions {
    let d = decisions(s);
    applied(&d);
    d
}

/// Les sources actives au dernier passage de la règle.
static APPLIED: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

/// La règle vient d'être appliquée.
fn applied(d: &Decisions) {
    *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(d.active_set());
}

fn was_applied(d: &Decisions) -> bool {
    APPLIED.lock().unwrap_or_else(|e| e.into_inner()).as_ref() == Some(&d.active_set())
}

/// Revoit la règle (toutes les 5 s) : ce qui tourne change, les flux sont remis en accord.
pub fn review(s: &Shared) -> Decisions {
    let hw = HardwareConfig::load(&s.data_dir);
    let streams = StreamsConfig::load(&s.data_dir);
    let sources = crate::sources::recent(s);
    let dests = crate::dests::usable(s, &streams, &hw);
    let d = decide_all(s, &sources, &dests, &hw, &streams);
    if !was_applied(&d) {
        crate::hardware::reconcile_soon(s);
    }
    d
}

/// Une source vient d'être lue (une appli, un plugin) : en veille, elle se réveille sans attendre
/// (la lecture est notée avant, `quota::note_read`).
pub fn touch(s: &Shared, src: &Source) {
    let runs = wake(s, &src.key);
    // NDI, AES67 : reçues tout de suite (sans attendre le tour suivant).
    if runs && crate::sources::discovered(&src.key) {
        crate::sources::keep_receiving(s, &Source { enabled: true, ..src.clone() });
    }
}

/// Un sender ST 2110 envoie-t-il (ce qu'annonce NMOS : `master_enable`, `subscription.active`) ?
/// Allumé, et relié, allumé par NMOS ou épinglé (voir [`effective_hw`]).
pub fn sender_on(s: &AppState, hw: &HardwareConfig, f: &crate::hardware::Flow) -> bool {
    if f.direction != Direction::Output {
        return f.enabled;
    }
    let mut one = HardwareConfig {
        flows: hw.flows.iter().filter(|x| x.direction == Direction::Output && x.group_key() == f.group_key()).cloned().collect(),
        ..HardwareConfig::default()
    };
    let mxl = crate::hardware::mxl_of(s);
    let writing = |n: &str| mxl.as_ref().is_some_and(|m| m.is_active(crate::sources::flow_of(n)));
    effective_hw(&mut one, &Decisions::default(), &dest_pins(&s.data_dir), &writing);
    one.flows.iter().find(|x| x.id == f.id).is_some_and(|x| x.enabled)
}

/// La source `key` vient d'être lue : la règle est revue si elle n'est pas déjà active (les flux
/// remis en accord aussitôt). Rend si elle tourne d'après la règle.
pub fn wake(s: &Shared, key: &str) -> bool {
    let known = APPLIED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.contains(key));
    known || review(s).runs(key, false)
}

/// Applique la règle aux réglages du matériel avant de les donner aux flux (sans les écrire) :
/// les receivers ST 2110 actifs reçoivent, les autres non ; un sender envoie s'il est relié (une
/// source, un plugin, une appli qui écrit son flux), allumé par NMOS ou épinglé ; une destination
/// NDI non reliée ne part pas, sauf épinglée.
pub fn effective_hw(cfg: &mut HardwareConfig, d: &Decisions, pins: &BTreeSet<String>, writing: &dyn Fn(&str) -> bool) {
    let groups: HashSet<String> = cfg.flows.iter().filter(|f| f.direction == Direction::Output).map(|f| f.group_key().to_string()).collect();
    let sender_on: HashMap<String, bool> = groups
        .into_iter()
        .map(|g| {
            let members: Vec<_> = cfg.flows.iter().filter(|f| f.direction == Direction::Output && f.group_key() == g).collect();
            let linked = members.iter().any(|f| !f.feed.trim().is_empty() || !f.plugin.is_empty() || writing(&format!("2110/{}", f.id)));
            let nmos = members.iter().any(|f| f.set_by == "nmos");
            let pinned = pins.contains(&crate::hardware::st2110_dest(&g));
            (g, rule::sender_runs(true, linked, nmos, pinned))
        })
        .collect();
    for f in cfg.flows.iter_mut() {
        match f.direction {
            Direction::Input => {
                if let Some(x) = d.get(&format!("2110in/{}", f.group_key())) {
                    // Le contrôleur NMOS peut n'avoir débranché que ce flux (l'image sans le son) : il
                    // ne reçoit plus, même quand le reste de la source tourne.
                    f.enabled = x.active() && !crate::sources::unplugged(f);
                }
            }
            Direction::Output => f.enabled = f.enabled && sender_on.get(f.group_key()).copied().unwrap_or(true),
        }
    }
    for o in cfg.ndi_outputs.iter_mut() {
        o.enabled = rule::ndi_runs(o.enabled, &o.source, &o.plugin, pins.contains(&format!("ndi:{}", o.id)));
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
    fn the_rule_on_the_hardware_settings() {
        let mut cfg = HardwareConfig {
            flows: vec![
                flow("cam1", Direction::Input, false),
                flow("cam2", Direction::Input, true),
                flow("pgm", Direction::Output, true),
                Flow { feed: "2110/cam1".into(), ..flow("clean", Direction::Output, true) },
                flow("black", Direction::Output, true),
                Flow { set_by: "nmos".into(), ..flow("ctrl", Direction::Output, true) },
                flow("app", Direction::Output, true),
            ],
            ndi_outputs: vec![
                NdiOutput { id: "a".into(), enabled: true, source: "pattern/bars".into(), ..Default::default() },
                NdiOutput { id: "b".into(), enabled: true, ..Default::default() },
                NdiOutput { id: "c".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let d = Decisions {
            map: [("2110in/cam1".to_string(), rule::Decision::Active(rule::Why::Linked)), ("2110in/cam2".to_string(), rule::Decision::Standby)].into(),
            ..Decisions::default()
        };
        let pins: BTreeSet<String> = ["2110:black".to_string(), "ndi:c".to_string()].into();
        let writing = |n: &str| n == "2110/app";
        effective_hw(&mut cfg, &d, &pins, &writing);
        let on = |id: &str| cfg.flows.iter().find(|f| f.id == id).unwrap().enabled;
        assert!(on("cam1"), "linked: received although its switch is off");
        assert!(!on("cam2"), "standby: not received");
        assert!(!on("pgm"), "unlinked sender: stopped");
        assert!(on("clean") && on("black") && on("ctrl") && on("app"), "linked, pinned, NMOS, written by an app");
        let ndi: Vec<bool> = cfg.ndi_outputs.iter().map(|o| o.enabled).collect();
        assert_eq!(ndi, [true, false, true], "an unlinked NDI destination only sends black when pinned");
    }

    #[test]
    fn an_essence_unplugged_by_nmos_stays_off() {
        use crate::hardware::Essence;
        let rx = |id: &str, essence: Essence, enabled| Flow { group: "cam1".into(), essence, set_by: "nmos".into(), ..flow(id, Direction::Input, enabled) };
        let mut cfg = HardwareConfig { flows: vec![rx("cam1", Essence::Video, false), rx("cam1-audio", Essence::Audio, true)], ..Default::default() };
        let d = Decisions { map: [("2110in/cam1".to_string(), rule::Decision::Active(rule::Why::Nmos))].into(), ..Decisions::default() };
        effective_hw(&mut cfg, &d, &BTreeSet::new(), &|_| false);
        assert_eq!(cfg.flows.iter().map(|f| f.enabled).collect::<Vec<_>>(), [false, true], "the picture is cut, its sound goes on");
    }

    #[test]
    fn a_linked_or_pinned_2110_receiver_keeps_its_sound() {
        use crate::hardware::Essence;
        let rx = |id: &str, essence: Essence| Flow { group: "cam1".into(), essence, ..flow(id, Direction::Input, true) };
        let base = HardwareConfig {
            flows: vec![rx("cam1", Essence::Video), rx("cam1-audio", Essence::Audio), rx("cam1-audio2", Essence::Audio)],
            ..Default::default()
        };
        let cases = [
            (rule::Decision::Active(rule::Why::Linked), true),
            (rule::Decision::Active(rule::Why::Pinned), true),
            (rule::Decision::Active(rule::Why::Nmos), true),
            (rule::Decision::Standby, false),
        ];
        for (d, on) in cases {
            let mut cfg = base.clone();
            let rule = Decisions { map: [("2110in/cam1".to_string(), d.clone())].into(), ..Decisions::default() };
            effective_hw(&mut cfg, &rule, &BTreeSet::new(), &|_| false);
            assert!(cfg.flows.iter().all(|f| f.enabled == on), "{d:?}: its picture and its sounds together");
        }
        // Une destination qui envoie son image la relie (ses sons avec) ; épinglé, il reste reçu.
        let cam = Source {
            key: "2110in/cam1".into(),
            label: "CAM 1".into(),
            name: "CAM 1".into(),
            logo: None,
            kind: "2110",
            way: "in",
            video: Some("2110/cam1".into()),
            audio: vec!["2110/cam1-audio".into(), "2110/cam1-audio2".into()],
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
        let sources = [cam];
        let mut uses = rule::Uses::default();
        for feed in ["2110/cam1", "2110/cam1-audio2"] {
            uses.linked.insert(source_of(feed, &sources).unwrap().key.clone());
        }
        assert_eq!(uses.linked.len(), 1);
        assert!(rule::decide(rule::Kind::Rx2110 { nmos: None }, false, "2110in/cam1", &uses).active());
        assert_eq!(rule::decide(rule::Kind::Rx2110 { nmos: None }, true, "2110in/cam1", &rule::Uses::default()), rule::Decision::Active(rule::Why::Pinned));
        // Ce que les sorties en lisent : ses deux sons, dans l'ordre ; un sender relié à lui aussi.
        assert_eq!(base.feed_sounds("2110/cam1"), ["2110/cam1-audio", "2110/cam1-audio2"]);
        let mut hw = base.clone();
        for (id, e) in [("pgm", Essence::Video), ("pgm-a1", Essence::Audio), ("pgm-a2", Essence::Audio)] {
            hw.flows.push(Flow { group: "pgm".into(), essence: e, feed: "2110/cam1".into(), ..flow(id, Direction::Output, true) });
        }
        let sent = hw.send_flows();
        assert_eq!((sent["pgm"].as_str(), sent["pgm-a1"].as_str(), sent["pgm-a2"].as_str()), ("2110/cam1", "2110/cam1-audio", "2110/cam1-audio2"));
        effective_hw(&mut hw, &Decisions::default(), &BTreeSet::new(), &|_| false);
        assert!(hw.flows.iter().filter(|f| f.direction == Direction::Output).all(|f| f.enabled), "the linked sender sends its sounds too");
    }

    #[test]
    fn existing_receivers_are_pinned_once() {
        let dir = std::env::temp_dir().join(format!("strata-flows-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pinned = |key: &str| crate::sources::meta::load(&dir).get(key).is_some_and(|m| m.keep_active);
        let mut hw = HardwareConfig { flows: vec![flow("cam1", Direction::Input, true), flow("pgm", Direction::Output, true)], ..Default::default() };
        migrate_in(&dir, &hw);
        assert!(pinned("2110in/cam1"), "an existing receiver keeps being received");
        assert_eq!(dest_pins(&dir), BTreeSet::from(["2110:pgm".to_string()]));
        // L'épingle retirée, un receiver créé ensuite, un nouveau démarrage : rien ne revient.
        crate::sources::meta::update(&dir, "2110in/cam1", |m| m.keep_active = false).unwrap();
        hw.flows.push(flow("cam2", Direction::Input, true));
        migrate_in(&dir, &hw);
        assert!(!pinned("2110in/cam1"), "an unpinned receiver stays unpinned");
        assert!(!pinned("2110in/cam2"), "a new receiver is not pinned");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_hardware_settings_do_not_end_the_migration() {
        let dir = std::env::temp_dir().join(format!("strata-flows-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = HardwareConfig::path(&dir);
        assert!(readable(&path), "a new server: nothing to wait for");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(!readable(&path));
        std::fs::write(&path, b"{}").unwrap();
        assert!(readable(&path));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_source_linked_to_a_disabled_destination_stays_linked() {
        let src = |key: &str, video: &str| Source {
            key: key.into(),
            label: key.into(),
            name: key.into(),
            logo: None,
            kind: "2110",
            way: "in",
            video: Some(video.into()),
            audio: vec![],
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
        let sources = [src("2110in/cam1", "2110/cam1"), src("2110in/cam2", "2110/cam2")];
        let dest = |id: &str, source: &str, enabled: bool| Dest {
            id: id.into(),
            kind: "2110",
            name: id.into(),
            plugin: String::new(),
            channel: String::new(),
            source: source.into(),
            enabled,
            audio_only: false,
            own: String::new(),
        };
        let linked = linked_of(&sources, &[dest("2110:pgm", "2110/cam1", false), dest("2110:clean", "", true)]);
        assert_eq!(linked, HashSet::from(["2110in/cam1".to_string()]));
        let uses = rule::Uses { linked, ..Default::default() };
        assert_eq!(rule::decide(rule::Kind::Rx2110 { nmos: None }, false, "2110in/cam1", &uses), rule::Decision::Active(rule::Why::Linked));
        assert_eq!(rule::decide(rule::Kind::Rx2110 { nmos: None }, false, "2110in/cam2", &uses), rule::Decision::Standby);
    }

    #[test]
    fn existing_unlinked_senders_are_pinned_once() {
        let hw = HardwareConfig {
            flows: vec![
                flow("pgm", Direction::Output, true),
                Flow { feed: "2110/cam1".into(), ..flow("clean", Direction::Output, true) },
                flow("off", Direction::Output, false),
                Flow { set_by: "nmos".into(), ..flow("ctrl", Direction::Output, true) },
                flow("cam1", Direction::Input, true),
            ],
            ..Default::default()
        };
        assert_eq!(first_pins(&hw), BTreeSet::from(["2110:pgm".to_string()]));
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
        // L'épingle : l'interrupteur, ou pour un receiver (qui n'en a pas) `keepActive`.
        let pinned = crate::sources::meta::Meta { keep_active: true, ..Default::default() };
        assert!(!pin_of(&all[0], None), "a receiver is not pinned by default");
        assert!(pin_of(&all[0], Some(&pinned)));
        assert!(pin_of(&all[1], None), "a pattern that is on");
    }
}
