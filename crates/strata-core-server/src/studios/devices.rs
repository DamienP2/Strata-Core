//! Les appareils d'un studio : ce que porte le mélangeur, ce qui enregistre, les lumières, et ce qui se
//! passe quand on l'allume et quand on l'éteint. Le Core les garde ; c'est le plugin qui leur parle.
use serde::{Deserialize, Serialize};

use super::{
    address,
    gear::{self, Depot},
    name, set, valid_id,
};

/// Ce que montre l'administrateur à la place d'un mot de passe gardé ; renvoyé tel quel, il ne change pas.
pub const MASK: &str = "••••••••";

/// Une entrée du mélangeur : ce qui y arrive.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Plug {
    pub n: u32,
    /// L'identifiant de vMix : le numéro change quand on déplace une entrée.
    pub key: String,
    /// Une caméra (son `id`), `pc` (l'ordinateur), `studio` (ce que compose Studio), `mics` (des micros),
    /// `call:<n>` (un invité à distance).
    pub what: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Mixer {
    /// `vmix`, `atem` ; vide : aucun, Studio coupe lui-même.
    pub kind: String,
    pub address: String,
    pub inputs: Vec<Plug>,
}

/// Un enregistreur à part.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Recorder {
    pub id: String,
    /// `hyperdeck`, `air` (une voie de Strata Air), ou `mixer` : l'enregistrement du mélangeur lui-même.
    pub kind: String,
    pub name: String,
    /// La voie d'Air (« E »), et le profil qu'elle enregistre (vide : le sien).
    pub channel: String,
    pub profile: String,
    pub address: String,
    pub user: String,
    pub password: String,
    /// Ce qu'il reçoit : `pgm`, `clean`, ou une caméra ; `iso` : le mélangeur et toutes ses entrées.
    pub records: String,
    /// La sortie AUX de l'ATEM qui l'alimente (0 : son câble ne change pas) : une émission choisit alors ce qu'il reçoit.
    pub aux: u8,
}

/// Où vont les fichiers (un serveur de Réglages › Fichiers), et ce que les nouvelles émissions enregistrent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Store {
    /// Avant le Core 0.5.239 : le seul serveur ; c'est maintenant le premier de `servers` où l'on copie, redit ici pour un
    /// plugin pas encore à jour.
    pub server: String,
    pub dir: String,
    pub records: Vec<String>,
    pub servers: Vec<Depot>,
    /// La taille de chaque copie est relue.
    pub verify: bool,
    /// Ce que ce serveur garde, en jours (0 : toujours) : les rushes, le reste.
    pub rushes: u32,
    pub films: u32,
}

pub const RECORDS: [&str; 6] = ["pgm", "mp3", "clean", "cams", "mics", "vertical"];

impl Default for Store {
    fn default() -> Store {
        let records = RECORDS[..5].iter().map(|r| r.to_string()).collect();
        Store { server: String::new(), dir: String::new(), records, servers: Vec::new(), verify: true, rushes: 0, films: 0 }
    }
}

/// Un projecteur du plan d'adressage.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Fixture {
    pub id: String,
    pub name: String,
    /// Son modèle, tel que la page le propose ; ce qui compte est `channels`.
    pub model: String,
    pub universe: u16,
    /// Son premier canal, 1 à 512.
    pub address: u16,
    /// Ce que commande chacun de ses canaux, dans l'ordre ([`CHANNELS`], ou une valeur fixe : « 0 », « 128 »).
    pub channels: Vec<String>,
    /// Les kelvins de son canal `cct`, à 0 et à 255.
    pub white: [u16; 2],
    /// Sur le plateau : `panel`, `spot`, `tube` ; vide : d'après son modèle.
    pub shape: String,
    /// Où il est (mètres), et sa hauteur (0 : pas placé).
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Ce qu'il éclaire : une place (son rang, « 1 »), `left`, `back` (les murs) ; vide : la table.
    pub aim: String,
}

/// `dim` intensité, `cct` température, `gm` vert-magenta, `x` passage du blanc à la couleur, puis les couleurs.
pub const CHANNELS: [&str; 8] = ["dim", "cct", "gm", "x", "r", "g", "b", "w"];

/// Un projecteur dans une ambiance. Absent : éteint.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Look {
    pub fixture: String,
    /// 0 à 100.
    pub level: u8,
    /// En kelvins.
    pub white: u16,
    /// « #rrggbb » ; vide : du blanc.
    pub color: String,
}

