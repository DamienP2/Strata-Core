//! La convention d'adressage multicast : le Core en tire les adresses de ses flux envoyés. Elle se
//! règle dans le plugin qui la tient (Network, `convention` dans sa fiche) : le Core la lit chez lui
//! (au lancement, toutes les 30 s, et aussitôt quand il le prévient :
//! `POST /api/hardware/convention/changed`). Sans ce plugin, le Core garde la dernière suivie (la
//! convention par défaut sur un serveur neuf). Les plugins la lisent (`GET /api/hardware/convention`,
//! docs/APPLIS.md).
//!
//! Une adresse : `{préfixe}.{E}{R}.{ID}.{F}`.
//! - E (dizaine du 2e octet) : l'essence (2 vidéo, 3 son, 4 données) ;
//! - R (unité du 2e octet) : le réseau (1 : A, rouge ; 2 : B, bleu, 2022-7) ;
//! - ID : l'équipement qui envoie (pour le Core, `core`), le même sur A et B ;
//! - F : le n° du flux. Un flux est une vidéo, deux sons et une ANC : vidéo et ANC `n`, son 1
//!   `2n − 1`, son 2 `2n`. Au-delà de 254, l'ID suivant (réservé au même équipement).
//!
//! Le port : un par norme (2110-20 → 20000…). Changer la convention réattribue les adresses des
//! flux envoyés ; une adresse saisie à la main (différente de ce que donne la convention) peut
//! être gardée.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::{Ipv4Addr, SocketAddrV4},
};

use super::{Direction, Essence, Flow, HardwareConfig};

/// Les normes qui ont un port, dans l'ordre de la page.
pub const PARTS: [u32; 7] = [20, 22, 30, 31, 40, 41, 43];

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Families {
    pub video: u32,
    pub audio: u32,
    pub data: u32,
}

