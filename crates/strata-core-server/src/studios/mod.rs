//! Les studios (Réglages › Strata Studio) : le numéro et le nom de chacun, ses caméras, ce qui
//! le commande (tablette, écran tactile, Stream Deck) et son écran de contrôle. Le Core les garde
//! (`studios.json`) ; le plugin qui déclare `[studios]` dans sa fiche les fait tourner.
//!
//! ```text
//! GET  /api/studios        → {"studios": [Studio], "app": "<plugin>" | null}
//! PUT  /api/studios        {"studios": [Studio]}
//! POST /api/studios/lights {"studio": "<id>", "lights": {…}, "do": "scene" | "look" | "locate" | "stop", "id": "…"}
//! POST /api/studios/decor?name=…  un fichier GLB → {"file", "name", "size"} ; GET /api/studios/decor/{file}
//! POST /api/studios/screen {"studio": "<id>"} : l'écran de contrôle change d'adresse
//! GET  /api/studios/live   → {"studios": {"<id>": {"cameras": {…}, "controls": {…}, "screen": {…}, "page": {…}}}}
//! GET  /api/studios/levels?studio=<id> → {"inputs": {"<entrée>": [dBFS par voie]}}
//! GET  /api/studios/calls  → {"channels": [{"n", "guest"}], "waiting": [guest]} | null (sans Strata Call) ; guest : {"id", "name"}
//! POST /api/studios/calls  {"guest": "<id>", "ch": 2} : l'invité prend ce canal (0 : il attend)
//! GET  /api/studios/calls/{guest}/snap : son image (JPEG)
//! GET  /api/studios/graphics → les modèles et les zones des projets chargés ; /{projet}/{modèle} : son image (PNG)
//! GET  /api/studios/air    → les voies de Strata Air et ses profils
//! GET  /api/studios/models/{service} → {"models": ["…"]}
//! POST /api/studios/test   {"studio", "what", "id", "with"} → {"ok", "text"} : un essai (`tests_of`)
//! ```
//!
//! Chez le plugin (`path` de `[studios]`) : `POST` la liste à chaque changement, `GET` ce qui est
//! branché. Les mots de passe ne sont donnés qu'à lui. Il la relit aussi lui-même (`GET /api/studios`, `X-Strata-App`) à son démarrage et à chaque
//! `POST /strata/changed`.
//!
//! La source d'une caméra n'est pas ici : c'est le lien du Routage vers l'entrée du plugin qui porte
//! l'identifiant de la caméra. Chaque studio est un bloc du plugin dans le Routage (`block` d'une
//! entrée et d'un canal), et une régie de la page Postes.
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use axum::{
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, Path as UrlPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    access::Who,
    api::{bad, blocking, internal, require, ApiResult},
    apps::Installed,
    auth::{CurrentUser, MaybeUser},
    sources::Source,
    state::{AppState, Shared},
};

mod devices;
mod gear;
mod live;
mod set;
mod tests_of;
use devices::{Lights, Mixer, Power, Recorder, Store, MASK};
use gear::{Ai, Dress, Net, Player};

/// Le studio de départ : celui du plugin d'avant les studios (ses flux gardent leurs noms).
pub const HOME: &str = "studio";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Camera {
    /// L'identifiant de son entrée chez le plugin.
    pub id: String,
    /// `ptz` (motorisée) ou `fixed`.
    pub kind: String,
    pub name: String,
    /// Où la commander (motorisée), et le port de VISCA (0 : celui d'usage, 52381).
    pub address: String,
    pub port: u16,
    /// Son compte (celui de sa page web).
    pub user: String,
    pub password: String,
    /// Où elle est sur le plateau (mètres), et sa hauteur (0 : pas placée).
    pub x: f64,
    pub z: f64,
    pub h: f64,
    /// Orientée à la main (degrés, 0 : le public) ; vide : vers la personne qu'elle montre.
    pub turn: Option<i16>,
}

/// Ce qui commande le studio.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Control {
    pub id: String,
    /// `tablet`, `touch` ou `deck`.
    pub kind: String,
    pub name: String,
    /// Le poste déclaré (tablette, écran tactile).
    pub station: String,
    /// L'adresse d'un Stream Deck.
    pub address: String,
}

/// Une entrée prévue, en plus des caméras : toujours là chez le plugin, reliée ou non.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Line {
    /// L'identifiant de son entrée chez le plugin.
    pub id: String,
    /// `audio` (du son seul), `call` (un invité à distance), `graphics` (l'habillage), `player` (l'image du player de même
    /// identifiant) ou `other`.
    pub kind: String,
    pub name: String,
    /// Du son : les voies dont le studio se sert (0 : toutes).
    pub first: u8,
    pub last: u8,
}

const KINDS: [&str; 5] = ["audio", "call", "graphics", "player", "other"];