/// Une ambiance : une cue d'une séquence (grandMA3) ou d'un playback (CueCore), ou ce que donne chaque projecteur (node).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Scene {
    pub id: String,
    pub name: String,
    /// La séquence, ou le playback.
    pub sequence: u32,
    /// « 3 », « 3.5 ».
    pub cue: String,
    /// Le fondu, en millisecondes (node).
    pub fade: u32,
    pub looks: Vec<Look>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Lights {
    /// `ma3` (grandMA3 onPC ou console), `node` (le plugin envoie le DMX), `cuecore` ; vide : aucune.
    pub kind: String,
    pub address: String,
    /// 0 : celui d'usage (8000 pour grandMA3, 7000 pour CueCore).
    pub port: u16,
    /// node : `sacn` ou `artnet`.
    pub protocol: String,
    /// sACN en multicast ; l'adresse ne sert plus qu'à choisir la carte réseau.
    pub multicast: bool,
    /// sACN, 1 à 200.
    pub priority: u8,
    pub fixtures: Vec<Fixture>,
    /// Pour éteindre : une commande de grandMA3 (vide : les séquences des ambiances) ; `all` : tous les playbacks de CueCore.
    pub off: String,
    pub scenes: Vec<Scene>,
}

/// Ce que fait chaque appareil à un moment ; vide : rien.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Moment {
    /// Allumer : `show` (l'ambiance de l'émission) ; éteindre : `off` ; ou une ambiance.
    pub lights: String,
    /// Allumer : `on` ; éteindre : `standby` (à leur place, en veille) ou `home` (à leur place).
    pub cameras: String,
    /// Le preset de vMix (son fichier) ou la macro de l'ATEM (son numéro).
    pub mixer: String,
    /// `open`, `cut`.
    pub mics: String,
    /// `check` ; `copy` (arrêtés, fichiers copiés) ou `stop`.
    pub recorders: String,
    /// Allumer : `cue` (le premier clip prêt) ; éteindre : `stop`.
    pub players: String,
    /// L'écran de contrôle, puis les écrans du plateau commandés par le réseau : `on`, `off`.
    pub screen: String,
    pub walls: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Power {
    pub on: Moment,
    pub off: Moment,
    /// S'éteindre tout seul, sans tournage ni préparation depuis ce temps.
    pub auto: bool,
    pub minutes: u32,
}

impl Default for Power {
    fn default() -> Power {
        let m = |lights: &str, cameras: &str, mics: &str, recorders: &str, screen: &str| Moment {
            lights: lights.into(),
            cameras: cameras.into(),
            mixer: String::new(),
            mics: mics.into(),
            recorders: recorders.into(),
            players: if screen == "on" { "cue" } else { "stop" }.into(),
            screen: screen.into(),
            walls: screen.into(),
        };
        Power { on: m("show", "on", "open", "check", "on"), off: m("off", "standby", "cut", "copy", "off"), auto: true, minutes: 30 }
    }
}

/// Une ligne de texte : un compte, un dossier, un preset.
pub fn line(s: &str, most: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(most).collect()
}

pub fn mixer(m: Mixer, cams: &[String]) -> Result<Mixer, String> {
    let kind = match m.kind.as_str() {
        "" => return Ok(Mixer::default()),
        k @ ("vmix" | "atem") => k.to_string(),
        k => return Err(format!("not a mixer: {k}")),
    };
    let known = |w: &str| {
        ["pc", "studio", "mics"].contains(&w)
            || cams.iter().any(|c| c == w)
            || w.strip_prefix("call:").is_some_and(|n| n.parse::<u8>().is_ok_and(|n| n > 0))
            // Une autre source du studio, par l'identifiant de son entrée chez le plugin.
            || w.strip_prefix("in:").is_some_and(valid_id)
            // Un HyperDeck qui lit les vidéos.
            || w.strip_prefix("deck:").is_some_and(valid_id)
    };
    let mut seen = std::collections::HashSet::new();
    let mut inputs: Vec<Plug> = Vec::new();
    // Une caméra retirée libère son entrée ; plusieurs entrées peuvent porter des micros, le reste n'a qu'une place.
    for p in m.inputs.into_iter().filter(|p| known(&p.what) && p.n <= 65_535) {
        if inputs.iter().any(|x| x.n == p.n) || !(p.what == "mics" || seen.insert(p.what.clone())) {
            return Err("an input of the mixer carries one thing".into());
        }
        inputs.push(Plug { key: line(&p.key, 64), ..p });
    }
    inputs.sort_by_key(|p| p.n);
    Ok(Mixer { kind, address: address(&m.address)?, inputs })
}

