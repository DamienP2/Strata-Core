//! Les postes de travail (Réglages › Exploitation › Postes) : les ordinateurs d'où l'on travaille. Un
//! administrateur déclare un poste depuis ce poste : son navigateur reçoit un cookie secret, le Core
//! n'en garde que l'empreinte (`stations.json`). Un poste est dans une régie, qui sert seulement à le
//! situer. Il a accès à des plugins et, dans chacun, à des flux : les sources et les destinations
//! reliées à ce plugin dans le Routage. « Autres ordinateurs » dit ce que peut un ordinateur non déclaré.
//!
//! Le relais refuse un plugin où le poste n'a pas accès, et dit à chaque plugin les entrées et les
//! canaux que le poste peut commander (`x-strata-station-inputs`, `-outputs` : `*`, tous) : ceux dont
//! un flux au moins est autorisé, et ceux que rien ne relie. Un plugin qui touche une antenne (`prep`
//! de sa fiche) a deux droits par canal, relié ou non : le préparer (`-prep-inputs`, `-prep-outputs`)
//! et passer à l'antenne (`-inputs`, `-outputs`).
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

/// Le cookie qui porte le secret du poste.
pub const COOKIE: &str = "strata_station";
/// Tout : tous les plugins (la clé), tous les flux d'un plugin (la valeur).
const ALL: &str = "*";

/// Les plugins d'un poste et ce qu'il peut dans chacun.
pub type Access = BTreeMap<String, Grant>;

/// Ce qu'un poste peut dans un plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    /// Les flux : l'autre bout de chaque lien du Routage (`s:<source>`, `d:<destination>`, un port d'un
    /// autre plugin) ; `*` : tous, les prochains aussi.
    flows: Vec<String>,
    /// Les canaux d'un plugin à préparation et antenne ; `None` : pas encore réglés un par un (il
    /// prépare tout, et passe à l'antenne là où ses flux le permettent).
    levels: Option<Levels>,
}

/// Les canaux (`i:<entrée>`, `o:<canal>` ; `*` : tous, les prochains aussi) que le poste prépare et ceux
/// où il passe à l'antenne.
#[derive(Clone, Debug, Default, PartialEq)]
struct Levels {
    prep: Vec<String>,
    air: Vec<String>,
}

/// Écrit : la liste des flux, ou `{flows, prep, air}`.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum RawGrant {
    Flows(Vec<String>),
    Levels {
        #[serde(default)]
        flows: Vec<String>,
        #[serde(default)]
        prep: Vec<String>,
        #[serde(default)]
        air: Vec<String>,
    },
}

impl Serialize for Grant {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let flows = self.flows.clone();
        match self.levels.clone() {
            None => RawGrant::Flows(flows),
            Some(Levels { prep, air }) => RawGrant::Levels { flows, prep, air },
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Grant {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match RawGrant::deserialize(d)? {
            RawGrant::Flows(flows) => flows.into(),
            RawGrant::Levels { flows, prep, air } => Grant { flows, levels: Some(Levels { prep, air }) },
        })
    }
}

impl From<Vec<String>> for Grant {
    fn from(flows: Vec<String>) -> Self {
        Grant { flows, levels: None }
    }
}

fn everything() -> Access {
    BTreeMap::from([(ALL.to_string(), every_app().into())])
}