/// Le micro d'une place : une entrée du studio, et sa voie (0 : toutes) ; `input` vide : aucun.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Mic {
    pub input: String,
    pub channel: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Studio {
    pub id: String,
    pub number: u32,
    pub name: String,
    pub cameras: Vec<Camera>,
    /// Ses autres entrées ; `null` : pas encore reprises du plugin ([`adopt`]), qui garde alors les siennes.
    pub lines: Option<Vec<Line>>,
    /// Le micro de chaque place, dans l'ordre des places.
    pub mics: Vec<Mic>,
    pub controls: Vec<Control>,
    /// L'écran de contrôle : `web` (une adresse à ouvrir) ou `output` (une sortie du serveur).
    pub screen: String,
    /// Avant le Core 0.5.233 : l'ordinateur avait son entrée (`pc`). C'est maintenant une source comme une autre ; gardé
    /// pour un plugin pas encore à jour.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub computer: bool,
    pub mixer: Mixer,
    pub store: Store,
    pub recorders: Vec<Recorder>,
    pub players: Vec<Player>,
    /// La commande de l'écran de contrôle par le réseau.
    pub back: Net,
    pub dress: Dress,
    pub ai: Ai,
    pub lights: Lights,
    pub power: Power,
    pub set: set::Set,
}

/// Un mot de passe gardé ne sort pas du serveur ; renvoyé tel quel, c'est celui d'avant.
fn hide(mut l: Vec<Studio>) -> Vec<Studio> {
    l.iter_mut().flat_map(passwords).filter(|(_, p)| !p.is_empty()).for_each(|(_, p)| *p = MASK.into());
    l
}

fn unhide(mut l: Vec<Studio>, was: &[Studio]) -> Vec<Studio> {
    let mut old = was.to_vec();
    let kept: std::collections::HashMap<String, String> = old.iter_mut().flat_map(passwords).map(|(id, p)| (id, p.clone())).collect();
    l.iter_mut().flat_map(passwords).filter(|(_, p)| *p == MASK).for_each(|(id, p)| *p = kept.get(&id).cloned().unwrap_or_default());
    l
}

/// Ses mots de passe, chacun avec de quoi le retrouver.
fn passwords(s: &mut Studio) -> Vec<(String, &mut String)> {
    let of = s.id.clone();
    let cams = s.cameras.iter_mut().map(|c| (c.id.clone(), &mut c.password));
    let mut l: Vec<(String, &mut String)> = cams.chain(s.recorders.iter_mut().map(|r| (format!("{of}/{}", r.id), &mut r.password))).collect();
    l.extend(s.players.iter_mut().map(|p| (format!("{of}/{}", p.id), &mut p.password)));
    l.extend(s.set.screens.iter_mut().map(|x| (format!("{of}/screen/{}", x.id), &mut x.net.key)));
    l.push((format!("{of}/back"), &mut s.back.key));
    l.push((format!("{of}/ai"), &mut s.ai.key));
    l
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
struct Doc {
    studios: Vec<Studio>,
}

pub struct Studios {
    path: PathBuf,
    doc: Mutex<Doc>,
    /// Rien n'est encore réglé : le studio de départ attend de reprendre les entrées du plugin.
    fresh: Mutex<bool>,
}

fn home() -> Studio {
    Studio { id: HOME.into(), number: 1, name: "Studio 1".into(), screen: "web".into(), ..Studio::default() }
}

/// Un identifiant : court, sans rien qui gêne une adresse ou un nom de flux.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn name(s: &str) -> Result<String, String> {
    let n: String = s.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if n.is_empty() {
        Err("a name is missing".into())
    } else {
        Ok(n)
    }
}

/// `hôte` ou `hôte:port` ; vide : pas encore branché.
fn address(s: &str) -> Result<String, String> {
    let a = s.trim();
    let (host, port) = match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h, Some(p)),
        _ => (a, None),
    };
    let host_ok = host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:".contains(&b));
    if a.is_empty() || (host_ok && !host.is_empty() && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0))) {
        Ok(a.to_string())
    } else {
        Err(format!("not an address: {a}"))
    }
}

/// L'adresse et son port, quand ils sont écrits ensemble.
fn split(a: String, port: u16) -> (String, u16) {
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse().unwrap_or(port)),
        _ => (a, port),
    }
}