pub fn recorders(l: Vec<Recorder>, cams: &[String], mixer: &Mixer) -> Result<Vec<Recorder>, String> {
    let mut ids = std::collections::HashSet::new();
    let mut out = Vec::new();
    if l.len() > 16 {
        return Err("16 recorders at most".into());
    }
    for r in l {
        if !valid_id(&r.id) || !ids.insert(r.id.clone()) {
            return Err("a recorder has its own id".into());
        }
        let own = match r.kind.as_str() {
            "mixer" => true,
            "hyperdeck" | "air" => false,
            k => return Err(format!("not a recorder: {k}")),
        };
        let air = r.kind == "air";
        // Sans mélangeur, il n'a plus d'enregistrement à lui.
        if own && (mixer.kind.is_empty() || out.iter().any(|x: &Recorder| x.kind == "mixer")) {
            continue;
        }
        let ok = ["pgm", "clean"].contains(&r.records.as_str()) || (own && r.records == "iso") || (!own && cams.contains(&r.records));
        let with = |s: &str| if own || air { String::new() } else { line(s, 128) };
        out.push(Recorder {
            name: name(&r.name)?,
            channel: if air { gear::voice(&r.channel) } else { String::new() },
            profile: if air { line(&r.profile, 64) } else { String::new() },
            address: if own || air { String::new() } else { address(&r.address)? },
            user: with(&r.user),
            password: if own || air { String::new() } else { r.password.chars().filter(|c| !c.is_control()).take(128).collect() },
            records: if ok { r.records } else { "pgm".into() },
            aux: if own || air || mixer.kind != "atem" { 0 } else { r.aux.min(24) },
            id: r.id,
            kind: r.kind,
        });
    }
    Ok(out)
}

pub fn store(s: Store) -> Store {
    let mut servers = gear::depots(s.servers);
    if servers.is_empty() && !s.server.trim().is_empty() {
        servers = gear::depots(vec![Depot { server: s.server, read: true, write: true, dir: s.dir }]);
    }
    let first = servers.iter().find(|d| d.write).cloned().unwrap_or_default();
    Store {
        server: first.server,
        dir: first.dir,
        servers,
        verify: s.verify,
        rushes: s.rushes.min(3650),
        films: s.films.min(3650),
        records: RECORDS.iter().filter(|r| s.records.iter().any(|x| x == *r)).map(|r| r.to_string()).collect(),
    }
}

pub fn lights(l: Lights) -> Result<Lights, String> {
    let mut ids = std::collections::HashSet::new();
    let mut scenes = Vec::new();
    for s in l.scenes.into_iter().take(40) {
        if !valid_id(&s.id) || ["show", "off"].contains(&s.id.as_str()) || !ids.insert(s.id.clone()) {
            return Err("an ambiance has its own id".into());
        }
        scenes.push(Scene { name: name(&s.name)?, ..s });
    }
    let base = Lights { kind: l.kind, address: address(&l.address)?, port: l.port, ..Lights::default() };
    match base.kind.as_str() {
        "" => Ok(Lights::default()),
        k @ ("ma3" | "cuecore") => {
            let core = k == "cuecore";
            for s in &mut scenes {
                s.cue = s.cue.trim().to_string();
                let cue =
                    !s.cue.is_empty() && s.cue.len() <= 8 && s.cue.bytes().all(|b| b.is_ascii_digit() || (b == b'.' && !core)) && s.cue.parse::<f64>().is_ok();
                if !(1..=if core { 16 } else { 9999 }).contains(&s.sequence) || !cue {
                    return Err(format!("{}: a {} and a cue are numbers", s.name, if core { "playback" } else { "sequence" }));
                }
                (s.fade, s.looks) = (0, Vec::new());
            }
            let off = if core {
                if l.off == "all" {
                    l.off
                } else {
                    String::new()
                }
            } else {
                line(&l.off, 200)
            };
            Ok(Lights { off, scenes, ..base })
        }
        "node" => {
            let fixtures = fixtures(l.fixtures)?;
            for s in &mut scenes {
                (s.sequence, s.cue, s.fade) = (0, String::new(), s.fade.min(60_000));
                let mut seen = std::collections::HashSet::new();
                s.looks.retain(|x| fixtures.iter().any(|f| f.id == x.fixture) && seen.insert(x.fixture.clone()));
                for x in &mut s.looks {
                    let hex = x.color.len() == 7 && x.color.starts_with('#') && x.color[1..].bytes().all(|b| b.is_ascii_hexdigit());
                    x.color = if hex { x.color.to_ascii_lowercase() } else { String::new() };
                    (x.level, x.white) = (x.level.min(100), x.white.clamp(1000, 20_000));
                }
            }
            let artnet = l.protocol == "artnet";
            let protocol = if artnet { "artnet" } else { "sacn" }.to_string();
            let priority = if l.priority == 0 { 90 } else { l.priority.min(200) };
            Ok(Lights { protocol, multicast: l.multicast && !artnet, priority, fixtures, scenes, port: 0, ..base })
        }
        k => Err(format!("not lights: {k}")),
    }
}

