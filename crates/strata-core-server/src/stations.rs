//! Les postes de travail des régies (Réglages › Production › Régies) : les ordinateurs d'où l'on
//! passe à l'antenne. Un administrateur déclare un poste depuis ce poste : son navigateur reçoit un
//! cookie secret, le Core n'en garde que l'empreinte (`stations.json`). Un poste est dans une ou
//! plusieurs régies, et y a accès à un ou plusieurs plugins ; le relais dit à chaque plugin le poste et
//! les régies où il y a accès (`x-strata-station`, `-name`, `-rooms`).
//!
//! Une régie sans poste est ouverte à tous les ordinateurs (les droits de chacun restent). Les noms
//! des régies viennent des réglages des plugins, qui les gardent (`rooms.json` : les derniers vus).
use axum::{
    extract::{Path as UrlPath, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    api::{bad, require, ApiResult},
    auth::{self, CurrentUser},
    state::Shared,
};

/// Le cookie qui porte le secret du poste.
pub const COOKIE: &str = "strata_station";

/// Une régie d'un poste et les plugins auxquels il y a accès (`*` : tous). Lu aussi sous sa forme
/// d'avant, le seul nom (tous les plugins).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RoomAccess {
    pub name: String,
    pub apps: Vec<String>,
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
    vec!["*".into()]
}

impl RoomAccess {
    /// Le poste a-t-il accès à ce plugin dans cette régie ?
    pub fn allows(&self, app: &str) -> bool {
        self.apps.iter().any(|a| a == "*" || a == app)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    pub id: String,
    pub name: String,
    /// SHA-256 de son secret (hex).
    hash: String,
    #[serde(default)]
    pub rooms: Vec<RoomAccess>,
    pub created_at: u64,
}

impl Station {
    /// Les régies où ce poste a accès à ce plugin.
    pub fn rooms_for<'a>(&'a self, app: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.rooms.iter().filter(move |r| r.allows(app)).map(|r| r.name.as_str())
    }
}