/// Remet la liste au propre, ou dit ce qui ne va pas.
fn clean(list: Vec<Studio>) -> Result<Vec<Studio>, String> {
    let mut ids = std::collections::HashSet::new();
    let mut numbers = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    let mut cams = std::collections::HashSet::new();
    if list.len() > 50 {
        return Err("50 studios at most".into());
    }
    let mut out = Vec::new();
    for s in list {
        let n = name(&s.name)?;
        if !valid_id(&s.id) || !ids.insert(s.id.clone()) {
            return Err(format!("{n}: a studio has its own id"));
        }
        if !(1..=999).contains(&s.number) || !numbers.insert(s.number) {
            return Err("each studio has its own number, from 1 to 999".into());
        }
        if !names.insert(n.to_lowercase()) {
            return Err("each studio has its own name".into());
        }
        if s.cameras.len() > 32 || s.controls.len() > 16 {
            return Err(format!("{n}: 32 cameras and 16 devices at most"));
        }
        let mut cameras = Vec::new();
        for c in s.cameras {
            if !valid_id(&c.id) || !cams.insert(c.id.clone()) {
                return Err(format!("{n}: a camera has its own id"));
            }
            let name = name(&c.name)?;
            let (x, z, h) = (set::at(c.x), set::at(c.z), set::high(c.h));
            let turn = c.turn.map(set::angle);
            cameras.push(if c.kind == "ptz" {
                let (address, port) = split(address(&c.address)?, c.port);
                let password = c.password.chars().filter(|c| !c.is_control()).take(128).collect();
                Camera { name, address, port, user: devices::line(&c.user, 128), password, x, z, h, turn, ..c }
            } else {
                Camera { id: c.id, kind: "fixed".into(), name, x, z, h, turn, ..Camera::default() }
            });
        }
        let mut lines = s.lines;
        for l in lines.iter_mut().flatten() {
            if !valid_id(&l.id) || !cams.insert(l.id.clone()) || !KINDS.contains(&l.kind.as_str()) {
                return Err(format!("{n}: an input has its own id and its kind"));
            }
            l.name = name(&l.name)?;
            if l.kind != "audio" || l.first == 0 || l.last < l.first || l.last > 64 {
                (l.first, l.last) = (0, 0);
            }
        }
        if lines.as_ref().is_some_and(|l| l.len() > 64) {
            return Err(format!("{n}: 64 inputs at most"));
        }
        let mut mics = s.mics;
        mics.truncate(16);
        for m in &mut mics {
            let there = cameras.iter().any(|c| c.id == m.input) || lines.iter().flatten().any(|l| l.id == m.input);
            if !there {
                *m = Mic::default();
            }
            m.channel = m.channel.min(64);
        }
        let mut own = std::collections::HashSet::new();
        let mut controls = Vec::new();
        for c in s.controls {
            if !valid_id(&c.id) || !own.insert(c.id.clone()) {
                return Err(format!("{n}: a device has its own id"));
            }
            let deck = match c.kind.as_str() {
                "deck" => true,
                "tablet" | "touch" => false,
                k => return Err(format!("not a device: {k}")),
            };
            controls.push(Control {
                name: name(&c.name)?,
                address: if deck { address(&c.address)? } else { String::new() },
                station: if deck { String::new() } else { c.station.trim().chars().take(64).collect() },
                id: c.id,
                kind: c.kind,
            });
        }
        let screen = if s.screen == "output" { "output" } else { "web" };
        let ids: Vec<String> = cameras.iter().map(|c| c.id.clone()).collect();
        let of = |e: String| format!("{n}: {e}");
        let mixer = devices::mixer(s.mixer, &ids).map_err(of)?;
        let lights = devices::lights(s.lights).map_err(of)?;
        let recorders = devices::recorders(s.recorders, &ids, &mixer).map_err(of)?;
        // Le player parti, son image n'a plus d'entrée ; la page la crée avec lui.
        let players = gear::players(s.players, &recorders).map_err(of)?;
        for l in lines.iter_mut() {
            l.retain(|x| x.kind != "player" || players.iter().any(|p| p.id == x.id));
        }
        out.push(Studio {
            recorders,
            players,
            back: gear::net(s.back).map_err(of)?,
            dress: gear::dress(s.dress),
            ai: gear::ai(s.ai).map_err(of)?,
            store: devices::store(s.store),
            power: devices::power(s.power, &lights),
            set: set::clean(s.set).map_err(of)?,
            id: s.id,
            number: s.number,
            computer: s.computer,
            screen: screen.into(),
            name: n,
            cameras,
            lines,
            mics,
            controls,
            mixer,
            lights,
        });
    }
    out.sort_by_key(|s| s.number);
    Ok(out)
}