/// Le plan d'adressage : chaque projecteur dans son univers, sans en chevaucher un autre.
fn fixtures(l: Vec<Fixture>) -> Result<Vec<Fixture>, String> {
    if l.len() > 200 {
        return Err("200 fixtures at most".into());
    }
    let mut out: Vec<Fixture> = Vec::new();
    for f in l {
        if !valid_id(&f.id) || out.iter().any(|x| x.id == f.id) {
            return Err("a fixture has its own id".into());
        }
        let n = name(&f.name)?;
        if f.channels.is_empty() || f.channels.len() > 64 || !f.channels.iter().all(|c| CHANNELS.contains(&c.as_str()) || c.parse::<u8>().is_ok()) {
            return Err(format!("{n}: its channels are not known"));
        }
        let end = |x: &Fixture| x.address as usize + x.channels.len();
        if f.address == 0 || end(&f) > 513 || !(1..=63_999).contains(&f.universe) {
            return Err(format!("{n} goes past the 512 channels"));
        }
        if let Some(x) = out.iter().find(|x| x.universe == f.universe && (x.address as usize) < end(&f) && (f.address as usize) < end(x)) {
            return Err(format!("{n} and {} use the same channels", x.name));
        }
        let one = |v: &str, l: &[&str]| if l.contains(&v) { v.to_string() } else { String::new() };
        let place = f.aim.parse::<u8>().is_ok_and(|n| (1..=16).contains(&n));
        out.push(Fixture {
            name: n,
            model: line(&f.model, 80),
            white: f.white.map(|k| k.clamp(1000, 20_000)),
            shape: one(&f.shape, &["panel", "spot", "tube"]),
            aim: if place { f.aim } else { one(&f.aim, &["left", "back"]) },
            x: set::at(f.x),
            y: set::high(f.y),
            z: set::at(f.z),
            ..f
        });
    }
    Ok(out)
}