impl Default for Families {
    fn default() -> Self {
        Self { video: 2, audio: 3, data: 4 }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Networks {
    pub a: u32,
    pub b: u32,
}

impl Default for Networks {
    fn default() -> Self {
        Self { a: 1, b: 2 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Convention {
    /// Le 1er octet (224 à 239).
    pub prefix: u32,
    /// E, par essence.
    pub e: Families,
    /// R, par réseau.
    pub r: Networks,
    /// Le port de chaque norme (20, 22, 30, 31, 40, 41, 43) ; absente : la norme × 1000.
    pub ports: BTreeMap<u32, u32>,
    /// La plage des ID des équipements (Network y range les autres équipements).
    pub ids: [u32; 2],
    /// L'ID du Core : celui de ses flux envoyés.
    pub core: u32,
}

impl Default for Convention {
    fn default() -> Self {
        Self { prefix: 239, e: Families::default(), r: Networks::default(), ports: PARTS.iter().map(|p| (*p, p * 1000)).collect(), ids: [1, 254], core: 1 }
    }
}

/// Une essence d'un flux envoyé, à sa place dans la convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Slot {
    Video,
    Audio1,
    Audio2,
    Anc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    A,
    B,
}

impl Slot {
    /// Son n° F dans le flux `n`.
    pub fn f(self, n: u32) -> u32 {
        match self {
            Slot::Audio1 => 2 * n - 1,
            Slot::Audio2 => 2 * n,
            Slot::Video | Slot::Anc => n,
        }
    }
}

impl Convention {
    /// Ce qui ne va pas (vide : rien). Le même contrôle que la page.
    pub fn issues(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(224..=239).contains(&self.prefix) {
            out.push("the prefix goes from 224 to 239".to_string());
        }
        let es = [self.e.video, self.e.audio, self.e.data];
        if es.iter().any(|e| !(1..=9).contains(e)) {
            out.push("E goes from 1 to 9".to_string());
        } else if es.iter().collect::<HashSet<_>>().len() < 3 {
            out.push("two essences have the same E".to_string());
        }
        let rs = [self.r.a, self.r.b];
        if rs.iter().any(|r| *r > 9) {
            out.push("R goes from 0 to 9".to_string());
        } else if self.r.a == self.r.b {
            out.push("A and B have the same R".to_string());
        }
        if es.iter().any(|e| rs.iter().any(|r| e * 10 + r > 255)) {
            out.push("the second byte goes past 255".to_string());
        }
        let ports: Vec<u32> = PARTS.iter().map(|p| self.port(*p)).collect();
        if ports.iter().any(|p| !(1024..=65535).contains(p)) {
            out.push("a port goes from 1024 to 65535".to_string());
        } else if ports.iter().any(|p| p % 2 == 1) {
            out.push("a port is odd (RTP: even)".to_string());
        } else if ports.iter().collect::<HashSet<_>>().len() < ports.len() {
            out.push("two standards have the same port".to_string());
        }
        if !(1 <= self.ids[0] && self.ids[0] <= self.ids[1] && self.ids[1] <= 254) {
            out.push("the device IDs go from 1 to 254".to_string());
        } else if !(self.ids[0]..=self.ids[1]).contains(&self.core) {
            out.push("the Core ID is out of the device IDs".to_string());
        }
        out
    }

    /// Le port d'une norme.
    pub fn port(&self, part: u32) -> u32 {
        self.ports.get(&part).copied().unwrap_or(part * 1000)
    }

    /// Les 2e octets permis (21, 22, 31, 32, 41, 42 par défaut).
    pub fn second_bytes(&self) -> Vec<u32> {
        [self.e.video, self.e.audio, self.e.data].iter().flat_map(|e| [e * 10 + self.r.a, e * 10 + self.r.b]).collect()
    }

    /// Le motif lisible : « 239.{E}{R}.{ID}.{F} ».
    pub fn pattern(&self) -> String {
        format!("{}.{{E}}{{R}}.{{ID}}.{{F}}", self.prefix)
    }

    /// L'adresse d'une essence (`part` : sa norme) du flux `n` de l'équipement `id`, sur un réseau ;
    /// None : hors de la convention (au-delà de l'ID 254, un octet au-delà de 255).
    pub fn address(&self, slot: Slot, part: u32, net: Net, id: u32, n: u32) -> Option<SocketAddrV4> {
        if n == 0 {
            return None;
        }
        let f = slot.f(n);
        let id = id + (f - 1) / 254;
        let family = match slot {
            Slot::Video => self.e.video,
            Slot::Audio1 | Slot::Audio2 => self.e.audio,
            Slot::Anc => self.e.data,
        };
        let second = family * 10 + if net == Net::A { self.r.a } else { self.r.b };
        let port = self.port(part);
        if self.prefix > 255 || second > 255 || !(1..=254).contains(&id) || port > 65535 {
            return None;
        }
        Some(SocketAddrV4::new(Ipv4Addr::new(self.prefix as u8, second as u8, id as u8, ((f - 1) % 254 + 1) as u8), port as u16))
    }
}

/// La norme d'une essence envoyée par le Core : 2110-20 ou -22 (JPEG XS), -30, -40.
pub fn part_of(f: &Flow) -> u32 {
    match f.essence {
        Essence::Video if f.codec == "jpegxs" => 22,
        Essence::Video => 20,
        Essence::Audio => 30,
        Essence::Data => 40,
    }
}

/// La place d'une essence dans son flux envoyé (la vidéo, les deux premiers sons, la 1re ANC).
pub fn slot_of(cfg: &HardwareConfig, f: &Flow) -> Option<Slot> {
    if f.direction != Direction::Output {
        return None;
    }
    let first = |e: Essence| {
        cfg.flows.iter().find(|o| o.direction == Direction::Output && o.group_key() == f.group_key() && o.essence == e).is_some_and(|o| o.id == f.id)
    };
    match f.essence {
        Essence::Video => first(Essence::Video).then_some(Slot::Video),
        Essence::Data => first(Essence::Data).then_some(Slot::Anc),
        Essence::Audio => match cfg.nth_audio(f) {
            1 => Some(Slot::Audio1),
            2 => Some(Slot::Audio2),
            _ => None,
        },
    }
}

/// Le n° de chaque flux envoyé (par groupe) : le sien s'il en a un (unique), sinon le premier libre.
pub fn numbers(cfg: &HardwareConfig) -> HashMap<String, u32> {
    let mut groups: Vec<(String, u32)> = Vec::new();
    for f in cfg.flows.iter().filter(|f| f.direction == Direction::Output) {
        if !groups.iter().any(|(g, _)| g == f.group_key()) {
            groups.push((f.group_key().to_string(), f.num));
        }
    }
    let mut taken = HashSet::new();
    let mut out = HashMap::new();
    for (g, n) in &groups {
        if *n > 0 && taken.insert(*n) {
            out.insert(g.clone(), *n);
        }
    }
    let mut next = 1;
    for (g, _) in &groups {
        if out.contains_key(g) {
            continue;
        }
        while taken.contains(&next) {
            next += 1;
        }
        taken.insert(next);
        out.insert(g.clone(), next);
    }
    out
}

/// Donne à chaque flux envoyé son n° (`num`, le même sur ses essences).
pub fn fill_numbers(cfg: &mut HardwareConfig) {
    let nums = numbers(cfg);
    for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Output) {
        f.num = nums.get(f.group_key()).copied().unwrap_or(0);
    }
}

/// Les adresses que la convention donne à une essence envoyée : `red`, puis `blue`, selon ses
/// réseaux (A + B ; A seul ; B seul, son adresse dans `red`). None : hors convention.
pub fn planned(c: &Convention, cfg: &HardwareConfig, f: &Flow, n: u32) -> Option<(Option<SocketAddrV4>, Option<SocketAddrV4>)> {
    let slot = slot_of(cfg, f)?;
    Some(on_nets(c, slot, part_of(f), f, n))
}

/// Les adresses d'une essence à la place `slot` du flux `n`, sur les réseaux de `like`.
fn on_nets(c: &Convention, slot: Slot, part: u32, like: &Flow, n: u32) -> (Option<SocketAddrV4>, Option<SocketAddrV4>) {
    let at = |net| c.address(slot, part, net, c.core, n);
    if like.blue.is_some() {
        (at(Net::A), at(Net::B))
    } else if like.port == 2 {
        (at(Net::B), None)
    } else {
        (at(Net::A), None)
    }
}

/// Une essence ajoutée à un flux envoyé (réseaux de `like`) : `red` et `blue` de la convention ;
/// None : hors de la convention.
pub fn legs(c: &Convention, slot: Slot, part: u32, like: &Flow, n: u32) -> Option<(SocketAddrV4, Option<SocketAddrV4>)> {
    let (red, blue) = on_nets(c, slot, part, like, n);
    let red = red?;
    if like.blue.is_some() && blue.is_none() {
        return None;
    }
    Some((red, blue))
}

/// Ce qu'une réattribution change pour un flux envoyé.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub group: String,
    pub name: String,
    /// Les adresses qui suivaient la convention et changent.
    pub moved: usize,
    /// Les adresses saisies à la main qui changeraient si elles ne sont pas gardées.
    pub manual: usize,
}

/// Applique la convention `new` aux flux envoyés (lus avec `cfg.convention`, l'ancienne) : chaque
/// adresse qui suivait l'ancienne prend celle de la nouvelle ; une adresse saisie à la main reste
/// si `keep_manual`. Rend les flux qui changent (ou changeraient, pour leurs adresses à la main).
pub fn reassign(cfg: &mut HardwareConfig, new: &Convention, keep_manual: bool) -> Vec<Moved> {
    fill_numbers(cfg);
    let old = cfg.convention.clone();
    let mut out: Vec<Moved> = Vec::new();
    let snapshot = cfg.clone();
    for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Output) {
        let (Some(was), Some(will)) = (planned(&old, &snapshot, f, f.num), planned(new, &snapshot, f, f.num)) else { continue };
        let (mut moved, mut manual) = (0, 0);
        let mut red = f.red;
        if let Some(to) = will.0 {
            if to != f.red {
                if was.0 == Some(f.red) {
                    moved += 1;
                    red = to;
                } else {
                    manual += 1;
                    if !keep_manual {
                        red = to;
                    }
                }
            }
        }
        let mut blue = f.blue;
        if let (Some(b), Some(to)) = (f.blue, will.1) {
            if to != b {
                if was.1 == Some(b) {
                    moved += 1;
                    blue = Some(to);
                } else {
                    manual += 1;
                    if !keep_manual {
                        blue = Some(to);
                    }
                }
            }
        }
        f.red = red;
        f.blue = blue;
        if moved + manual == 0 {
            continue;
        }
        match out.iter_mut().find(|m| m.group == f.group_key()) {
            Some(m) => {
                m.moved += moved;
                m.manual += manual;
            }
            None => out.push(Moved { group: f.group_key().to_string(), name: f.name.clone(), moved, manual }),
        }
    }
    cfg.convention = new.clone();
    out
}

/// Les flux envoyés du Core et leurs adresses (pour la route de lecture des plugins).
pub fn senders(cfg: &HardwareConfig) -> Vec<serde_json::Value> {
    let c = &cfg.convention;
    let nums = numbers(cfg);
    let mut groups: Vec<&str> = Vec::new();
    for f in cfg.flows.iter().filter(|f| f.direction == Direction::Output) {
        if !groups.contains(&f.group_key()) {
            groups.push(f.group_key());
        }
    }
    groups
        .into_iter()
        .map(|g| {
            let n = nums.get(g).copied().unwrap_or(0);
            let members: Vec<&Flow> = cfg.flows.iter().filter(|f| f.direction == Direction::Output && f.group_key() == g).collect();
            let essences: Vec<serde_json::Value> = members
                .iter()
                .filter_map(|f| {
                    let slot = slot_of(cfg, f)?;
                    let plan = planned(c, cfg, f, n).unwrap_or((None, None));
                    let (a, b) = if f.blue.is_some() || f.port != 2 { (Some(f.red), f.blue) } else { (None, Some(f.red)) };
                    let manual = Some(f.red) != plan.0 || f.blue != plan.1;
                    Some(serde_json::json!({
                        "id": f.id,
                        "slot": slot,
                        "part": part_of(f),
                        "a": a.map(|x| x.to_string()),
                        "b": b.map(|x| x.to_string()),
                        "used": !f.unused,
                        "manual": manual,
                    }))
                })
                .collect();
            serde_json::json!({
                "group": g,
                "name": members.first().map(|f| f.name.as_str()).unwrap_or(""),
                "n": n,
                "enabled": members.iter().any(|f| f.enabled),
                "essences": essences,
            })
        })
        .collect()
}

/// Le plugin qui tient la convention : actif, lancé, qui la déclare (`convention` dans sa fiche).
/// (id, nom, port, chemin) ; plusieurs : le premier par id.
pub fn provider(s: &crate::state::AppState) -> Option<(String, String, u16, String)> {
    let running = s.supervisor.running();
    let mut l: Vec<_> = s
        .apps
        .list()
        .into_iter()
        .filter(|a| a.active && a.compatible && (a.manifest.run.is_none() || running.contains(&a.manifest.id)))
        .filter_map(|a| {
            a.manifest.convention.clone().filter(|p| p.starts_with('/')).map(|p| (a.manifest.id.clone(), a.manifest.name.clone(), a.manifest.port, p))
        })
        .collect();
    l.sort();
    l.into_iter().next()
}

/// Lit la convention chez son plugin (3 s au plus).
pub fn fetch(port: u16, path: &str) -> Result<Convention, String> {
    #[derive(Deserialize)]
    struct Body {
        convention: Convention,
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(3))).http_status_as_error(false).build().into();
    let mut res = agent.get(&format!("http://127.0.0.1:{port}{path}")).call().map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status().as_u16()));
    }
    let body = res.body_mut().with_config().limit(256 * 1024).read_to_vec().map_err(|e| e.to_string())?;
    let c = serde_json::from_slice::<Body>(&body).map_err(|e| e.to_string())?.convention;
    let issues = c.issues();
    if !issues.is_empty() {
        return Err(issues.join(", "));
    }
    Ok(c)
}