impl Studios {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("studios.json");
        let doc: Option<Doc> = strata_core::files::read_json(&path);
        let fresh = doc.is_none();
        Studios { path, doc: Mutex::new(doc.unwrap_or_else(|| Doc { studios: vec![home()] })), fresh: Mutex::new(fresh) }
    }

    pub fn all(&self) -> Vec<Studio> {
        self.doc.lock().unwrap_or_else(|e| e.into_inner()).studios.clone()
    }

    fn save(&self, list: Vec<Studio>) -> Result<(), String> {
        let next = Doc { studios: list };
        let mut doc = self.doc.lock().unwrap_or_else(|e| e.into_inner());
        strata_core::files::write_json(&self.path, &next, true).map_err(|e| format!("cannot save the studios: {e}"))?;
        *doc = next;
        *self.fresh.lock().unwrap_or_else(|e| e.into_inner()) = false;
        Ok(())
    }

    fn fresh(&self) -> bool {
        *self.fresh.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Le plugin qui fait tourner les studios (`[studios]` de sa fiche) et l'adresse où les lui donner.
fn app_of(s: &AppState) -> Option<(Installed, String)> {
    s.apps.all().iter().find_map(|a| a.manifest.studios.as_ref().map(|d| (a.clone(), d.path.clone())))
}

/// Les blocs d'un plugin dans le Routage (id, nom) : les studios, pour celui qui les fait tourner.
pub fn blocks_of(s: &AppState, a: &Installed) -> Vec<(String, String)> {
    if a.manifest.studios.is_none() {
        return Vec::new();
    }
    s.studios.all().into_iter().map(|x| (x.id, x.name)).collect()
}

/// Les sorties de plugins qu'une voie de Strata Air enregistre pour un studio (leurs clés) : Air n'enregistre qu'un flux
/// déjà encodé, le Core encode donc aussi celles-là.
pub fn taped(s: &AppState) -> std::collections::HashSet<String> {
    let Some((a, _)) = app_of(s) else { return Default::default() };
    taped_of(&a.manifest.id, &s.studios.all(), &crate::flows::inputs_seen())
}

fn taped_of(app: &str, l: &[Studio], inputs: &[(String, String, String)]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for x in l {
        for r in x.recorders.iter().filter(|r| r.kind == "air" && !r.channel.is_empty()) {
            if matches!(r.records.as_str(), "pgm" | "clean") {
                let ch = if x.id == HOME { r.records.clone() } else { format!("{}.{}", x.id, r.records) };
                out.insert(crate::sources::output_key(app, &ch));
            } else if let Some((_, _, key)) = inputs.iter().find(|(p, i, k)| p == app && *i == r.records && k.starts_with("plugin/")) {
                out.insert(key.clone());
            }
        }
    }
    out
}

/// Les studios, comme régies de la page Postes (aucun sans plugin qui les fait tourner).
pub fn rooms(s: &AppState) -> Vec<String> {
    app_of(s).map_or(Vec::new(), |_| s.studios.all().into_iter().map(|x| x.name).collect())
}

fn ask(a: &Installed, path: &str, body: Option<Value>) -> Option<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).http_status_as_error(false).build().into();
    let url = format!("http://127.0.0.1:{}{path}", a.manifest.port);
    let mut res = match body {
        Some(b) => agent.post(&url).header("content-type", "application/json").send(serde_json::to_vec(&b).ok()?.as_slice()).ok()?,
        None => agent.get(&url).call().ok()?,
    };
    if !res.status().is_success() {
        return None;
    }
    let b = res.body_mut().with_config().limit(1024 * 1024).read_to_vec().ok()?;
    Some(serde_json::from_slice(&b).unwrap_or(Value::Null))
}

/// Ce qu'est une entrée que le plugin avait déjà, d'après sa source.
fn kind_of(key: &str, sources: &[Source]) -> &'static str {
    let from = crate::sources::output_of_key(key).map_or("", |x| x.0);
    match (from, sources.iter().find(|x| x.key == key)) {
        ("call", _) => "call",
        ("graphics", _) => "graphics",
        (_, Some(x)) if x.video.is_none() && !x.audio.is_empty() => "audio",
        _ => "other",
    }
}

/// Les entrées que le plugin avait avant qu'on en règle le nombre (Core 0.5.237) deviennent celles de
/// chaque studio, sous le même identifiant : leurs liens et les émissions restent.
fn adopt_lines(s: &AppState) {
    static TRIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let mut l = s.studios.all();
    if l.iter().all(|x| x.lines.is_some()) {
        return;
    }
    // Un plugin à entrées multiples est d'avant : il garde les siennes.
    let Some((a, _)) = app_of(s).filter(|(a, _)| a.active && !crate::inputs::multiple(a)) else { return };
    let Some(own) = crate::inputs::read(s, &a) else { return };
    // Une source pas encore vue : on ne sait pas ce qu'elle est. Au plus une minute.
    let sources = crate::sources::recent(s);
    let known = |i: &crate::inputs::Input| i.source.is_empty() || sources.iter().any(|x| x.key == i.source);
    if !own.iter().all(known) && TRIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
        return;
    }
    let cams: std::collections::HashSet<String> = l.iter().flat_map(|x| x.cameras.iter().map(|c| c.id.clone())).collect();
    let first = l.first().map(|x| x.id.clone()).unwrap_or_default();
    for st in l.iter_mut().filter(|x| x.lines.is_none()) {
        let back = |id: &str| ["mpgm", "mclean"].iter().any(|k| id.strip_suffix(k).is_some_and(|x| x.is_empty() || x.ends_with('-')));
        let mine = own.iter().filter(|i| i.block == st.id || (i.block.is_empty() && st.id == first));
        let mine = mine.filter(|i| valid_id(&i.id) && !cams.contains(&i.id) && !back(&i.id) && !i.source.is_empty());
        let line = |i: &crate::inputs::Input| {
            // Une entrée ajoutée depuis le Routage n'a pas de nom à elle : celui de sa source.
            let own = Some(i.name.trim()).filter(|n| !n.is_empty() && *n != "Source");
            let of = sources.iter().find(|x| x.key == i.source).map(|x| x.name.trim());
            let name = own.or(of).filter(|n| !n.is_empty()).unwrap_or("Source");
            let kind = kind_of(&i.source, &sources);
            // « Call · Call 1 » : le nom du plugin est déjà dit.
            let name = if kind == "call" { name.rsplit(" · ").next().unwrap_or(name) } else { name };
            Line { id: i.id.clone(), kind: kind.into(), name: name.chars().take(60).collect(), ..Line::default() }
        };
        st.lines = Some(mine.map(line).collect());
    }
    match clean(l).and_then(|l| s.studios.save(l)) {
        Ok(()) => {
            tracing::info!("studios : les entrées de {} sont maintenant réglées ici", a.manifest.name);
            s.revs.bump("studios");
        }
        Err(e) => tracing::warn!("studios : {e}"),
    }
}

