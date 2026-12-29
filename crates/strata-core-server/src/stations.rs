//! Les postes de travail (Réglages › Exploitation › Postes) : les ordinateurs d'où l'on travaille. Un
//! administrateur déclare un poste depuis ce poste : son navigateur reçoit un cookie secret, le Core
//! n'en garde que l'empreinte (`stations.json`). Un poste est dans une régie, qui sert seulement à le
//! situer.
//!
//! Le poste compte pour l'antenne, la personne pour le reste : partout, chacun ouvre et prépare ce que
//! ses droits permettent ; un plugin qui touche une antenne (`prep` de sa fiche) n'y passe que depuis un
//! poste déclaré, sur les canaux donnés à ce poste. Un administrateur y passe de partout. Le relais dit
//! ces canaux à chaque plugin (`x-strata-station-inputs`, `-outputs` : `*`, tous).
//!
//! Un ordinateur inconnu qui ouvre une page réservée aux postes (`[alone]` d'une fiche) reçoit un code ;
//! un administrateur l'ajoute avec ce code, depuis n'importe où ([`Stations::knock`]).
//!
//! Les régies d'avant (des postes dans plusieurs régies, les canaux de chacune réglés dans les plugins)
//! sont reprises au premier démarrage, dès que les plugins répondent ([`Stations::adopt`]).
use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use strata_core::manifest::AppManifest;

use crate::{
    api::{bad, require, ApiResult},
    auth::{self, CurrentUser},
    state::Shared,
};

/// Un ordinateur qui demande à être ajouté attend une heure au plus.
const WAITS: u64 = 3_600_000;
const KNOCKS: usize = 500;
/// Ni 0 ni O, ni 1 ni I ni L : un code se lit à voix haute.
const LETTERS: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

/// Un ordinateur qui attend d'être ajouté.
struct Knock {
    code: String,
    hash: String,
    ip: String,
    at: u64,
}

/// « 7f2k 9q » → « 7F2K9Q ».
fn plain_code(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

/// Le cookie qui porte le secret du poste.
pub const COOKIE: &str = "strata_station";
/// Tout : tous les plugins (la clé), tous les canaux d'un plugin (la valeur).
const ALL: &str = "*";

/// Les canaux où un poste passe à l'antenne, par plugin.
pub type Access = BTreeMap<String, Grant>;

/// Ce qu'un poste a dans un plugin.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Grant {
    /// D'avant : des flux (l'autre bout de chaque lien du Routage ; `*` : tous), et l'antenne là où ils
    /// passent, tant que ce plugin n'est pas réglé canal par canal.
    Flows(Vec<String>),
    /// Ses canaux (`i:<entrée>`, `o:<canal>` ; `*` : tous, les prochains aussi).
    Channels { air: Vec<String> },
}

impl Serialize for Grant {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Grant::Flows(l) => l.serialize(s),
            Grant::Channels { air } => json!({"air": air}).serialize(s),
        }
    }
}

impl From<Vec<String>> for Grant {
    fn from(flows: Vec<String>) -> Self {
        Grant::Flows(flows)
    }
}

fn everything() -> Access {
    BTreeMap::from([(ALL.to_string(), every_app().into())])
}

/// Ce que le poste a dans un plugin ; `None` : rien.
fn grant<'a>(a: &'a Access, app: &str) -> Option<&'a Grant> {
    a.get(app).or_else(|| a.get(ALL))
}

fn whole(flows: &[String]) -> bool {
    flows.iter().any(|f| f == ALL)
}

/// Une régie d'un poste d'avant et les plugins qu'il y avait (`*` : tous ; le seul nom : tous).
#[derive(Serialize, Clone, Debug, PartialEq)]
struct RoomAccess {
    name: String,
    apps: Vec<String>,
}

impl<'de> Deserialize<'de> for RoomAccess {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Name(String),
            Full {
                name: String,
                #[serde(default = "every_app")]
                apps: Vec<String>,
            },
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Name(name) => RoomAccess { name, apps: every_app() },
            Raw::Full { name, apps } => RoomAccess { name, apps },
        })
    }
}

fn every_app() -> Vec<String> {
    vec![ALL.into()]
}

impl RoomAccess {
    fn allows(&self, app: &str) -> bool {
        self.apps.iter().any(|a| a == ALL || a == app)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    pub id: String,
    pub name: String,
    /// SHA-256 de son secret (hex).
    hash: String,
    /// Sa régie (vide : aucune) : où il se trouve, sans droit.
    #[serde(default)]
    pub room: String,
    #[serde(default)]
    pub access: Access,
    /// Ses régies d'avant, pas encore reprises.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rooms: Vec<RoomAccess>,
    pub created_at: u64,
}

/// `stations.json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
struct Doc {
    /// Les régies, dans l'ordre de la page.
    rooms: Vec<String>,
    stations: Vec<Station>,
    /// Les régies d'avant attendent encore d'être reprises.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    before: bool,
}

/// Les ports d'un plugin et l'autre bout de leurs liens : (`i:<entrée>` | `o:<canal>`, autre bout ;
/// vide : rien de relié).
pub type Ports = Vec<(String, String)>;
pub type Links = HashMap<String, Ports>;

/// Les régies d'un plugin d'avant : leur nom et leurs canaux.
type Rooms = Vec<(String, Vec<String>)>;

/// Ce que le relais dit d'un poste à un plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub id: String,
    pub name: String,
    pub room: String,
    /// Pour les plugins d'avant les accès par flux : les régies où il passe à l'antenne.
    pub rooms: Vec<String>,
    /// Les entrées et les canaux où il passe à l'antenne ; `None` : tous.
    pub inputs: Option<Vec<String>>,
    pub outputs: Option<Vec<String>>,
}