/// Suit la convention du plugin qui la tient : changée, les adresses des flux envoyés qui la
/// suivaient prennent les nouvelles (celles saisies à la main restent). Vrai : quelque chose a changé.
pub fn follow(s: &crate::state::AppState) -> Result<bool, String> {
    let Some((_, _, port, path)) = provider(s) else { return Ok(false) };
    let c = fetch(port, &path)?;
    if super::HardwareConfig::load(&s.data_dir).convention == c {
        return Ok(false);
    }
    let _w = super::write_lock();
    let mut cfg = super::HardwareConfig::load(&s.data_dir);
    if cfg.convention == c {
        return Ok(false);
    }
    let moved = reassign(&mut cfg, &c, true);
    let (cards, _, _) = super::decklink::detect();
    cfg.check(&cards)?;
    strata_core::files::write_json(&super::HardwareConfig::path(&s.data_dir), &cfg, false).map_err(|e| format!("cannot save the hardware settings: {e}"))?;
    tracing::info!("convention multicast reprise de son plugin ({} adresses déplacées)", moved.iter().map(|m| m.moved).sum::<usize>());
    s.revs.bump("hardware");
    Ok(true)
}

/// `follow`, puis les flux et NMOS remis à jour s'il a changé quelque chose.
pub async fn sync(s: &crate::state::Shared) {
    let s2 = s.clone();
    let changed = tokio::task::spawn_blocking(move || {
        let r = follow(&s2);
        if let Err(e) = &r {
            tracing::warn!("impossible de lire la convention multicast de son plugin : {e}");
        }
        if r == Ok(true) {
            super::reconcile_inputs(&s2);
        }
        r == Ok(true)
    })
    .await
    .unwrap_or(false);
    if changed {
        crate::nmos::apply(s).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> SocketAddrV4 {
        s.parse().unwrap()
    }

    /// Un flux envoyé (vidéo, deux sons, ANC) sur A + B, aux adresses de `c` pour le n° `n`.
    fn sender(c: &Convention, group: &str, n: u32, jpegxs: bool) -> Vec<Flow> {
        let mk = |id: &str, essence: Essence, slot: Slot| {
            let part = match essence {
                Essence::Video if jpegxs => 22,
                Essence::Video => 20,
                Essence::Audio => 30,
                Essence::Data => 40,
            };
            Flow {
                id: id.into(),
                name: group.to_uppercase(),
                group: group.into(),
                direction: Direction::Output,
                essence,
                codec: if jpegxs && essence == Essence::Video { "jpegxs".into() } else { String::new() },
                red: c.address(slot, part, Net::A, c.core, n).unwrap(),
                blue: c.address(slot, part, Net::B, c.core, n),
                num: n,
                port: 1,
                ..Flow::default()
            }
        };
        vec![
            mk(group, Essence::Video, Slot::Video),
            mk(&format!("{group}-a1"), Essence::Audio, Slot::Audio1),
            mk(&format!("{group}-a2"), Essence::Audio, Slot::Audio2),
            mk(&format!("{group}-anc"), Essence::Data, Slot::Anc),
        ]
    }

    #[test]
    fn device_23() {
        let c = Convention::default();
        assert_eq!(c.address(Slot::Video, 20, Net::A, 23, 1), Some(addr("239.21.23.1:20000")));
        assert_eq!(c.address(Slot::Video, 20, Net::B, 23, 1), Some(addr("239.22.23.1:20000")));
        assert_eq!(c.address(Slot::Audio1, 30, Net::A, 23, 1), Some(addr("239.31.23.1:30000")));
        assert_eq!(c.address(Slot::Audio2, 30, Net::B, 23, 1), Some(addr("239.32.23.2:30000")));
        assert_eq!(c.address(Slot::Anc, 40, Net::A, 23, 1), Some(addr("239.41.23.1:40000")));
        assert_eq!(c.address(Slot::Video, 22, Net::A, 23, 2), Some(addr("239.21.23.2:22000")));
        assert_eq!(c.address(Slot::Audio1, 30, Net::A, 23, 2), Some(addr("239.31.23.3:30000")));
        assert_eq!(c.pattern(), "239.{E}{R}.{ID}.{F}");
        assert_eq!(c.second_bytes(), vec![21, 22, 31, 32, 41, 42]);
    }

    #[test]
    fn device_30_flow_300() {
        let c = Convention::default();
        // F 300 : au-delà de 254, l'ID suivant (31), F 46.
        assert_eq!(c.address(Slot::Video, 20, Net::A, 30, 300), Some(addr("239.21.31.46:20000")));
        assert_eq!(c.address(Slot::Anc, 40, Net::B, 30, 300), Some(addr("239.42.31.46:40000")));
        // Sons : F 599 et 600, deux ID plus loin (32), F 91 et 92.
        assert_eq!(c.address(Slot::Audio1, 30, Net::A, 30, 300), Some(addr("239.31.32.91:30000")));
        assert_eq!(c.address(Slot::Audio2, 30, Net::B, 30, 300), Some(addr("239.32.32.92:30000")));
        // Les bornes : F 254 reste sur l'ID, F 255 passe au suivant ; pas d'ID au-delà de 254.
        assert_eq!(c.address(Slot::Video, 20, Net::A, 30, 254), Some(addr("239.21.30.254:20000")));
        assert_eq!(c.address(Slot::Video, 20, Net::A, 30, 255), Some(addr("239.21.31.1:20000")));
        assert_eq!(c.address(Slot::Video, 20, Net::A, 254, 255), None);
    }

    #[test]
    fn validation() {
        assert!(Convention::default().issues().is_empty());
        let bad = |f: fn(&mut Convention)| {
            let mut c = Convention::default();
            f(&mut c);
            c.issues()
        };
        assert!(!bad(|c| c.prefix = 240).is_empty());
        assert!(!bad(|c| c.r.b = 1).is_empty());
        assert!(!bad(|c| c.e.audio = 2).is_empty());
        assert!(!bad(|c| c.e.data = 0).is_empty());
        assert!(!bad(|c| c.e.video = 26).is_empty());
        assert!(!bad(|c| {
            c.ports.insert(22, 20000);
        })
        .is_empty());
        assert!(!bad(|c| {
            c.ports.insert(40, 80);
        })
        .is_empty());
        assert!(!bad(|c| {
            c.ports.insert(30, 30001);
        })
        .is_empty());
        assert!(!bad(|c| c.ids = [10, 5]).is_empty());
        assert!(!bad(|c| c.core = 255).is_empty());
        assert!(!bad(|c| {
            c.ids = [20, 40];
            c.core = 1;
        })
        .is_empty());
        // Une autre convention valable : E 5 pour la vidéo, R 0 et 9.
        assert!(bad(|c| {
            c.e.video = 5;
            c.r = Networks { a: 0, b: 9 };
        })
        .is_empty());
        // Le JSON : les ports par norme, une norme absente vaut ×1000.
        let c: Convention = serde_json::from_str(r#"{"prefix":239,"ports":{"20":21000}}"#).unwrap();
        assert_eq!((c.port(20), c.port(43), c.core), (21000, 43000, 1));
    }

    #[test]
    fn reassignment() {
        let c = Convention::default();
        let mut cfg = HardwareConfig::default();
        cfg.flows.extend(sender(&c, "pgm", 1, false));
        cfg.flows.extend(sender(&c, "clean", 2, true));
        // Le son 1 de Clean, saisi à la main.
        cfg.flows[5].red = addr("239.31.1.50:30000");
        assert_eq!(cfg.flows[4].red, addr("239.21.1.2:22000"));
        let mut new = c.clone();
        new.core = 10;
        // Gardée : 7 adresses changent sur Clean, celle à la main reste.
        let mut kept = cfg.clone();
        let moved = reassign(&mut kept, &new, true);
        assert_eq!(
            moved,
            vec![
                Moved { group: "pgm".into(), name: "PGM".into(), moved: 8, manual: 0 },
                Moved { group: "clean".into(), name: "CLEAN".into(), moved: 7, manual: 1 }
            ]
        );
        assert_eq!(kept.flows[0].red, addr("239.21.10.1:20000"));
        assert_eq!(kept.flows[2].blue, Some(addr("239.32.10.2:30000")));
        assert_eq!(kept.flows[5].red, addr("239.31.1.50:30000"));
        assert_eq!(kept.flows[5].blue, Some(addr("239.32.10.3:30000")));
        assert_eq!(kept.convention, new);
        // Pas gardée : elle suit aussi.
        let mut all = cfg.clone();
        reassign(&mut all, &new, false);
        assert_eq!(all.flows[5].red, addr("239.31.10.3:30000"));
        // La même convention : rien ne bouge.
        let mut same = kept.clone();
        assert!(reassign(&mut same, &new, true).iter().all(|m| m.moved == 0));
        // Un flux sur B seul : son adresse B dans `red`.
        let mut b = HardwareConfig::default();
        b.flows.extend(sender(&c, "b", 1, false).into_iter().map(|f| Flow { red: f.blue.unwrap(), blue: None, port: 2, ..f }));
        let moved = reassign(&mut b, &new, true);
        assert_eq!(moved[0].moved, 4);
        assert_eq!(b.flows[0].red, addr("239.22.10.1:20000"));
    }

    #[test]
    fn numbers_are_kept_and_filled() {
        let c = Convention::default();
        let mut cfg = HardwareConfig::default();
        cfg.flows.extend(sender(&c, "a", 3, false));
        cfg.flows.extend(sender(&c, "b", 1, false).into_iter().map(|f| Flow { num: 0, ..f }));
        cfg.flows.extend(sender(&c, "c", 3, false));
        fill_numbers(&mut cfg);
        let n = |g: &str| cfg.flows.iter().find(|f| f.group == g).unwrap().num;
        assert_eq!((n("a"), n("b"), n("c")), (3, 1, 2));
    }

    #[test]
    fn first_time_follows_the_convention() {
        // Des réglages d'avant la convention : les flux envoyés la suivent dès la lecture.
        let mut cfg = HardwareConfig::default();
        cfg.flows.extend(sender(&Convention { core: 7, ..Convention::default() }, "pgm", 1, false));
        cfg.convention.prefix = 0;
        cfg.adopt_convention();
        assert_eq!(cfg.convention, Convention::default());
        assert_eq!(cfg.flows[0].red, addr("239.21.1.1:20000"));
        assert_eq!(cfg.flows[3].blue, Some(addr("239.42.1.1:40000")));
    }
}