/// Reprend ce que le plugin avait avant que le Core le règle.
pub fn adopt(s: &AppState) {
    adopt_cameras(s);
    adopt_lines(s);
}

/// Au premier démarrage, le studio de départ prend pour caméras les images que le plugin reçoit déjà
/// (pas celles d'un autre plugin : un invité à distance n'est pas une caméra).
fn adopt_cameras(s: &AppState) {
    if !s.studios.fresh() {
        return;
    }
    let Some((a, _)) = app_of(s).filter(|(a, _)| a.active) else { return };
    let sources = crate::sources::recent(s);
    let mut st = home();
    for (_, i) in crate::inputs::taken(s, &Who::core()).iter().filter(|(p, i)| *p == a.manifest.id && valid_id(&i.id)) {
        if sources.iter().any(|x| x.key == i.source && x.video.is_some() && x.way == "in") {
            let name = if i.name.trim().is_empty() { format!("Caméra {}", st.cameras.len() + 1) } else { i.name.clone() };
            st.cameras.push(Camera { id: i.id.clone(), kind: "fixed".into(), name, ..Camera::default() });
        }
    }
    if st.cameras.is_empty() {
        return;
    }
    let n = st.cameras.len();
    match clean(vec![st]).and_then(|l| s.studios.save(l)) {
        Ok(()) => {
            tracing::info!("studios : {n} caméra(s) reprise(s) du plugin {}", a.manifest.name);
            s.revs.bump("studios");
        }
        Err(e) => tracing::warn!("studios : {e}"),
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/studios", get(list).put(put))
        .route("/api/studios/live", get(live))
        .route("/api/studios/levels", get(live::levels))
        .route("/api/studios/calls", get(live::calls).post(live::place))
        .route("/api/studios/calls/{guest}/snap", get(live::snap))
        .route("/api/studios/graphics", get(live::graphics))
        .route("/api/studios/graphics/{project}/{template}", get(live::template))
        .route("/api/studios/air", get(live::air))
        .route("/api/studios/models/{provider}", get(live::models))
        .route("/api/studios/test", post(tests_of::test))
        .route("/api/studios/lights", post(lights))
        .route("/api/studios/screen", post(renew))
        .route("/api/studios/decor", post(add_decor).layer(DefaultBodyLimit::disable()))
        .route("/api/studios/decor/{file}", get(decor))
}

async fn list(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, MaybeUser(me): MaybeUser) -> ApiResult<Json<Value>> {
    let app = app_of(&s).map(|(a, _)| a.manifest.id);
    let mut l = s.studios.all();
    if me.as_ref().is_some_and(|u| u.admin) {
        l = hide(l);
    } else {
        // Le plugin qui les fait tourner, depuis la machine.
        crate::dests::owner(&s, peer, &headers, me, app.as_deref().unwrap_or(""))?;
    }
    Ok(Json(json!({ "studios": l, "app": app })))
}

/// Ce qui est branché, dit par le plugin (vide : il ne répond pas).
async fn live(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let at = headers.get(header::HOST).and_then(|h| h.to_str().ok()).map(str::to_string);
    blocking(move || {
        let Some((a, p)) = app_of(&s).filter(|(a, _)| a.active) else { return Json(json!({ "studios": {} })) };
        let mut v = ask(&a, &p, None).filter(Value::is_object).unwrap_or_else(|| json!({ "studios": {} }));
        // Le plugin ne connaît que le chemin de ses pages.
        let base = s.config.load().app_url_at(&a.manifest.id, a.manifest.port, at.as_deref());
        for x in v["studios"].as_object_mut().into_iter().flat_map(|o| o.values_mut()) {
            for k in ["screen", "page", "desk"] {
                if let Some(u) = x[k]["url"].as_str().and_then(|u| u.strip_prefix('/')) {
                    x[k]["url"] = json!(format!("{}/{u}", base.trim_end_matches('/')));
                }
            }
        }
        Json(v)
    })
    .await
}

#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    name: String,
}

/// Un décor : gardé tout de suite, pris par un studio quand la page est enregistrée.
async fn add_decor(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Named>, mut b: Body) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let mut all = Vec::new();
    while let Some(f) = b.frame().await {
        let f = f.map_err(|e| bad(format!("the upload was cut: {e}")))?;
        if let Ok(d) = f.into_data() {
            if (all.len() + d.len()) as u64 > set::MOST {
                return Err((StatusCode::PAYLOAD_TOO_LARGE, "this file is too big: 60 MB at most".into()));
            }
            all.extend_from_slice(&d);
        }
    }
    blocking(move || {
        set::check(&all).map_err(bad)?;
        let dir = set::dir(&s.data_dir);
        std::fs::create_dir_all(&dir).map_err(internal)?;
        let file = format!("{}.glb", strata_core::new_id());
        strata_core::files::write_atomic(&dir.join(&file), &all, false).map_err(internal)?;
        tracing::info!("studios : décor ajouté par {}", me.username);
        Ok(Json(json!({ "file": file, "name": devices::line(&q.name, 120), "size": all.len() })))
    })
    .await?
}