pub struct Stations {
    path: PathBuf,
    doc: Mutex<Doc>,
    /// Les régies de chaque plugin (`rooms.json`).
    rooms: Mutex<BTreeMap<String, Vec<String>>>,
    rooms_path: PathBuf,
    seen: Mutex<HashMap<String, u64>>,
    /// Les plugins dont les régies ont été lues depuis le démarrage.
    asked: Mutex<BTreeSet<String>>,
    links: Mutex<Arc<Links>>,
    /// Les régies qui sont des studios : leur nom se règle dans le plugin Studio.
    studios: Mutex<Vec<String>>,
    knocks: Mutex<Vec<Knock>>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn digest(secret: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, secret.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn short(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

fn clean_access(a: Access) -> Access {
    let tidy = |l: Vec<String>| -> Vec<String> {
        let l: BTreeSet<String> = l.iter().map(|f| short(f, 300)).filter(|f| !f.is_empty()).collect();
        if l.contains(ALL) {
            every_app()
        } else {
            l.into_iter().collect()
        }
    };
    a.into_iter()
        .map(|(app, g)| {
            let g = match g {
                Grant::Flows(l) => Grant::Flows(tidy(l)),
                Grant::Channels { air } => Grant::Channels { air: tidy(air) },
            };
            (short(&app, 60), g)
        })
        .filter(|x| !x.0.is_empty())
        .collect()
}

/// Les canaux d'un côté (`i:`, `o:`) dans une liste ; `None` : tous.
fn channels(l: &[String], prefix: &str) -> Option<Vec<String>> {
    (!whole(l)).then(|| l.iter().filter_map(|p| p.strip_prefix(prefix)).map(str::to_string).collect())
}

fn clean_names(l: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in l {
        let n = short(&n, 60);
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Les régies d'un document de réglages et leurs canaux (`None` : il n'en règle pas).
fn rooms_in(doc: &Value) -> Option<Rooms> {
    fn walk(v: &Value, out: &mut Option<Rooms>) {
        match v {
            Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("sets") => {
                let rooms = out.get_or_insert_with(Vec::new);
                for r in o.get("value").and_then(Value::as_array).into_iter().flatten() {
                    let Some(n) = r["name"].as_str().filter(|n| !n.trim().is_empty()) else { continue };
                    let items = r["items"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string));
                    match rooms.iter_mut().find(|x| x.0 == n) {
                        Some(x) => x.1.extend(items),
                        None => rooms.push((n.to_string(), items.collect())),
                    }
                }
            }
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            Value::Array(l) => l.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = None;
    for x in doc["sections"].as_array()?.iter().filter(|x| x["place"] == "newsroom/rooms") {
        walk(x, &mut out);
    }
    out
}

/// Les ports qu'un poste commande : ceux que rien ne relie, et ceux dont un flux est permis.
fn granted(ports: &Ports, prefix: &str, flows: &[String]) -> Vec<String> {
    let mut out: Vec<(&str, bool)> = Vec::new();
    for (port, other) in ports {
        let Some(id) = port.strip_prefix(prefix) else { continue };
        let ok = other.is_empty() || flows.contains(other);
        match out.iter_mut().find(|x| x.0 == id) {
            Some(x) => x.1 |= ok,
            None => out.push((id, ok)),
        }
    }
    out.into_iter().filter(|x| x.1).map(|x| x.0.to_string()).collect()
}

/// Les flux d'un plugin que donnaient ces canaux (`*` : tous ceux du plugin).
fn flows_of(ports: &Ports, channels: &[String]) -> Vec<String> {
    let linked: Vec<&(String, String)> = ports.iter().filter(|p| !p.1.is_empty()).collect();
    let ok = |p: &(String, String)| {
        let id = p.0.split_once(':').map_or("", |x| x.1);
        channels.iter().any(|c| c == id || p.1.strip_prefix("d:") == Some(c))
    };
    if linked.iter().all(|p| ok(p)) {
        return every_app();
    }
    linked.into_iter().filter(|p| ok(p)).map(|p| p.1.clone()).collect::<BTreeSet<_>>().into_iter().collect()
}

impl Stations {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("stations.json");
        let rooms_path = data_dir.join("rooms.json");
        let rooms: BTreeMap<String, Vec<String>> = strata_core::files::read_json(&rooms_path).unwrap_or_default();
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Before(Vec<Station>),
            Doc(Doc),
        }
        let doc = match strata_core::files::read_json::<Raw>(&path) {
            Some(Raw::Doc(d)) => d,
            before => {
                // La liste d'avant, ou aucun poste encore : les régies des plugins valent aussi.
                let stations = if let Some(Raw::Before(l)) = before { l } else { Vec::new() };
                let named = stations.iter().flat_map(|s| s.rooms.iter().map(|r| r.name.clone()));
                let names = clean_names(rooms.values().flatten().cloned().chain(named).collect());
                Doc { before: !stations.is_empty(), rooms: names, stations }
            }
        };
        Stations {
            path,
            doc: Mutex::new(doc),
            rooms: Mutex::new(rooms),
            rooms_path,
            seen: Mutex::default(),
            asked: Mutex::default(),
            links: Mutex::default(),
            studios: Mutex::default(),
            knocks: Mutex::default(),
        }
    }

    fn doc(&self) -> std::sync::MutexGuard<'_, Doc> {
        self.doc.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Change le document et l'enregistre (gardé tel quel si l'écriture échoue).
    fn update<T>(&self, f: impl FnOnce(&mut Doc) -> Result<T, String>) -> Result<T, String> {
        let mut doc = self.doc();
        let mut next = doc.clone();
        let out = f(&mut next)?;
        strata_core::files::write_json(&self.path, &next, false).map_err(|e| format!("cannot save the stations: {e}"))?;
        *doc = next;
        Ok(out)
    }

    /// Les régies d'un plugin, d'après ses réglages (`doc`) : ses champs `sets`.
    pub fn learn(&self, app: &str, doc: &Value) {
        let Some(l) = rooms_in(doc) else { return };
        let names: Vec<String> = l.into_iter().map(|r| r.0).collect();
        let mut rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        if rooms.get(app) == Some(&names) {
            return;
        }
        rooms.insert(app.to_string(), names);
        if let Err(e) = strata_core::files::write_json(&self.rooms_path, &*rooms, false) {
            tracing::warn!("rooms.json: {e}");
        }
    }

    fn rooms_of(&self, app: &str) -> Vec<String> {
        self.rooms.lock().unwrap_or_else(|e| e.into_inner()).get(app).cloned().unwrap_or_default()
    }

    /// Les liens du Routage, relus : rend les plugins dont ils ont changé.
    pub fn set_links(&self, next: Links) -> Vec<String> {
        let mut l = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let ids: BTreeSet<&String> = l.keys().chain(next.keys()).collect();
        let out = ids.into_iter().filter(|k| l.get(*k) != next.get(*k)).cloned().collect();
        *l = Arc::new(next);
        out
    }

    fn links(&self) -> Arc<Links> {
        self.links.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Des postes passent-ils à l'antenne dans ce plugin d'après une partie de ses flux (ses liens les
    /// concernent) ?
    pub fn partial(&self, app: &str) -> bool {
        self.doc().stations.iter().any(|s| matches!(grant(&s.access, app), Some(Grant::Flows(l)) if !whole(l)))
    }

    /// Le poste dit à un plugin ; un ordinateur non déclaré est dit `open`, sans nom.
    pub fn told(&self, st: Option<&Station>, admin: bool, m: &AppManifest) -> Told {
        let app = m.id.as_str();
        let (before, held) = {
            let doc = self.doc();
            (doc.before, doc.stations.iter().map(|s| s.room.clone()).collect::<BTreeSet<String>>())
        };
        let (id, name, room) = st.map_or(("open".into(), String::new(), String::new()), |s| (s.id.clone(), s.name.clone(), s.room.clone()));
        let every = Grant::from(every_app());
        let g = if admin || before { Some(&every) } else { st.and_then(|s| grant(&s.access, app)) };
        let links = self.links();
        let air = |side: &str, p: &str| {
            if !m.prep.iter().any(|x| x == side) {
                return None;
            }
            match g {
                None => Some(Vec::new()),
                Some(Grant::Channels { air }) => channels(air, p),
                Some(Grant::Flows(l)) if whole(l) => None,
                Some(Grant::Flows(l)) => Some(links.get(app).map_or(Vec::new(), |x| granted(x, p, l))),
            }
        };
        // Un plugin d'avant : la régie du poste et celles qui n'en ont aucun, comme avant.
        let all = matches!(g, Some(Grant::Flows(l)) if whole(l));
        let rooms = self.rooms_of(app).into_iter().filter(|r| all || *r == room || !held.contains(r)).collect();
        Told { id, name, room, rooms, inputs: air("inputs", "i:"), outputs: air("outputs", "o:") }
    }

    /// Des régies d'avant attendent-elles d'être reprises ?
    pub fn waiting(&self) -> bool {
        self.doc().before
    }

    /// Reprend les régies d'avant : chaque poste va dans sa première régie, avec les plugins qu'il y
    /// avait et les flux des canaux de ses régies. `apps` : les plugins installés ; `docs` : les régies de chacun et leurs canaux.
    fn adopt(&self, apps: &[String], docs: &HashMap<String, Rooms>) -> Result<(), String> {
        let links = self.links();
        let none = Vec::new();
        self.update(|doc| {
            let held: BTreeSet<String> = doc.stations.iter().flat_map(|s| s.rooms.iter().map(|r| r.name.clone())).collect();
            let of = |app: &str, mine: &dyn Fn(&str) -> bool| match docs.get(app).filter(|r| !r.is_empty()) {
                Some(rooms) => {
                    // Sound a un canal par régie, à son nom.
                    let ch: Vec<String> =
                        rooms.iter().filter(|r| !held.contains(&r.0) || mine(&r.0)).flat_map(|r| r.1.iter().cloned().chain([r.0.clone()])).collect();
                    flows_of(links.get(app).unwrap_or(&none), &ch).into()
                }
                None => Grant::from(every_app()),
            };
            let tidy = |a: Access| if apps.iter().all(|x| matches!(a.get(x), Some(Grant::Flows(l)) if whole(l))) { everything() } else { a };
            for s in &mut doc.stations {
                let rooms = std::mem::take(&mut s.rooms);
                s.room = rooms.first().map(|r| r.name.clone()).unwrap_or_default();
                s.access = tidy(
                    apps.iter()
                        .filter(|a| rooms.iter().any(|r| r.allows(a)))
                        .map(|a| (a.clone(), of(a, &|n| rooms.iter().any(|r| r.name == n && r.allows(a)))))
                        .collect(),
                );
            }
            doc.before = false;
            Ok(())
        })
    }

    /// Le poste de ce navigateur (son cookie), vu à l'instant.
    pub fn of(&self, headers: &HeaderMap) -> Option<Station> {
        let secret = auth::cookie(headers, COOKIE)?;
        let h = digest(&secret);
        let st = self.doc().stations.iter().find(|s| s.hash == h).cloned()?;
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(st.id.clone(), now_ms());
        Some(st)
    }

    /// Le code de cet ordinateur, le même tant qu'il attend ; et le secret à lui donner s'il est nouveau.
    pub fn knock(&self, headers: &HeaderMap, ip: &str) -> (String, Option<String>) {
        let mut l = self.knocks.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        l.retain(|k| now.saturating_sub(k.at) < WAITS);
        let mine = auth::cookie(headers, COOKIE).map(|c| digest(&c));
        if let Some(k) = l.iter_mut().find(|k| Some(&k.hash) == mine.as_ref()) {
            k.at = now;
            return (shown(&k.code), None);
        }
        // Trop d'attentes, dont peut-être beaucoup du même : les plus vieilles s'en vont.
        while l.iter().filter(|k| k.ip == ip).count() >= 20 {
            let i = l.iter().position(|k| k.ip == ip).unwrap_or(0);
            l.remove(i);
        }
        if l.len() >= KNOCKS {
            l.remove(0);
        }
        let code = loop {
            let r = digest(&auth::new_token());
            let c: String = (0..6).map(|i| LETTERS[usize::from_str_radix(&r[i * 4..i * 4 + 4], 16).unwrap_or(0) % LETTERS.len()] as char).collect();
            if !l.iter().any(|k| k.code == c) {
                break c;
            }
        };
        let secret = auth::new_token();
        l.push(Knock { code: code.clone(), hash: digest(&secret), ip: ip.into(), at: now });
        (shown(&code), Some(secret))
    }

    /// L'ordinateur qui attend avec ce code.
    fn answer(&self, code: &str) -> Option<String> {
        let (code, now) = (plain_code(code), now_ms());
        self.knocks.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|k| k.code == code && now.saturating_sub(k.at) < WAITS).map(|k| k.hash.clone())
    }

    /// Un poste, par son id.
    pub fn get(&self, id: &str) -> Option<Station> {
        self.doc().stations.iter().find(|s| s.id == id).cloned()
    }

    fn view(&self, s: &Station) -> Value {
        json!({"id": s.id, "name": s.name, "room": s.room, "access": s.access, "createdAt": s.created_at, "lastSeen": self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(&s.id)})
    }

    /// Les studios, qui sont aussi des régies.
    pub fn set_studios(&self, names: Vec<String>) {
        *self.studios.lock().unwrap_or_else(|e| e.into_inner()) = names;
    }

    fn studio_names(&self) -> Vec<String> {
        self.studios.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Un studio renommé (`to` vide : supprimé) : ses postes le suivent.
    pub fn rename_room(&self, from: &str, to: &str) -> Result<(), String> {
        if !self.doc().stations.iter().any(|s| s.room == from) {
            return Ok(());
        }
        self.update(|doc| {
            doc.stations.iter_mut().filter(|s| s.room == from).for_each(|s| s.room = to.to_string());
            Ok(())
        })
    }

    /// Range un poste dans une régie (`None` : où il est), lui donne et lui retire l'antenne de ces
    /// canaux d'un plugin. Un poste qui a déjà tout le garde.
    pub fn give(&self, id: &str, room: Option<&str>, app: &str, on: &[String], off: &[String]) -> Result<(), String> {
        let links = self.links();
        self.update(|doc| {
            let Some(s) = doc.stations.iter_mut().find(|s| s.id == id) else { return Ok(()) };
            if let Some(r) = room {
                s.room = r.to_string();
            }
            let mut air = match grant(&s.access, app) {
                Some(Grant::Flows(l)) if whole(l) => return Ok(()),
                Some(Grant::Channels { air }) if whole(air) => return Ok(()),
                Some(Grant::Channels { air }) => air.clone(),
                Some(Grant::Flows(l)) => links.get(app).map_or(Vec::new(), |p| granted(p, "o:", l).iter().map(|c| format!("o:{c}")).collect()),
                None => Vec::new(),
            };
            air.retain(|c| !off.contains(c));
            air.extend(on.iter().cloned());
            s.access.insert(app.to_string(), Grant::Channels { air });
            s.access = clean_access(std::mem::take(&mut s.access));
            Ok(())
        })
    }

    /// Les régies : les studios, celles de la page, puis celles que seuls des plugins connaissent.
    fn room_names(&self) -> Vec<String> {
        let mine = self.studio_names().into_iter().chain(self.doc().rooms.clone());
        let theirs = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        clean_names(mine.chain(theirs.values().flatten().cloned()).collect())
    }

    /// Déclare un poste (à la place de `old`, celui qu'était cet ordinateur).
    fn declare(&self, b: Declare, old: Option<&str>) -> Result<(Station, Option<String>), String> {
        let name = short(&b.name, 60);
        if name.is_empty() {
            return Err("the station needs a name".into());
        }
        // Ajouté par son code : il a déjà son secret.
        let (hash, secret) = if b.code.trim().is_empty() {
            let secret = auth::new_token();
            (digest(&secret), Some(secret))
        } else {
            (self.answer(&b.code).ok_or("no computer waits with this code")?, None)
        };
        let st = Station {
            id: strata_core::new_id(),
            name,
            hash,
            room: short(&b.room, 60),
            access: clean_access(b.access),
            rooms: Vec::new(),
            created_at: now_ms(),
        };
        self.update(|doc| {
            doc.stations.retain(|s| Some(s.id.as_str()) != old);
            doc.stations.push(st.clone());
            Ok(())
        })?;
        self.knocks.lock().unwrap_or_else(|e| e.into_inner()).retain(|k| k.hash != st.hash);
        Ok((st, secret))
    }

    /// Enregistre la page : les régies, les postes changés, les postes supprimés. Un poste supprimé
    /// entre-temps est laissé de côté.
    fn save(&self, b: Save) -> Result<(), String> {
        let studios = self.studio_names();
        self.update(|doc| {
            doc.rooms = clean_names(b.rooms).into_iter().filter(|r| !studios.contains(r)).collect();
            doc.stations.retain(|s| !b.remove.contains(&s.id));
            for x in b.stations {
                let Some(s) = doc.stations.iter_mut().find(|s| s.id == x.id) else { continue };
                s.name = short(&x.name, 60);
                if s.name.is_empty() {
                    return Err("the station needs a name".into());
                }
                s.room = short(&x.room, 60);
                s.access = clean_access(x.access);
                s.rooms.clear();
            }
            doc.before = false;
            Ok(())
        })
    }
}

fn shown(code: &str) -> String {
    format!("{}-{}", &code[..4], &code[4..])
}

/// Toutes les 5 s (la boucle des sources) : les liens du Routage relus, les plugins dont des postes
/// n'ont qu'une partie prévenus s'ils ont changé ; les régies d'avant reprises dès que les plugins qui
/// en règlent ont répondu (au plus tard deux minutes après le démarrage).
pub fn refresh(s: &Shared) {
    s.stations.set_studios(crate::studios::rooms(s));
    for app in s.stations.set_links(crate::flows::graph::ports(s)) {
        if s.stations.partial(&app) {
            crate::appconf::notify(s, &app);
        }
    }
    let apps = s.apps.all();
    let who = crate::access::Who::core();
    // Les régies de chaque plugin, lues une fois : la page les montre même s'il est seul à les avoir.
    for a in apps.iter().filter(|a| a.active && a.manifest.settings.is_some()) {
        let id = &a.manifest.id;
        if s.stations.asked.lock().unwrap_or_else(|e| e.into_inner()).contains(id) {
            continue;
        }
        let Ok((200, v)) = crate::appconf::ask_settings(a, &who) else { continue };
        let before = s.stations.room_names();
        s.stations.learn(id, &v);
        s.stations.asked.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone());
        if s.stations.room_names() != before {
            s.revs.bump("rooms");
        }
    }
    if !s.stations.waiting() {
        return;
    }
    let mut docs: HashMap<String, Rooms> = HashMap::new();
    let mut silent = false;
    for a in apps.iter().filter(|a| a.manifest.settings.is_some() && !s.stations.rooms_of(&a.manifest.id).is_empty()) {
        match crate::appconf::ask_settings(a, &who) {
            Ok((200, v)) => {
                docs.insert(a.manifest.id.clone(), rooms_in(&v).unwrap_or_default());
            }
            _ => silent |= a.active,
        }
    }
    if silent && s.started_at.elapsed() < std::time::Duration::from_secs(120) {
        return;
    }
    let ids: Vec<String> = apps.iter().map(|a| a.manifest.id.clone()).collect();
    match s.stations.adopt(&ids, &docs) {
        Ok(()) => {
            tracing::info!("postes : les régies d'avant sont reprises");
            s.revs.bump("rooms");
            crate::access::changed(s);
        }
        Err(e) => tracing::warn!("postes : {e}"),
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/station", get(this_station)).route("/api/stations", get(list).post(declare).put(save))
}

pub fn station_cookie(s: &Shared, headers: &HeaderMap, secret: &str) -> HeaderValue {
    let max_age = if secret.is_empty() { 0 } else { 10 * 365 * 24 * 3600 };
    let secure = if auth::is_https(headers) { "; Secure" } else { "" };
    let domain = s.config.load().cookie_domain(auth::host(headers)).map(|d| format!("; Domain={d}")).unwrap_or_default();
    HeaderValue::from_str(&format!("{COOKIE}={secret}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{domain}{secure}")).expect("cookie")
}

/// Le poste de cet ordinateur, s'il en est un.
async fn this_station(State(s): State<Shared>, CurrentUser(_me): CurrentUser, headers: HeaderMap) -> Json<Value> {
    Json(json!({"station": s.stations.of(&headers).map(|st| s.stations.view(&st))}))
}

async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let here = s.stations.of(&headers).map(|st| st.id);
    let mut l = s.stations.doc().stations.clone();
    l.sort_by_key(|st| st.name.to_lowercase());
    let stations: Vec<Value> = l.iter().map(|st| s.stations.view(st)).collect();
    Ok(Json(json!({"rooms": s.stations.room_names(), "studios": s.stations.studio_names(), "stations": stations, "here": here})))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Declare {
    /// Le code affiché par l'ordinateur à ajouter ; vide : celui d'où l'on fait la demande.
    code: String,
    name: String,
    room: String,
    access: Access,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Save {
    rooms: Vec<String>,
    stations: Vec<Edit>,
    remove: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Edit {
    id: String,
    name: String,
    room: String,
    access: Access,
}

/// Déclare cet ordinateur comme poste (il remplace le poste qu'il était peut-être).
async fn declare(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap, Json(b): Json<Declare>) -> ApiResult<Response> {
    require(me.admin)?;
    let old = s.stations.of(&headers).map(|st| st.id).filter(|_| b.code.trim().is_empty());
    let (st, secret) = s.stations.declare(b, old.as_deref()).map_err(bad)?;
    tracing::info!("poste {} déclaré par {}", st.name, me.username);
    // Dans un studio : il y a l'antenne.
    let (s2, id, room) = (s.clone(), st.id.clone(), st.room.clone());
    crate::api::blocking(move || crate::studios::welcome(&s2, &id, &room)).await?;
    crate::access::changed(&s);
    let mut res = Json(s.stations.view(&s.stations.get(&st.id).unwrap_or(st))).into_response();
    if let Some(secret) = secret {
        res.headers_mut().insert(header::SET_COOKIE, station_cookie(&s, &headers, &secret));
    }
    Ok(res)
}

/// Enregistre la page Postes.
async fn save(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Save>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    s.stations.save(b).map_err(bad)?;
    tracing::info!("postes enregistrés par {}", me.username);
    crate::access::changed(&s);
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("strata-stations-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn acc(v: Value) -> Access {
        serde_json::from_value(v).unwrap()
    }
    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn app(id: &str, prep: &[&str]) -> AppManifest {
        let m = format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\nport = 8199\nprep = {prep:?}\n[requires]\ncore = \">=0.5, <1\"\n");
        AppManifest::parse(&m, "").unwrap()
    }
    fn links() -> Links {
        let p = |a: &str, b: &str| (a.to_string(), b.to_string());
        HashMap::from([
            ("air".into(), vec![p("o:A", "d:pgm"), p("o:B", "d:aux"), p("o:B", "i:probe/return"), p("o:C", ""), p("i:R", "s:2110in/cam")]),
            ("sound".into(), vec![p("o:Régie A", "d:son-a"), p("o:Régie B", "d:son-b")]),
        ])
    }

    #[test]
    fn a_station_is_found_by_its_cookie_only() {
        let d = dir();
        let s = Stations::load(&d);
        let b = |n: &str| Declare { code: String::new(), name: n.into(), room: "Régie A".into(), access: acc(json!({"air": [" d:pgm ", "d:pgm"], " ": []})) };
        assert!(s.declare(b(" "), None).is_err());
        let (st, secret) = s.declare(b(" Poste 1 "), None).unwrap();
        assert_eq!((st.name.as_str(), st.access.clone()), ("Poste 1", acc(json!({"air": ["d:pgm"]}))));
        let with = |v: &str| HeaderMap::from_iter([(header::COOKIE, v.parse().unwrap())]);
        let h = with(&format!("x=1; {COOKIE}={}", secret.unwrap()));
        assert_eq!(s.of(&h).map(|x| x.id), Some(st.id.clone()));
        assert!(s.of(&with(&format!("{COOKIE}=nope"))).is_none());
        // Relu, enregistré, déclaré à nouveau (l'ancien s'en va), supprimé.
        let edit = Edit { id: st.id.clone(), name: "Son".into(), room: String::new(), access: everything() };
        let gone = Edit { id: "x".into(), name: "y".into(), ..Edit::default() };
        Stations::load(&d).save(Save { rooms: l(&["B", " B", ""]), stations: vec![edit, gone], ..Save::default() }).unwrap();
        let s = Stations::load(&d);
        assert_eq!((s.of(&h).unwrap().name, s.room_names()), ("Son".into(), l(&["B"])));
        let (st, _) = s.declare(b("Poste 2"), Some(&st.id)).unwrap();
        assert!(s.of(&h).is_none() && s.doc().stations.len() == 1);
        s.save(Save { remove: vec![st.id], ..Save::default() }).unwrap();
        assert!(s.doc().stations.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_computer_is_added_by_its_code() {
        let d = dir();
        let s = Stations::load(&d);
        let with = |v: &str| HeaderMap::from_iter([(header::COOKIE, format!("{COOKIE}={v}").parse().unwrap())]);
        let (code, secret) = s.knock(&HeaderMap::new(), "10.0.0.8");
        let h = with(&secret.unwrap());
        // Le même code tant qu'il attend ; pas encore un poste.
        assert_eq!(s.knock(&h, "10.0.0.8"), (code.clone(), None));
        assert!(s.of(&h).is_none());
        let b = |code: &str| Declare { code: code.into(), name: "Tablette".into(), ..Declare::default() };
        assert!(s.declare(b("ZZZZ-ZZ"), None).is_err());
        let (st, none) = s.declare(b(&code.to_lowercase().replace('-', " ")), None).unwrap();
        assert!(none.is_none() && s.of(&h).unwrap().id == st.id);
        // Un code ne sert qu'une fois ; un ordinateur ne remplit pas la liste.
        assert!(s.declare(b(&code), None).is_err());
        (0..60).for_each(|_| drop(s.knock(&HeaderMap::new(), "10.0.0.9")));
        assert_eq!(s.knocks.lock().unwrap().len(), 20);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_station_commands_the_channels_of_its_flows() {
        let d = dir();
        let s = Stations::load(&d);
        s.set_links(links());
        let air = app("air", &["inputs", "outputs"]);
        let sound = app("sound", &["outputs"]);
        // Un ordinateur non déclaré : pas d'antenne, sauf pour un administrateur.
        let t = s.told(None, false, &air);
        assert_eq!((t.id.as_str(), t.inputs, t.outputs), ("open", Some(vec![]), Some(vec![])));
        let t = s.told(None, true, &air);
        assert_eq!((t.id.as_str(), t.inputs, t.outputs), ("open", None, None));
        let mk = |a: Value| s.declare(Declare { code: String::new(), name: "P".into(), room: "Régie A".into(), access: acc(a) }, None).unwrap().0;
        // D'avant : une destination sur deux, un canal que rien ne relie, pas la source du recorder.
        let st = mk(json!({"air": ["i:probe/return"], "sound": ["d:son-b"]}));
        let t = s.told(Some(&st), false, &air);
        assert_eq!((t.room.as_str(), t.outputs, t.inputs), ("Régie A", Some(l(&["B", "C"])), Some(vec![])));
        assert_eq!(s.told(Some(&st), false, &sound).outputs, Some(l(&["Régie B"])));
        assert!(s.partial("air") && !s.partial("call"));
        // Un plugin sans rien de réglé : pas d'antenne ; un plugin sans antenne : aucune limite.
        assert_eq!(s.told(Some(&st), false, &app("call", &["outputs"])).outputs, Some(vec![]));
        assert_eq!(s.told(Some(&st), false, &app("probe", &[])).outputs, None);
        // Un administrateur passe à l'antenne de partout, au nom de ce poste.
        let t = s.told(Some(&st), true, &air);
        assert_eq!((t.id, t.inputs, t.outputs), (st.id, None, None));
        // Tout, d'avant : les plugins et les canaux à venir aussi.
        assert!(s.told(Some(&mk(json!({"*": ["*"]}))), false, &app("new", &["outputs"])).outputs.is_none());
        // Seuls les plugins dont les liens changent sont rendus.
        let mut n = links();
        n.get_mut("sound").unwrap().pop();
        assert_eq!(s.set_links(n.clone()), l(&["sound"]));
        assert!(s.set_links(n).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_station_goes_on_air_channel_by_channel() {
        let d = dir();
        let s = Stations::load(&d);
        s.set_links(links());
        let mk = |a: Value| s.declare(Declare { name: "P".into(), access: acc(a), ..Declare::default() }, None).unwrap().0;
        let air = app("air", &["inputs", "outputs"]);
        // Relié (B) ou non (C) ; ce qui réglait la préparation (0.5.213) n'est plus lu.
        let st = mk(json!({"air": {"flows": ["*"], "prep": ["i:R"], "air": ["o:C", "o:B", "o:B"]}}));
        let t = s.told(Some(&st), false, &air);
        assert_eq!((t.inputs, t.outputs), (Some(vec![]), Some(l(&["B", "C"]))));
        assert_eq!(s.told(Some(&mk(json!({"air": {"air": ["*"]}}))), false, &air).outputs, None);
        assert!(!s.partial("air"));
        // Un seul côté à l'antenne : l'autre est à tous.
        let t = s.told(Some(&st), false, &app("air", &["outputs"]));
        assert_eq!((t.inputs, t.outputs), (None, Some(l(&["B", "C"]))));
        // Relu comme écrit.
        let doc = serde_json::to_value(&Stations::load(&d).doc().stations[0].access).unwrap();
        assert_eq!(doc, json!({"air": {"air": ["o:B", "o:C"]}}));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_station_follows_its_studio() {
        let d = dir();
        let s = Stations::load(&d);
        s.set_studios(l(&["Plateau"]));
        let st = s.declare(Declare { name: "Tablette".into(), ..Declare::default() }, None).unwrap().0;
        let out = |s: &Stations| s.told(s.get(&st.id).as_ref(), false, &app("studio", &["outputs"])).outputs;
        s.give(&st.id, Some("Plateau"), "studio", &l(&["o:pgm", "o:clean"]), &[]).unwrap();
        assert_eq!((s.get(&st.id).unwrap().room, out(&s)), ("Plateau".into(), Some(l(&["clean", "pgm"]))));
        // La page Postes ne garde pas le nom d'un studio : renommé, il n'en reste rien.
        s.save(Save { rooms: l(&["Plateau", "Régie A"]), ..Save::default() }).unwrap();
        s.set_studios(l(&["Grand plateau"]));
        s.rename_room("Plateau", "Grand plateau").unwrap();
        assert_eq!((s.get(&st.id).unwrap().room, s.room_names()), ("Grand plateau".into(), l(&["Grand plateau", "Régie A"])));
        s.give(&st.id, None, "studio", &[], &l(&["o:pgm", "o:clean"])).unwrap();
        assert_eq!(out(&s), Some(vec![]));
        // Un poste qui a tout le garde.
        let all = s.declare(Declare { name: "Tout".into(), access: everything(), ..Declare::default() }, None).unwrap().0;
        s.give(&all.id, None, "studio", &[], &l(&["o:pgm"])).unwrap();
        assert_eq!(s.get(&all.id).unwrap().access, everything());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn control_rooms_of_before_become_accesses() {
        let d = dir();
        let before = json!([
            {"id": "1", "name": "Un", "hash": "h1", "createdAt": 1, "rooms": ["Régie A"]},
            {"id": "2", "name": "Deux", "hash": "h2", "createdAt": 1, "rooms": [{"name": "Régie B", "apps": ["air", "call"]}]},
            {"id": "3", "name": "Trois", "hash": "h3", "createdAt": 1},
        ]);
        std::fs::write(d.join("stations.json"), before.to_string()).unwrap();
        std::fs::write(d.join("rooms.json"), json!({"air": ["Régie A", "Régie B", "Régie C"]}).to_string()).unwrap();
        let s = Stations::load(&d);
        s.set_links(links());
        // Pas encore reprises : rien n'est fermé.
        assert!(s.waiting() && s.told(None, false, &app("air", &["outputs"])).outputs.is_none());
        let docs = HashMap::from([
            ("air".to_string(), vec![("Régie A".to_string(), l(&["A", "R"])), ("Régie B".into(), l(&["aux"])), ("Régie C".into(), vec![])]),
            ("sound".into(), vec![("Régie A".into(), vec![]), ("Régie B".into(), vec![])]),
        ]);
        s.adopt(&l(&["air", "sound", "call"]), &docs).unwrap();
        let s = Stations::load(&d);
        assert!(!s.waiting());
        assert_eq!(s.room_names(), l(&["Régie A", "Régie B", "Régie C"]));
        let doc = s.doc().clone();
        let of = |i: usize| (doc.stations[i].room.as_str(), doc.stations[i].access.clone());
        assert_eq!(of(0), ("Régie A", acc(json!({"air": ["d:pgm", "s:2110in/cam"], "sound": ["d:son-a"], "call": ["*"]}))));
        assert_eq!(of(1), ("Régie B", acc(json!({"air": ["d:aux"], "call": ["*"]}))));
        assert_eq!(of(2), ("", Access::new()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_without_control_rooms_erase_nothing() {
        let d = dir();
        let s = Stations::load(&d);
        let v: Value = json!([{"name": "Régie A", "items": ["A"]}, {"name": " ", "items": []}]);
        s.learn("sound", &json!({"sections": [{"place": "newsroom/rooms", "cards": [{"fields": [{"key": "rooms", "type": "sets", "value": v}]}]}]}));
        s.learn("sound", &json!({"sections": [{"cards": []}]}));
        assert_eq!(Stations::load(&d).rooms_of("sound"), l(&["Régie A"]));
        assert_eq!(s.room_names(), l(&["Régie A"]));
        let _ = std::fs::remove_dir_all(&d);
    }
}