pub struct Stations {
    path: PathBuf,
    list: Mutex<Vec<Station>>,
    /// Les régies de chaque plugin (`rooms.json`).
    rooms: Mutex<BTreeMap<String, Vec<String>>>,
    rooms_path: PathBuf,
    seen: Mutex<HashMap<String, u64>>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn digest(secret: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, secret.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn clean_rooms(v: Vec<RoomAccess>) -> Vec<RoomAccess> {
    let mut out: Vec<RoomAccess> = Vec::new();
    for r in v {
        let name: String = r.name.trim().chars().take(60).collect();
        if name.is_empty() {
            continue;
        }
        let mut apps: Vec<String> = Vec::new();
        for a in r.apps {
            let a: String = a.trim().chars().take(60).collect();
            if !a.is_empty() && !apps.contains(&a) {
                apps.push(a);
            }
        }
        if apps.iter().any(|a| a == "*") {
            apps = every_app();
        }
        match out.iter_mut().find(|x| x.name == name) {
            Some(x) => {
                for a in apps {
                    if !x.apps.contains(&a) {
                        x.apps.push(a);
                    }
                }
            }
            None => out.push(RoomAccess { name, apps }),
        }
    }
    out
}

/// Les noms des régies d'un document de réglages (`None` : il n'en règle pas).
fn room_names(doc: &Value) -> Option<Vec<String>> {
    fn walk(v: &Value, out: &mut Option<Vec<String>>) {
        match v {
            Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("sets") => {
                let names = out.get_or_insert_with(Vec::new);
                for n in o.get("value").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r["name"].as_str()) {
                    if !n.trim().is_empty() && !names.iter().any(|x| x == n) {
                        names.push(n.to_string());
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

impl Stations {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("stations.json");
        let list = strata_core::files::read_json(&path).unwrap_or_default();
        let rooms_path = data_dir.join("rooms.json");
        let rooms = strata_core::files::read_json(&rooms_path).unwrap_or_default();
        Stations { path, list: Mutex::new(list), rooms: Mutex::new(rooms), rooms_path, seen: Mutex::new(HashMap::new()) }
    }

    /// Les régies d'un plugin, d'après ses réglages (`doc`) : ses champs `sets`.
    pub fn learn(&self, app: &str, doc: &Value) {
        let Some(names) = room_names(doc) else { return };
        let mut rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        if rooms.get(app) == Some(&names) {
            return;
        }
        rooms.insert(app.to_string(), names);
        if let Err(e) = strata_core::files::write_json(&self.rooms_path, &*rooms, false) {
            tracing::warn!("rooms.json: {e}");
        }
    }

    /// Les régies de ce plugin où aucun poste n'est mis : ouvertes à tous les ordinateurs.
    pub fn open_rooms(&self, app: &str) -> Vec<String> {
        let list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        let held = |n: &String| list.iter().any(|s| s.rooms.iter().any(|r| &r.name == n));
        rooms.get(app).into_iter().flatten().filter(|n| !held(n)).cloned().collect()
    }

    /// Le poste dit à un plugin (identifiant, nom, régies) : celui de cet ordinateur, plus les
    /// régies ouvertes ; un ordinateur non déclaré n'a qu'elles, sous leur nom.
    pub fn told(&self, st: Option<&Station>, app: &str) -> Option<(String, String, Vec<String>)> {
        let open = self.open_rooms(app);
        match st {
            Some(st) => Some((st.id.clone(), st.name.clone(), st.rooms_for(app).map(str::to_string).chain(open).collect())),
            None if open.is_empty() => None,
            None => Some(("open".into(), open.join(", "), open)),
        }
    }

    fn save(&self, list: &[Station]) -> Result<(), String> {
        strata_core::files::write_json(&self.path, &list, false).map_err(|e| format!("cannot save the stations: {e}"))
    }

    /// Le poste de ce navigateur (son cookie), vu à l'instant.
    pub fn of(&self, headers: &HeaderMap) -> Option<Station> {
        let secret = auth::cookie(headers, COOKIE)?;
        let h = digest(&secret);
        let st = self.list.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.hash == h).cloned()?;
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).insert(st.id.clone(), now_ms());
        Some(st)
    }

    fn view(&self, s: &Station) -> Value {
        json!({"id": s.id, "name": s.name, "rooms": s.rooms, "createdAt": s.created_at, "lastSeen": self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(&s.id)})
    }

    pub fn list(&self) -> Vec<Station> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn declare(&self, name: &str, rooms: Vec<RoomAccess>) -> Result<(Station, String), String> {
        let name: String = name.trim().chars().take(60).collect();
        if name.is_empty() {
            return Err("the station needs a name".into());
        }
        let secret = auth::new_token();
        let st = Station { id: strata_core::new_id(), name, hash: digest(&secret), rooms: clean_rooms(rooms), created_at: now_ms() };
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = list.clone();
        next.push(st.clone());
        self.save(&next)?;
        *list = next;
        Ok((st, secret))
    }

    fn modify(&self, id: &str, name: Option<String>, rooms: Option<Vec<RoomAccess>>) -> Result<Station, String> {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = list.clone();
        let st = next.iter_mut().find(|s| s.id == id).ok_or("no such station")?;
        if let Some(n) = name {
            let n: String = n.trim().chars().take(60).collect();
            if n.is_empty() {
                return Err("the station needs a name".into());
            }
            st.name = n;
        }
        if let Some(r) = rooms {
            st.rooms = clean_rooms(r);
        }
        let out = st.clone();
        self.save(&next)?;
        *list = next;
        Ok(out)
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = list.clone();
        let before = next.len();
        next.retain(|s| s.id != id);
        if next.len() == before {
            return Err("no such station".into());
        }
        self.save(&next)?;
        *list = next;
        Ok(())
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/station", get(this_station))
        .route("/api/stations", get(list).post(declare))
        .route("/api/stations/{id}", axum::routing::put(modify).delete(remove))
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
    let mut l = s.stations.list();
    l.sort_by_key(|st| st.name.to_lowercase());
    Ok(Json(json!({"stations": l.iter().map(|st| s.stations.view(st)).collect::<Vec<_>>(), "here": here})))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Body {
    name: Option<String>,
    rooms: Option<Vec<RoomAccess>>,
}

/// Déclare cet ordinateur comme poste (il remplace le poste qu'il était peut-être).
async fn declare(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap, Json(b): Json<Body>) -> ApiResult<Response> {
    require(me.admin)?;
    if let Some(old) = s.stations.of(&headers) {
        let _ = s.stations.remove(&old.id);
    }
    let (st, secret) = s.stations.declare(b.name.as_deref().unwrap_or(""), b.rooms.unwrap_or_default()).map_err(bad)?;
    tracing::info!("poste {} déclaré par {}", st.name, me.username);
    let mut res = Json(s.stations.view(&st)).into_response();
    res.headers_mut().insert(header::SET_COOKIE, station_cookie(&s, &headers, &secret));
    Ok(res)
}

async fn modify(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(b): Json<Body>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let st = s.stations.modify(&id, b.name, b.rooms).map_err(|e| if e == "no such station" { (StatusCode::NOT_FOUND, e) } else { bad(e) })?;
    Ok(Json(s.stations.view(&st)))
}

async fn remove(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, headers: HeaderMap) -> ApiResult<Response> {
    require(me.admin)?;
    let here = s.stations.of(&headers).is_some_and(|st| st.id == id);
    s.stations.remove(&id).map_err(|e| (StatusCode::NOT_FOUND, e))?;
    tracing::info!("poste {id} retiré par {}", me.username);
    let mut res = StatusCode::NO_CONTENT.into_response();
    if here {
        res.headers_mut().insert(header::SET_COOKIE, station_cookie(&s, &headers, ""));
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_station_is_found_by_its_cookie_only() {
        let dir = std::env::temp_dir().join(format!("strata-stations-{}", strata_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Stations::load(&dir);
        let room = |n: &str| RoomAccess { name: n.into(), apps: every_app() };
        let (st, secret) = s.declare(" Poste 1 ", vec![room("Régie A"), room("Régie A"), room(" ")]).unwrap();
        assert_eq!(st.name, "Poste 1");
        assert_eq!(st.rooms, vec![room("Régie A")]);
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("x=1; {COOKIE}={secret}").parse().unwrap());
        assert_eq!(s.of(&h).map(|x| x.id), Some(st.id.clone()));
        let mut wrong = HeaderMap::new();
        wrong.insert(header::COOKIE, format!("{COOKIE}=nope").parse().unwrap());
        assert!(s.of(&wrong).is_none());
        let b = RoomAccess { name: "Régie B".into(), apps: vec!["graphics".into(), " air ".into(), "air".into()] };
        s.modify(&st.id, None, Some(vec![room("Régie A"), b])).unwrap();
        let back = Stations::load(&dir).list().remove(0);
        assert_eq!(back.rooms[1].apps, vec!["graphics".to_string(), "air".to_string()]);
        assert_eq!(back.rooms_for("air").collect::<Vec<_>>(), vec!["Régie A", "Régie B"]);
        assert_eq!(back.rooms_for("livecut").collect::<Vec<_>>(), vec!["Régie A"]);
        s.remove(&st.id).unwrap();
        assert!(s.of(&h).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_room_without_a_station_is_open_to_every_computer() {
        let dir = std::env::temp_dir().join(format!("strata-rooms-{}", strata_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Stations::load(&dir);
        let doc = |names: &[&str]| {
            let v: Vec<Value> = names.iter().map(|n| json!({"name": n, "items": []})).collect();
            json!({"sections": [{"place": "newsroom/rooms", "cards": [{"fields": [{"key": "rooms", "type": "sets", "value": v}]}]}]})
        };
        // Aucune régie connue : aucun ordinateur n'est un poste.
        assert_eq!(s.told(None, "sound"), None);
        s.learn("sound", &doc(&["Régie A", "Régie B"]));
        assert_eq!(s.told(None, "sound"), Some(("open".into(), "Régie A, Régie B".into(), vec!["Régie A".into(), "Régie B".into()])));
        assert_eq!(s.told(None, "air"), None);
        // Un poste dans la régie A, même sans accès à Sound : elle n'est plus qu'à ses postes.
        let (st, _) = s.declare("Poste 1", vec![RoomAccess { name: "Régie A".into(), apps: vec!["air".into()] }]).unwrap();
        assert_eq!(s.told(None, "sound").unwrap().2, ["Régie B"]);
        assert_eq!(s.told(Some(&st), "sound"), Some((st.id.clone(), "Poste 1".into(), vec!["Régie B".into()])));
        // Des réglages sans régies n'effacent rien ; relu, c'est pareil ; supprimées, plus rien.
        s.learn("sound", &json!({"sections": [{"cards": []}]}));
        assert_eq!(Stations::load(&dir).open_rooms("sound"), ["Régie B"]);
        s.learn("sound", &doc(&[]));
        assert_eq!(s.told(None, "sound"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rooms_saved_by_name_alone_give_every_plugin() {
        let r: Vec<RoomAccess> = serde_json::from_str(r#"["Régie A", {"name": "Régie B", "apps": ["air"]}, {"name": "Régie C"}]"#).unwrap();
        assert!(r[0].allows("graphics"));
        assert!(r[1].allows("air") && !r[1].allows("graphics"));
        assert!(r[2].allows("graphics"));
    }
}