/// Le fichier d'un décor, pour la page des studios et pour le plugin qui les fait tourner.
async fn decor(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(me): MaybeUser,
    UrlPath(file): UrlPath<String>,
) -> ApiResult<impl IntoResponse> {
    if !me.as_ref().is_some_and(|u| u.admin) {
        let app = app_of(&s).map(|(a, _)| a.manifest.id);
        crate::dests::owner(&s, peer, &headers, me, app.as_deref().unwrap_or(""))?;
    }
    let none = || (StatusCode::NOT_FOUND, "this set file does not exist".to_string());
    if !set::valid_file(&file) {
        return Err(none());
    }
    let b = tokio::fs::read(set::dir(&s.data_dir).join(&file)).await.map_err(|_| none())?;
    // Un décor changé porte un autre nom.
    Ok(([(header::CONTENT_TYPE, "model/gltf-binary"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], b))
}

/// Essaye des lumières, même pas encore enregistrées : une ambiance, un projecteur qui clignote.
#[derive(Serialize, Deserialize)]
struct Try {
    studio: String,
    lights: Lights,
    /// `scene` : l'ambiance `id` ; `look` : la même, le temps que la page reste ouverte ; `locate` : le projecteur
    /// `id` clignote ; `stop` : les lumières reviennent.
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    id: String,
}

async fn lights(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut b): Json<Try>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    b.lights = devices::lights(b.lights).map_err(bad)?;
    blocking(move || tell(&s, "lights", &b)).await?
}

#[derive(Serialize, Deserialize)]
struct Renew {
    studio: String,
}

/// L'écran de contrôle d'un studio change d'adresse : l'ancienne ne marche plus.
async fn renew(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Renew>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || {
        let r = tell(&s, "screen", &b)?;
        tracing::info!("studios : nouvelle adresse d'écran de contrôle, par {}", me.username);
        s.revs.bump("studios");
        Ok(r)
    })
    .await?
}

/// Demande au plugin (`<path>/<what>`), et rend ce qui n'a pas marché.
fn tell(s: &AppState, what: &str, b: &impl Serialize) -> ApiResult<Json<Value>> {
    let (a, p) = app_of(s).filter(|(a, _)| a.active).ok_or_else(|| bad("the plugin is not running"))?;
    let url = format!("http://127.0.0.1:{}{p}/{what}", a.manifest.port);
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).http_status_as_error(false).build().into();
    let mut r = agent
        .post(&url)
        .header("content-type", "application/json")
        .send(serde_json::to_vec(b).map_err(bad)?.as_slice())
        .map_err(|_| bad(format!("{} does not answer", a.manifest.name)))?;
    if r.status().is_success() {
        return Ok(Json(json!({ "ok": true })));
    }
    let why = r.body_mut().with_config().limit(1000).read_to_string().unwrap_or_default();
    Err(bad(if [404, 405].contains(&r.status().as_u16()) || why.trim().is_empty() {
        format!("{} does not know how to do this yet", a.manifest.name)
    } else {
        why
    }))
}

#[derive(Deserialize)]
struct Put {
    studios: Vec<Studio>,
}

async fn put(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Put>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let was = s.studios.all();
    let mut next = unhide(b.studios, &was);
    // Une page d'avant ces entrées ne les efface pas.
    for x in next.iter_mut().filter(|x| x.lines.is_none()) {
        x.lines = was.iter().find(|y| y.id == x.id).and_then(|y| y.lines.clone());
    }
    let next = clean(next).map_err(bad)?;
    s.studios.save(next.clone()).map_err(bad)?;
    tracing::info!("studios enregistrés par {}", me.username);
    s.stations.set_studios(rooms(&s));
    let s2 = s.clone();
    blocking(move || {
        // Le plugin les prend tout de suite : les entrées des nouvelles caméras sont là pour les liens qui suivent.
        if let Some((a, path)) = app_of(&s2).filter(|(a, _)| a.active) {
            if ask(&a, &path, Some(json!({ "studios": next }))).is_none() {
                tracing::warn!("studios : {} ne répond pas, il les lira à son démarrage", a.manifest.name);
            }
            let id = a.manifest.id.clone();
            crate::inputs::forget();
            follow_stations(&s2, &id, &was, &next);
        }
        set::sweep(&s2.data_dir, &next);
        s2.revs.bump("studios");
        s2.revs.bump("outputs");
        s2.revs.bump("rooms");
        s2.stations.set_links(crate::flows::graph::ports(&s2));
        crate::access::changed(&s2);
    })
    .await?;
    Ok(Json(json!({ "ok": true, "studios": hide(s.studios.all()) })))
}

/// Les canaux de chaque studio, tels qu'un poste les a.
fn outputs_of(s: &AppState, app: &str, l: &[Studio]) -> impl Fn(&str) -> Vec<String> + use<> {
    let channels = match crate::dests::channels_of(s, app, Duration::ZERO) {
        crate::dests::PluginChannels::Listed(l) => l,
        _ => Vec::new(),
    };
    // Un canal sans studio est celui du premier.
    let first = l.first().map(|x| x.id.clone()).unwrap_or_default();
    move |id| channels.iter().filter(|c| c.block == id || (c.block.is_empty() && id == first)).map(|c| format!("o:{}", c.id)).collect()
}