/// Ce qui est permis d'un plugin ; `None` : pas d'accès à ce plugin.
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
    /// Ce que peut un ordinateur non déclaré ; par défaut rien (un administrateur y a tout). Le champ
    /// `others` d'avant 0.5.212, où tout était permis par défaut, n'est plus lu.
    #[serde(rename = "undeclared")]
    others: Access,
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
    /// Les entrées et les canaux qu'il peut commander ; `None` : tous.
    pub inputs: Option<Vec<String>>,
    pub outputs: Option<Vec<String>>,
    /// Pour chaque côté où le plugin sépare la préparation de l'antenne : les canaux qu'il prépare
    /// (`None` : tous).
    pub prep: Vec<(&'static str, Option<Vec<String>>)>,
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
        .map(|(app, g)| (short(&app, 60), Grant { flows: tidy(g.flows), levels: g.levels.map(|l| Levels { prep: tidy(l.prep), air: tidy(l.air) }) }))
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
                Doc { before: !stations.is_empty(), rooms: names, stations, others: Access::new() }
            }
        };
        Stations { path, doc: Mutex::new(doc), rooms: Mutex::new(rooms), rooms_path, seen: Mutex::default(), asked: Mutex::default(), links: Mutex::default() }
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

    /// Des postes n'ont-ils qu'une partie des flux de ce plugin (ses liens les concernent) ?
    pub fn partial(&self, app: &str) -> bool {
        let doc = self.doc();
        let part = |a: &Access| grant(a, app).is_some_and(|g| !whole(&g.flows));
        doc.stations.iter().any(|s| part(&s.access)) || part(&doc.others)
    }

    /// Ce poste (aucun : un autre ordinateur, où un administrateur a tout) a-t-il accès à ce plugin ?
    pub fn allows(&self, st: Option<&Station>, admin: bool, app: &str) -> bool {
        let doc = self.doc();
        if doc.before {
            return true;
        }
        match st {
            Some(s) => grant(&s.access, app).is_some(),
            None => admin || grant(&doc.others, app).is_some(),
        }
    }

    /// Le poste dit à un plugin ; un ordinateur non déclaré est dit `open`, sans nom.
    pub fn told(&self, st: Option<&Station>, admin: bool, m: &AppManifest) -> Told {
        let app = m.id.as_str();
        let (access, before, held) = {
            let doc = self.doc();
            let held: BTreeSet<String> = doc.stations.iter().map(|s| s.room.clone()).collect();
            let access = match st {
                Some(s) => s.access.clone(),
                None if admin => everything(),
                None => doc.others.clone(),
            };
            (access, doc.before, held)
        };
        let (id, name, room) = st.map_or(("open".into(), String::new(), String::new()), |s| (s.id.clone(), s.name.clone(), s.room.clone()));
        let nothing = Grant::from(Vec::new());
        let g = grant(&access, app).unwrap_or(&nothing);
        let sides = [("inputs", "i:"), ("outputs", "o:")].into_iter().filter(|x| m.prep.iter().any(|p| p == x.0));
        let levels = g.levels.as_ref().filter(|_| !before);
        let prep = sides.map(|(side, p)| (side, levels.and_then(|l| channels(&l.prep, p)))).collect::<Vec<_>>();
        let l = &g.flows;
        if before || (whole(l) && levels.is_none()) {
            return Told { id, name, room, rooms: self.rooms_of(app), inputs: None, outputs: None, prep };
        }
        let links = self.links();
        let none = Vec::new();
        let ports = links.get(app).unwrap_or(&none);
        // Un plugin d'avant : la régie du poste et celles qui n'en ont aucun, comme avant.
        let rooms = self.rooms_of(app).into_iter().filter(|r| *r == room || !held.contains(r)).collect();
        // L'antenne : les canaux réglés un par un, sinon ceux des flux.
        let air = |side: &str, p: &str| match levels {
            Some(v) if m.prep.iter().any(|x| x == side) => channels(&v.air, p),
            _ if whole(l) => None,
            _ => Some(granted(ports, p, l)),
        };
        Told { id, name, room, rooms, inputs: air("inputs", "i:"), outputs: air("outputs", "o:"), prep }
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
            let tidy = |a: Access| if apps.iter().all(|x| a.get(x).is_some_and(|g| whole(&g.flows))) { everything() } else { a };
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

    fn view(&self, s: &Station) -> Value {
        json!({"id": s.id, "name": s.name, "room": s.room, "access": s.access, "createdAt": s.created_at, "lastSeen": self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(&s.id)})
    }

    /// Les régies : celles de la page, puis celles que seuls des plugins connaissent.
    fn room_names(&self) -> Vec<String> {
        let mine = self.doc().rooms.clone();
        let theirs = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        clean_names(mine.into_iter().chain(theirs.values().flatten().cloned()).collect())
    }

    /// Déclare un poste (à la place de `old`, celui qu'était cet ordinateur).
    fn declare(&self, b: Declare, old: Option<&str>) -> Result<(Station, String), String> {
        let name = short(&b.name, 60);
        if name.is_empty() {
            return Err("the station needs a name".into());
        }
        let secret = auth::new_token();
        let st = Station {
            id: strata_core::new_id(),
            name,
            hash: digest(&secret),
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
        Ok((st, secret))
    }

    /// Enregistre la page : les régies, les postes changés, les postes supprimés, les autres
    /// ordinateurs. Un poste supprimé entre-temps est laissé de côté.
    fn save(&self, b: Save) -> Result<(), String> {
        self.update(|doc| {
            doc.rooms = clean_names(b.rooms);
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
            if let Some(o) = b.others {
                doc.others = clean_access(o);
            }
            doc.before = false;
            Ok(())
        })
    }
}

/// Toutes les 5 s (la boucle des sources) : les liens du Routage relus, les plugins dont des postes
/// n'ont qu'une partie prévenus s'ils ont changé ; les régies d'avant reprises dès que les plugins qui
/// en règlent ont répondu (au plus tard deux minutes après le démarrage).
pub fn refresh(s: &Shared) {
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

fn station_cookie(s: &Shared, headers: &HeaderMap, secret: &str) -> HeaderValue {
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
    let (mut l, others) = {
        let doc = s.stations.doc();
        (doc.stations.clone(), doc.others.clone())
    };
    l.sort_by_key(|st| st.name.to_lowercase());
    let stations: Vec<Value> = l.iter().map(|st| s.stations.view(st)).collect();
    Ok(Json(json!({"rooms": s.stations.room_names(), "stations": stations, "others": others, "here": here})))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Declare {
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
    others: Option<Access>,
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
    let old = s.stations.of(&headers).map(|st| st.id);
    let (st, secret) = s.stations.declare(b, old.as_deref()).map_err(bad)?;
    tracing::info!("poste {} déclaré par {}", st.name, me.username);
    crate::access::changed(&s);
    let mut res = Json(s.stations.view(&st)).into_response();
    res.headers_mut().insert(header::SET_COOKIE, station_cookie(&s, &headers, &secret));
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
        let b = |n: &str| Declare { name: n.into(), room: "Régie A".into(), access: acc(json!({"air": [" d:pgm ", "d:pgm"], " ": []})) };
        assert!(s.declare(b(" "), None).is_err());
        let (st, secret) = s.declare(b(" Poste 1 "), None).unwrap();
        assert_eq!((st.name.as_str(), st.access.clone()), ("Poste 1", acc(json!({"air": ["d:pgm"]}))));
        let with = |v: &str| HeaderMap::from_iter([(header::COOKIE, v.parse().unwrap())]);
        let h = with(&format!("x=1; {COOKIE}={secret}"));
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
    fn a_station_commands_the_channels_of_its_flows() {
        let d = dir();
        let s = Stations::load(&d);
        s.set_links(links());
        // Rien de réglé : un ordinateur non déclaré n'ouvre rien, sauf pour un administrateur.
        assert!(!s.allows(None, false, "air"));
        let t = s.told(None, true, &app("air", &[]));
        assert_eq!((t.id.as_str(), t.inputs, t.outputs), ("open", None, None));
        assert!(s.allows(None, true, "air") && !s.partial("air"));
        let mk = |a: Value| s.declare(Declare { name: "P".into(), room: "Régie A".into(), access: acc(a) }, None).unwrap().0;
        // Une destination sur deux, un canal que rien ne relie, pas la source du recorder.
        let st = mk(json!({"air": ["i:probe/return"], "sound": ["d:son-b"]}));
        let t = s.told(Some(&st), false, &app("air", &[]));
        assert_eq!((t.room.as_str(), t.outputs, t.inputs), ("Régie A", Some(l(&["B", "C"])), Some(vec![])));
        assert_eq!(s.told(Some(&st), false, &app("sound", &[])).outputs, Some(l(&["Régie B"])));
        assert!(s.allows(Some(&st), false, "air") && !s.allows(Some(&st), false, "call") && s.partial("air") && !s.partial("call"));
        // Un administrateur y est limité comme les autres.
        assert!(!s.allows(Some(&st), true, "call") && s.told(Some(&st), true, &app("air", &[])).inputs == Some(vec![]));
        // Tout : les plugins et les flux à venir aussi.
        let st = mk(json!({"*": ["*"]}));
        assert!(s.allows(Some(&st), false, "new") && s.told(Some(&st), false, &app("new", &[])).outputs.is_none());
        // Les autres ordinateurs : réglés, puis tout ; relu.
        s.save(Save { others: Some(acc(json!({"probe": ["*"]}))), ..Save::default() }).unwrap();
        assert!(!s.allows(None, false, "air") && s.allows(None, false, "probe"));
        s.save(Save { others: Some(everything()), ..Save::default() }).unwrap();
        assert!(Stations::load(&d).allows(None, false, "air"));
        // Seuls les plugins dont les liens changent sont rendus.
        let mut n = links();
        n.get_mut("sound").unwrap().pop();
        assert_eq!(s.set_links(n.clone()), l(&["sound"]));
        assert!(s.set_links(n).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn preparing_and_going_on_air_are_two_rights() {
        let d = dir();
        let s = Stations::load(&d);
        s.set_links(links());
        let mk = |a: Value| s.declare(Declare { name: "P".into(), access: acc(a), ..Declare::default() }, None).unwrap().0;
        let air = app("air", &["inputs", "outputs"]);
        let told = |st: &Station| s.told(Some(st), true, &air);
        // Réglé canal par canal, relié (B) ou non (C) ; l'entrée R seulement à préparer.
        let st = mk(json!({"air": {"flows": ["*"], "prep": ["i:R", "o:C"], "air": ["o:B", "o:B"]}}));
        let t = told(&st);
        assert_eq!((t.inputs, t.outputs), (Some(vec![]), Some(l(&["B"]))));
        assert_eq!(t.prep, vec![("inputs", Some(l(&["R"]))), ("outputs", Some(l(&["C"])))]);
        // Tout préparer, les prochains canaux aussi ; rien à l'antenne.
        let t = told(&mk(json!({"air": {"flows": ["*"], "prep": ["*"], "air": []}})));
        assert_eq!((t.inputs, t.outputs, t.prep), (Some(vec![]), Some(vec![]), vec![("inputs", None), ("outputs", None)]));
        // Pas encore réglé : l'antenne suit les flux, comme avant, et tout se prépare.
        let t = told(&mk(json!({"air": ["d:pgm"]})));
        assert_eq!((t.outputs, t.prep[1].clone()), (Some(l(&["A", "C"])), ("outputs", None)));
        assert_eq!(told(&mk(json!({"*": ["*"]}))).outputs, None);
        // Un seul côté séparé : l'autre suit les flux.
        let call = AppManifest { prep: l(&["outputs"]), ..air.clone() };
        let t = s.told(Some(&mk(json!({"air": {"flows": ["s:2110in/cam"], "air": ["o:A"]}}))), false, &call);
        assert_eq!((t.inputs, t.outputs, t.prep), (Some(l(&["R"])), Some(l(&["A"])), vec![("outputs", Some(vec![]))]));
        // Relu comme écrit.
        let doc = serde_json::to_value(&Stations::load(&d).doc().stations[0].access).unwrap();
        assert_eq!(doc, json!({"air": {"flows": ["*"], "prep": ["i:R", "o:C"], "air": ["o:B"]}}));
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
        assert!(s.waiting() && s.allows(None, false, "air") && s.told(None, false, &app("air", &[])).outputs.is_none());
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
        assert!(doc.others.is_empty());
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