pub fn power(p: Power, lights: &Lights) -> Power {
    let one = |v: String, ok: &[&str]| if ok.contains(&v.as_str()) { v } else { String::new() };
    let scene = |v: String, own: &str| if v == own || lights.scenes.iter().any(|s| s.id == v) { v } else { String::new() };
    let (on, off) = (p.on, p.off);
    Power {
        on: Moment {
            lights: scene(on.lights, "show"),
            cameras: one(on.cameras, &["on"]),
            mixer: line(&on.mixer, 300),
            mics: one(on.mics, &["open"]),
            recorders: one(on.recorders, &["check"]),
            players: one(on.players, &["cue"]),
            screen: one(on.screen, &["on"]),
            walls: one(on.walls, &["on"]),
        },
        off: Moment {
            lights: scene(off.lights, "off"),
            cameras: one(off.cameras, &["standby", "home"]),
            mixer: line(&off.mixer, 300),
            mics: one(off.mics, &["cut"]),
            recorders: one(off.recorders, &["copy", "stop"]),
            players: one(off.players, &["stop"]),
            screen: one(off.screen, &["off"]),
            walls: one(off.walls, &["off"]),
        },
        auto: p.auto,
        minutes: p.minutes.clamp(5, 720),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mixer_and_what_it_carries() {
        let cams = ["c1".to_string(), "c2".to_string()];
        let p = |n, what: &str| Plug { n, what: what.into(), ..Plug::default() };
        let m = |inputs| Mixer { kind: "atem".into(), address: "10.0.0.5".into(), inputs };
        let l = mixer(m(vec![p(7, "studio"), p(1, "c1"), p(2, "gone"), p(8, "call:1"), p(1301, "mics"), p(1302, "mics")]), &cams).unwrap();
        assert_eq!(l.inputs.iter().map(|x| x.n).collect::<Vec<_>>(), [1, 7, 8, 1301, 1302]);
        assert!(mixer(m(vec![p(1, "c1"), p(1, "c2")]), &cams).is_err() && mixer(m(vec![p(1, "c1"), p(2, "c1")]), &cams).is_err());
        assert_eq!(mixer(Mixer { address: "x y".into(), ..Mixer::default() }, &cams).unwrap(), Mixer::default());
        let r = |id: &str, kind: &str, records: &str| Recorder {
            id: id.into(),
            kind: kind.into(),
            name: id.into(),
            records: records.into(),
            address: "10.0.0.6".into(),
            ..Recorder::default()
        };
        let l = recorders(vec![r("a", "hyperdeck", "c2"), r("b", "hyperdeck", "iso"), r("m", "mixer", "iso")], &cams, &l).unwrap();
        assert_eq!(l.iter().map(|x| (x.records.as_str(), x.address.as_str())).collect::<Vec<_>>(), [("c2", "10.0.0.6"), ("pgm", "10.0.0.6"), ("iso", "")]);
        assert!(recorders(vec![r("m", "mixer", "pgm")], &cams, &Mixer::default()).unwrap().is_empty());
    }

    #[test]
    fn lights_and_what_the_power_does() {
        let s = |id: &str, sequence, cue: &str| Scene { id: id.into(), name: "Débat".into(), sequence, cue: cue.into(), ..Scene::default() };
        let l = |scenes| Lights { kind: "ma3".into(), address: "10.0.0.7".into(), scenes, ..Lights::default() };
        let ok = lights(l(vec![s("a", 5, " 3.5 ")])).unwrap();
        assert_eq!(ok.scenes[0].cue, "3.5");
        for bad in [s("a", 0, "1"), s("a", 5, "1 ; Off"), s("a", 5, ""), s("off", 5, "1")] {
            assert!(lights(l(vec![bad])).is_err());
        }
        let mut p = Power { minutes: 0, ..Power::default() };
        p.on.lights = "a".into();
        p.off.lights = "gone".into();
        p.off.cameras = "home".into();
        let p = power(p, &ok);
        assert_eq!((p.on.lights.as_str(), p.off.lights.as_str(), p.off.cameras.as_str(), p.minutes), ("a", "", "home", 5));
        assert!(Power::default().auto && Power::default().minutes == 30);
        let s = store(Store {
            dir: "/Montage/../Studio 1/".into(),
            server: "nas".into(),
            records: vec!["cams".into(), "x".into(), "pgm".into()],
            ..Store::default()
        });
        assert_eq!((s.dir.as_str(), &s.records), ("Montage/Studio 1", &vec!["pgm".to_string(), "cams".into()]));
        // Le seul serveur d'avant devient le premier de la liste.
        assert!(s.servers.len() == 1 && s.servers[0].write && s.servers[0].read && s.verify);
    }

    #[test]
    fn a_node_and_its_fixtures() {
        let f = |id: &str, address, channels: &[&str]| Fixture {
            id: id.into(),
            name: id.into(),
            universe: 1,
            address,
            channels: channels.iter().map(|c| c.to_string()).collect(),
            white: [2700, 6500],
            ..Fixture::default()
        };
        let look = |id: &str, color: &str| Look { fixture: id.into(), level: 140, white: 4300, color: color.into() };
        let l = |fixtures| Lights {
            kind: "node".into(),
            address: "10.0.0.8".into(),
            fixtures,
            scenes: vec![Scene {
                id: "a".into(),
                name: "Débat".into(),
                looks: vec![look("f1", "#FF00aa"), look("gone", ""), look("f2", "rouge")],
                ..Scene::default()
            }],
            ..Lights::default()
        };
        let ok = lights(l(vec![f("f1", 1, &["dim", "cct", "128"]), f("f2", 4, &["dim"])])).unwrap();
        assert_eq!((ok.protocol.as_str(), ok.priority, ok.scenes[0].looks.len()), ("sacn", 90, 2));
        assert_eq!((ok.scenes[0].looks[0].level, ok.scenes[0].looks[0].color.as_str(), ok.scenes[0].looks[1].color.as_str()), (100, "#ff00aa", ""));
        for bad in [
            vec![f("f1", 1, &["dim", "cct"]), f("f2", 2, &["dim"])],
            vec![f("f1", 512, &["dim", "cct"])],
            vec![f("f1", 0, &["dim"])],
            vec![f("f1", 1, &["pan"])],
            vec![f("f1", 1, &[])],
        ] {
            assert!(lights(l(bad)).is_err());
        }
        assert!(lights(l(vec![f("f1", 512, &["dim"])])).is_ok());
        let c = |sequence, cue: &str| Lights {
            kind: "cuecore".into(),
            off: "all".into(),
            scenes: vec![Scene { id: "a".into(), name: "A".into(), sequence, cue: cue.into(), ..Scene::default() }],
            ..Lights::default()
        };
        assert_eq!(lights(c(16, "64")).unwrap().off, "all");
        assert!(lights(c(17, "1")).is_err() && lights(c(1, "1.5")).is_err());
    }
}