/// Un poste ajouté dans la régie d'un studio y a l'antenne.
pub fn welcome(s: &AppState, station: &str, room: &str) {
    let l = s.studios.all();
    let Some((x, (a, _))) = l.iter().find(|x| x.name == room).zip(app_of(s)) else { return };
    let id = &a.manifest.id;
    log(s.stations.give(station, None, id, &outputs_of(s, id, &l)(&x.id), &[]));
}

/// Les tablettes et écrans tactiles ajoutés sont rangés dans leur studio et y ont l'antenne ; ceux
/// retirés ne l'ont plus. Un studio renommé garde ses postes, un studio supprimé les laisse sans régie.
fn follow_stations(s: &AppState, app: &str, was: &[Studio], next: &[Studio]) {
    let of = outputs_of(s, app, next);
    let held = |l: &[Studio]| -> Vec<(String, String)> {
        l.iter().flat_map(|x| x.controls.iter().filter(|c| !c.station.is_empty()).map(|c| (x.id.clone(), c.station.clone()))).collect()
    };
    let (before, now) = (held(was), held(next));
    for o in was {
        let to = next.iter().find(|x| x.id == o.id).map_or("", |x| x.name.as_str());
        if to != o.name {
            log(s.stations.rename_room(&o.name, to));
        }
    }
    for (id, st) in before.iter().filter(|x| !now.contains(x)) {
        log(s.stations.give(st, None, app, &[], &of(id)));
    }
    for (id, st) in now.iter().filter(|x| !before.contains(x)) {
        let room = next.iter().find(|x| x.id == *id).map(|x| x.name.clone());
        log(s.stations.give(st, room.as_deref(), app, &of(id), &[]));
    }
}

