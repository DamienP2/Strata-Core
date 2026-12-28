//! Les appareils d'un studio : ce que porte le mélangeur, ce qui enregistre, les lumières, et ce qui se
//! passe quand on l'allume et quand on l'éteint. Le Core les garde ; c'est le plugin qui leur parle.
use serde::{Deserialize, Serialize};

use super::{address, name, valid_id};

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
    /// `hyperdeck`, ou `mixer` : l'enregistrement du mélangeur lui-même.
    pub kind: String,
    pub name: String,
    pub address: String,
    pub user: String,
    pub password: String,
    /// Ce qu'il reçoit : `pgm`, `clean`, ou une caméra ; `iso` : le mélangeur et toutes ses entrées.
    pub records: String,
}

/// Où vont les fichiers (un serveur de Réglages › Fichiers), et ce que les nouvelles émissions enregistrent.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Store {
    pub server: String,
    pub dir: String,
    pub records: Vec<String>,
}

pub const RECORDS: [&str; 6] = ["pgm", "mp3", "clean", "cams", "mics", "vertical"];

impl Default for Store {
    fn default() -> Store {
        let records = RECORDS[..5].iter().map(|r| r.to_string()).collect();
        Store { server: String::new(), dir: String::new(), records }
    }
}

/// Une ambiance : une cue d'une séquence de grandMA3.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub sequence: u32,
    /// « 3 », « 3.5 ».
    pub cue: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Lights {
    /// `ma3` (grandMA3 onPC ou console) ; vide : aucune.
    pub kind: String,
    pub address: String,
    /// 0 : celui d'usage, 8000.
    pub port: u16,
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
    /// `on`, `off`.
    pub screen: String,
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
            screen: screen.into(),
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
        ["pc", "studio", "mics"].contains(&w) || cams.iter().any(|c| c == w) || w.strip_prefix("call:").is_some_and(|n| n.parse::<u8>().is_ok_and(|n| n > 0))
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
            "hyperdeck" => false,
            k => return Err(format!("not a recorder: {k}")),
        };
        // Sans mélangeur, il n'a plus d'enregistrement à lui.
        if own && (mixer.kind.is_empty() || out.iter().any(|x: &Recorder| x.kind == "mixer")) {
            continue;
        }
        let ok = ["pgm", "clean"].contains(&r.records.as_str()) || (own && r.records == "iso") || (!own && cams.contains(&r.records));
        let with = |s: &str| if own { String::new() } else { line(s, 128) };
        out.push(Recorder {
            name: name(&r.name)?,
            address: if own { String::new() } else { address(&r.address)? },
            user: with(&r.user),
            password: if own { String::new() } else { r.password.chars().filter(|c| !c.is_control()).take(128).collect() },
            records: if ok { r.records } else { "pgm".into() },
            id: r.id,
            kind: r.kind,
        });
    }
    Ok(out)
}

pub fn store(s: Store) -> Store {
    let dir = line(&s.dir, 300);
    // Jamais au-dessus du dossier du serveur.
    let dir: Vec<&str> = dir.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    Store {
        server: line(&s.server, 64),
        dir: dir.join("/"),
        records: RECORDS.iter().filter(|r| s.records.iter().any(|x| x == *r)).map(|r| r.to_string()).collect(),
    }
}

pub fn lights(l: Lights) -> Result<Lights, String> {
    match l.kind.as_str() {
        "" => return Ok(Lights::default()),
        "ma3" => {}
        k => return Err(format!("not lights: {k}")),
    }
    let mut ids = std::collections::HashSet::new();
    let mut scenes = Vec::new();
    for s in l.scenes.into_iter().take(40) {
        if !valid_id(&s.id) || ["show", "off"].contains(&s.id.as_str()) || !ids.insert(s.id.clone()) {
            return Err("an ambiance has its own id".into());
        }
        let cue = s.cue.trim().to_string();
        let number = !cue.is_empty() && cue.len() <= 8 && cue.bytes().all(|b| b.is_ascii_digit() || b == b'.') && cue.parse::<f64>().is_ok();
        if !(1..=9999).contains(&s.sequence) || !number {
            return Err(format!("{}: a sequence and a cue are numbers", s.name.trim()));
        }
        scenes.push(Scene { name: name(&s.name)?, cue, ..s });
    }
    Ok(Lights { kind: l.kind, address: address(&l.address)?, port: l.port, scenes })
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
            screen: one(on.screen, &["on"]),
        },
        off: Moment {
            lights: scene(off.lights, "off"),
            cameras: one(off.cameras, &["standby", "home"]),
            mixer: line(&off.mixer, 300),
            mics: one(off.mics, &["cut"]),
            recorders: one(off.recorders, &["copy", "stop"]),
            screen: one(off.screen, &["off"]),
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
        let s = |id: &str, sequence, cue: &str| Scene { id: id.into(), name: "Débat".into(), sequence, cue: cue.into() };
        let l = |scenes| Lights { kind: "ma3".into(), address: "10.0.0.7".into(), port: 0, scenes };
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
        let s = store(Store { dir: "/Montage/../Studio 1/".into(), records: vec!["cams".into(), "x".into(), "pgm".into()], ..Store::default() });
        assert_eq!((s.dir.as_str(), s.records), ("Montage/Studio 1", vec!["pgm".to_string(), "cams".into()]));
    }
}