fn log(r: Result<(), String>) {
    if let Err(e) = r {
        tracing::warn!("studios : {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio(id: &str, number: u32, name: &str) -> Studio {
        Studio { id: id.into(), number, name: name.into(), ..Studio::default() }
    }

    #[test]
    fn what_air_tapes_for_a_studio_is_encoded() {
        let r =
            |kind: &str, channel: &str, records: &str| Recorder { kind: kind.into(), channel: channel.into(), records: records.into(), ..Recorder::default() };
        let mut a = studio(HOME, 1, "A");
        a.recorders = vec![r("air", "E", "pgm"), r("air", "", "clean"), r("hyperdeck", "", "clean"), r("air", "F", "c1"), r("air", "G", "c2")];
        let mut b = studio("b", 2, "B");
        b.recorders = vec![r("air", "H", "clean")];
        let i = |id: &str, key: &str| ("studio".to_string(), id.to_string(), key.to_string());
        let got = taped_of("studio", &[a, b], &[i("c1", "plugin/sim/cam1"), i("c2", "sdi/a/1")]);
        let mut got: Vec<_> = got.into_iter().collect();
        got.sort();
        // Une caméra reçue par le Core a déjà son flux encodé.
        assert_eq!(got, ["plugin/sim/cam1", "plugin/studio/b.clean", "plugin/studio/pgm"]);
    }

    #[test]
    fn studios_are_checked_and_kept_in_order() {
        let cam = |id: &str, kind: &str, a: &str| Camera {
            id: id.into(),
            kind: kind.into(),
            name: format!(" {id} "),
            address: a.into(),
            x: 2.0,
            z: 99.0,
            h: 1.4,
            ..Camera::default()
        };
        let mut a = studio("a", 2, " Podcast ");
        a.cameras = vec![cam("c1", "ptz", " 10.1.20.11 "), cam("c2", "fixed", "10.1.20.12")];
        a.controls = vec![Control { id: "d".into(), kind: "deck".into(), name: "Deck".into(), station: "x".into(), address: "deck.lan:5343".into() }];
        let l = clean(vec![a.clone(), studio("b", 1, "Plateau")]).unwrap();
        assert_eq!(l.iter().map(|x| (x.number, x.name.as_str())).collect::<Vec<_>>(), [(1, "Plateau"), (2, "Podcast")]);
        assert!(l[1].cameras.iter().all(|c| (c.x, c.z, c.h) == (2.0, 30.0, 1.4)));
        // Une caméra fixe n'a pas d'adresse, un Stream Deck pas de poste.
        assert_eq!(l[1].cameras.iter().map(|c| (c.name.as_str(), c.address.as_str())).collect::<Vec<_>>(), [("c1", "10.1.20.11"), ("c2", "")]);
        assert_eq!((l[1].controls[0].station.as_str(), l[1].controls[0].address.as_str(), l[1].screen.as_str()), ("", "deck.lan:5343", "web"));
        // Un numéro, un nom, un identifiant pris deux fois ; une caméra dans deux studios ; une mauvaise adresse.
        assert!(clean(vec![studio("a", 1, "A"), studio("b", 1, "B")]).is_err());
        assert!(clean(vec![studio("a", 1, "A"), studio("b", 2, "a")]).is_err());
        assert!(clean(vec![studio("a", 1, "A"), studio("a", 2, "B")]).is_err());
        assert!(clean(vec![studio("a", 0, "A")]).is_err() && clean(vec![studio("a", 1, " ")]).is_err());
        let mut b = studio("b", 1, "Plateau");
        b.cameras = vec![cam("c1", "fixed", "")];
        assert!(clean(vec![a.clone(), b]).is_err());
        a.cameras[0].address = "10.0.0.9:52400".into();
        let c = &clean(vec![a.clone()]).unwrap()[0].cameras[0];
        assert_eq!((c.address.as_str(), c.port), ("10.0.0.9", 52400));
        for bad in ["http://x", "10.0.0.1:0", "a b", ":5"] {
            a.cameras[0].address = bad.into();
            assert!(clean(vec![a.clone()]).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_password_stays_on_the_server() {
        let mut a = studio("a", 1, "Plateau");
        let c =
            |id: &str, p: &str| Camera { id: id.into(), kind: "ptz".into(), name: id.into(), user: "admin".into(), password: p.into(), ..Camera::default() };
        a.cameras = vec![c("c1", "un"), c("c2", "")];
        a.recorders = vec![Recorder { id: "r".into(), kind: "hyperdeck".into(), name: "Deck".into(), password: "deux".into(), ..Recorder::default() }];
        let was = clean(vec![a]).unwrap();
        let mut shown = hide(was.clone());
        assert_eq!((shown[0].cameras[0].password.as_str(), shown[0].cameras[1].password.as_str(), shown[0].recorders[0].password.as_str()), (MASK, "", MASK));
        assert_eq!(unhide(shown.clone(), &was), was);
        shown[0].cameras[1].password = "neuf".into();
        shown[0].cameras.push(c("c3", MASK));
        let next = unhide(shown, &was);
        assert_eq!(next[0].cameras.iter().map(|c| c.password.as_str()).collect::<Vec<_>>(), ["un", "neuf", ""]);
        // Une liste d'avant ces réglages.
        let old: Studio = serde_json::from_value(json!({ "id": "a", "number": 1, "name": "A" })).unwrap();
        assert!(old.power.auto && old.power.off.lights == "off" && old.store.records == devices::RECORDS[..5]);
    }

    #[test]
    fn a_studio_has_the_inputs_it_is_given() {
        let line = |id: &str, kind: &str| Line { id: id.into(), kind: kind.into(), name: format!(" {id} "), first: 3, last: 4 };
        let mic = |i: &str| Mic { input: i.into(), channel: 2 };
        let mut a = studio("a", 1, "Plateau");
        assert_eq!(clean(vec![a.clone()]).unwrap()[0].lines, None);
        a.cameras = vec![Camera { id: "c".into(), name: "Large".into(), ..Camera::default() }];
        a.lines = Some(vec![line("m", "audio"), line("g", "graphics")]);
        a.mics = vec![mic("m"), mic("gone"), mic("c")];
        let x = &clean(vec![a.clone()]).unwrap()[0];
        let l = x.lines.as_ref().unwrap();
        // Seul du son a des voies à choisir.
        assert_eq!(l.iter().map(|l| (l.name.as_str(), l.first, l.last)).collect::<Vec<_>>(), [("m", 3, 4), ("g", 0, 0)]);
        assert_eq!(x.mics, [mic("m"), Mic::default(), mic("c")]);
        for (id, kind) in [("c", "audio"), ("n", "tape"), ("a b", "call")] {
            let mut b = a.clone();
            b.lines = Some(vec![line(id, kind)]);
            assert!(clean(vec![b]).is_err(), "{id} {kind}");
        }
        assert_eq!(["plugin/call/1", "plugin/graphics/main", "ndi/gone"].map(|k| kind_of(k, &[])), ["call", "graphics", "other"]);
    }

    #[test]
    fn the_mixer_carries_any_source_of_the_studio() {
        let mut a = studio("a", 1, "Plateau");
        let plug = |n: u32, what: &str| json!({ "n": n, "what": what });
        a.mixer = serde_json::from_value(
            json!({ "kind": "atem", "inputs": [plug(1, "in:b-pc"), plug(2, "pc"), plug(3, "in:"), plug(4, "in:a b"), plug(5, "gone")] }),
        )
        .unwrap();
        let l = clean(vec![a.clone()]).unwrap();
        assert_eq!(l[0].mixer.inputs.iter().map(|p| p.what.as_str()).collect::<Vec<_>>(), ["in:b-pc", "pc"]);
        // L'ordinateur d'avant n'est redit qu'au studio qui l'avait.
        assert!(serde_json::to_value(&l[0]).unwrap().get("computer").is_none());
        a.computer = true;
        assert_eq!(serde_json::to_value(&clean(vec![a]).unwrap()[0]).unwrap()["computer"], json!(true));
    }

    #[test]
    fn the_first_start_has_one_studio() {
        let d = std::env::temp_dir().join(format!("strata-studios-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        let s = Studios::load(&d);
        assert!(s.fresh() && s.all() == [home()]);
        s.save(vec![studio("a", 3, "Trois")]).unwrap();
        let s = Studios::load(&d);
        assert!(!s.fresh() && s.all()[0].number == 3);
        let _ = std::fs::remove_dir_all(&d);
    }
}
