//! Le contrôle et l'API d'une appli (Réglages › une appli › Contrôle, API).
//!
//! L'appli déclare ce qu'elle sait faire dans sa fiche : ses ports (`[control] osc`, `tcp`, `tsl`), les
//! périphériques qu'elle ouvre (`[control] devices`), ses commandes et ses retours d'état
//! (`[[api.commands]]`, `[[api.vars]]`). Le Core garde les réglages (`<données>/app-control.json`) :
//! l'API allumée ou non, chaque protocole (allumé, port, adresses permises, retour OSC, clé exigée),
//! les périphériques qui lui sont donnés et ce que fait chacune de leurs touches ; et sa clé
//! (`<données>/app-keys.json`). Il les lui donne par `GET /api/apps/{id}/runtime` (`control`) et
//! le lui dit par `POST /strata/changed` : l'appli écoute ses ports elle-même et vérifie la clé.
//!
//! Son état vivant (clients connectés, périphériques ouverts, valeurs des variables) est lu chez
//! elle (`[api] state`) ; elle dit qu'il a changé par `POST /api/control/{id}/changed` (le domaine
//! `control`, poussé aux pages ouvertes).
//!
//! Les périphériques (USB HID, MIDI, GPIO) sont listés par le Core d'après `/sys` ; c'est l'appli
//! à qui un périphérique est donné qui l'ouvre (une seule appli par périphérique).
use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use strata_core::manifest::AppManifest;

use crate::{
    api::{bad, blocking, require, ApiResult},
    apps::Installed,
    auth::CurrentUser,
    guard,
    state::Shared,
};

/// Les protocoles, dans l'ordre de l'écran.
pub const PROTOCOLS: [&str; 5] = ["http", "ws", "osc", "tcp", "tsl"];

/// Les protocoles qu'elle écoute elle-même, sur un port réglé ici.
pub fn listens(p: &str) -> bool {
    matches!(p, "osc" | "tcp" | "tsl")
}

/// Les protocoles en UDP : deux ne prennent pas le même port.
fn udp(p: &str) -> bool {
    matches!(p, "osc" | "tsl")
}

/// Un protocole de l'appli.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Proto {
    pub enabled: bool,
    /// OSC, TCP, TSL : le port qu'elle écoute (0 : celui de sa fiche). HTTP, WebSocket : ceux du Core.
    pub port: u16,
    /// Adresses ou réseaux (`10.0.0.0/24`) permis ; vide : toutes.
    pub allow: Vec<String>,
    /// OSC : où envoyer les retours d'état (`10.0.0.31:12321`) ; vide : nulle part.
    pub feedback: String,
    /// HTTP, WebSocket : la clé est exigée.
    pub key: bool,
}

impl Default for Proto {
    fn default() -> Self {
        Proto { enabled: false, port: 0, allow: Vec::new(), feedback: String::new(), key: true }
    }
}

/// Ce que fait une touche : une commande de l'appli et ses paramètres.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct KeyAction {
    pub command: String,
    pub params: BTreeMap<String, String>,
}

/// Un périphérique donné à l'appli.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceConf {
    /// L'id que le Core lui donne (`midi:<carte>:<n>`, `usb:<vid>:<pid>:<série>`, `gpi:<puce>`).
    pub id: String,
    pub kind: String,
    /// Son nom au moment où il a été donné (montré quand il n'est plus branché).
    pub name: String,
    pub enabled: bool,
    /// Par numéro de touche (0 : la première).
    pub keys: BTreeMap<String, KeyAction>,
}

/// Les réglages de contrôle d'une appli.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlConf {
    /// L'API (tous ses protocoles).
    pub enabled: bool,
    pub protocols: BTreeMap<String, Proto>,
    pub devices: Vec<DeviceConf>,
}

impl Default for ControlConf {
    fn default() -> Self {
        ControlConf { enabled: true, protocols: BTreeMap::new(), devices: Vec::new() }
    }
}

/// L'appli a-t-elle un onglet Contrôle ou API ?
pub fn declared(m: &AppManifest) -> bool {
    m.control.is_some() || m.api.is_some()
}

/// Les protocoles qu'elle sert, avec leur réglage (ceux jamais réglés : HTTP et WebSocket allumés
/// avec la clé, OSC et TCP éteints, sur le port de sa fiche).
pub fn protocols(m: &AppManifest, conf: &ControlConf) -> BTreeMap<String, Proto> {
    let api = m.api.clone().unwrap_or_default();
    let ctl = m.control.clone().unwrap_or_default();
    let mut out = BTreeMap::new();
    for p in PROTOCOLS {
        let default_port = match p {
            "http" if api.http.is_some() => 0,
            "ws" if api.events.is_some() => 0,
            "osc" if ctl.osc.is_some() => ctl.osc.unwrap_or_default(),
            "tcp" if ctl.tcp.is_some() => ctl.tcp.unwrap_or_default(),
            "tsl" if ctl.tsl.is_some() => ctl.tsl.unwrap_or_default(),
            _ => continue,
        };
        let mut pr = conf.protocols.get(p).cloned().unwrap_or_else(|| Proto { enabled: matches!(p, "http" | "ws"), ..Proto::default() });
        if pr.port == 0 {
            pr.port = default_port;
        }
        out.insert(p.to_string(), pr);
    }
    out
}

// ---------- Fichiers ----------

fn conf_path(data_dir: &Path) -> PathBuf {
    data_dir.join("app-control.json")
}

fn keys_path(data_dir: &Path) -> PathBuf {
    data_dir.join("app-keys.json")
}

static EDIT: Mutex<()> = Mutex::new(());

pub fn all(data_dir: &Path) -> BTreeMap<String, ControlConf> {
    strata_core::files::read_json(&conf_path(data_dir)).unwrap_or_default()
}

pub fn get(data_dir: &Path, app: &str) -> ControlConf {
    all(data_dir).remove(app).unwrap_or_default()
}

fn save(data_dir: &Path, app: &str, conf: &ControlConf) -> Result<(), String> {
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = all(data_dir);
    map.insert(app.to_string(), conf.clone());
    strata_core::files::write_json(&conf_path(data_dir), &map, false).map_err(|e| format!("cannot save the control settings: {e}"))
}

/// Une nouvelle clé : `sk_` et 40 caractères.
fn new_key() -> String {
    format!("sk_{}", &crate::auth::new_token()[..40])
}

/// La clé de l'appli (faite à la première demande).
pub fn key_of(data_dir: &Path, app: &str) -> Result<String, String> {
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut map: BTreeMap<String, String> = strata_core::files::read_json(&keys_path(data_dir)).unwrap_or_default();
    if let Some(k) = map.get(app).filter(|k| k.starts_with("sk_")) {
        return Ok(k.clone());
    }
    let k = new_key();
    map.insert(app.to_string(), k.clone());
    strata_core::files::write_json(&keys_path(data_dir), &map, true).map_err(|e| format!("cannot save the key: {e}"))?;
    Ok(k)
}

/// Remplace la clé de l'appli.
fn renew_key(data_dir: &Path, app: &str) -> Result<String, String> {
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut map: BTreeMap<String, String> = strata_core::files::read_json(&keys_path(data_dir)).unwrap_or_default();
    let k = new_key();
    map.insert(app.to_string(), k.clone());
    strata_core::files::write_json(&keys_path(data_dir), &map, true).map_err(|e| format!("cannot save the key: {e}"))?;
    Ok(k)
}

/// La clé montrée sans être lisible : `sk_` et ses 4 derniers caractères.
fn masked(k: &str) -> String {
    format!("sk_••••••••••{}", &k[k.len().saturating_sub(4)..])
}

// ---------- Vérifications ----------

/// Une adresse (`10.0.0.31`) ou un réseau (`10.0.0.0/24`).
pub fn valid_allow(a: &str) -> bool {
    match a.split_once('/') {
        Some((ip, bits)) => ip.parse::<IpAddr>().is_ok_and(|ip| bits.parse::<u8>().is_ok_and(|b| b <= if ip.is_ipv4() { 32 } else { 128 })),
        None => a.parse::<IpAddr>().is_ok(),
    }
}

/// Une destination des retours : `hôte:port`.
pub fn valid_target(t: &str) -> bool {
    t.rsplit_once(':').is_some_and(|(h, p)| !h.is_empty() && !h.contains(char::is_whitespace) && p.parse::<u16>().is_ok_and(|p| p > 0))
}

/// Garde ce que la fiche déclare ; vérifie les ports, les adresses, les périphériques.
fn clean(s: &Shared, m: &AppManifest, b: &mut ControlConf, detected: &[Device]) -> Result<(), String> {
    let declared = protocols(m, &ControlConf::default());
    b.protocols.retain(|k, _| declared.contains_key(k));
    let others: Vec<(String, AppManifest, ControlConf)> = s
        .apps
        .list()
        .into_iter()
        .filter(|a| a.manifest.id != m.id)
        .map(|a| (a.manifest.id.clone(), a.manifest.clone(), get(&s.data_dir, &a.manifest.id)))
        .collect();
    for (k, p) in b.protocols.iter_mut() {
        let def = &declared[k];
        if !listens(k) {
            p.port = 0;
        } else if p.port == 0 {
            p.port = def.port;
        } else if p.port < 1024 {
            return Err(format!("{}: port 1024 or more", k.to_uppercase()));
        }
        if k != "osc" {
            p.feedback.clear();
        }
        p.feedback = p.feedback.trim().to_string();
        if !p.feedback.is_empty() && !valid_target(&p.feedback) {
            return Err(format!("not an address:port: {}", p.feedback));
        }
        p.allow = p.allow.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
        p.allow.dedup();
        if let Some(a) = p.allow.iter().find(|a| !valid_allow(a)) {
            return Err(format!("not an address or a network: {a}"));
        }
        // Un port pris par une autre appli (le même protocole), ou par le service d'une appli (TCP).
        if listens(k) {
            for (_, om, oc) in &others {
                let theirs = protocols(om, oc);
                if theirs.iter().any(|(ok, o)| (ok == k || (udp(ok) && udp(k))) && o.port == p.port) {
                    return Err(format!("{} {} is already used by {}", k.to_uppercase(), p.port, om.name));
                }
                if k == "tcp" && (om.port == p.port || u32::from(om.port) + 10_000 == u32::from(p.port)) {
                    return Err(format!("TCP {} is already used by {}", p.port, om.name));
                }
            }
            if k == "tcp" && (m.port == p.port || u32::from(m.port) + 10_000 == u32::from(p.port)) {
                return Err(format!("TCP {} is the port of {} itself", p.port, m.name));
            }
        }
    }
    if let (Some(o), Some(t)) = (b.protocols.get("osc"), b.protocols.get("tsl")) {
        if o.port == t.port {
            return Err(format!("UDP {}: OSC and TSL", o.port));
        }
    }
    // Les périphériques : d'une sorte qu'elle ouvre, un seul réglage chacun, à une seule appli.
    let kinds = m.control.as_ref().map(|c| c.devices.clone()).unwrap_or_default();
    b.devices.retain(|d| kinds.contains(&d.kind) && !d.id.is_empty());
    let mut seen = std::collections::HashSet::new();
    b.devices.retain(|d| seen.insert(d.id.clone()));
    let commands: Vec<String> = m.api.as_ref().map(|a| a.commands.iter().map(|c| c.id.clone()).collect()).unwrap_or_default();
    for d in b.devices.iter_mut() {
        if let Some(x) = detected.iter().find(|x| x.id == d.id) {
            d.name = x.name.clone();
        }
        d.keys.retain(|k, a| k.parse::<u32>().is_ok() && commands.contains(&a.command));
        if d.enabled {
            if let Some((_, om, _)) = others.iter().find(|(_, _, oc)| oc.devices.iter().any(|o| o.enabled && o.id == d.id)) {
                return Err(format!("{} is already given to {}", d.name, om.name));
            }
        }
    }
    Ok(())
}

// ---------- Les périphériques du serveur ----------

/// Un périphérique vu par le Core.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub kind: String,
    pub name: String,
    /// Comment il est branché (« USB », « MIDI · USB », « GPIO · 8 entrées »).
    pub conn: String,
    /// Ses touches ou entrées, quand le Core les connaît (GPIO : ses lignes, MIDI : 128 notes).
    pub keys: u32,
    /// Son fichier (`/dev/snd/midiC1D0`), que l'appli ouvre.
    pub path: String,
}

fn read(p: PathBuf) -> String {
    std::fs::read_to_string(p).map(|t| t.trim().to_string()).unwrap_or_default()
}

/// Un morceau d'id : minuscules, chiffres, tirets.
fn slug(s: &str) -> String {
    let s: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    s.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-")
}

/// Les périphériques USB HID, MIDI et GPIO de la machine, d'après `root` (`/` : la machine).
/// Les périphériques de cette machine (`STRATA_SYS_ROOT` : une autre racine pour `/sys` et
/// `/proc`, pour essayer sans matériel).
pub fn detect_here() -> Vec<Device> {
    let root = std::env::var_os("STRATA_SYS_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    detect(&root)
}

pub fn detect(root: &Path) -> Vec<Device> {
    let mut out = Vec::new();
    let sorted = |dir: PathBuf| -> Vec<(String, PathBuf)> {
        let mut v: Vec<(String, PathBuf)> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().to_string(), e.path())).collect();
        v.sort();
        v
    };
    // USB HID : /sys/class/hidraw/hidrawN/device/uevent (HID_ID=0003:VID:PID, HID_NAME, HID_UNIQ).
    for (name, p) in sorted(root.join("sys/class/hidraw")) {
        let ev = read(p.join("device/uevent"));
        let field = |k: &str| ev.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string())).unwrap_or_default();
        let hid = field("HID_ID=");
        let mut parts = hid.split(':');
        let (Some(bus), Some(vid), Some(pid)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if bus != "0003" {
            continue;
        }
        let (vid, pid) = (vid.trim_start_matches('0').to_lowercase(), pid.trim_start_matches('0').to_lowercase());
        let uniq = field("HID_UNIQ=");
        let at = if uniq.is_empty() { slug(&field("HID_PHYS=")) } else { slug(&uniq) };
        let label = field("HID_NAME=");
        out.push(Device {
            id: format!("usb:{vid}:{pid}:{at}"),
            kind: "usb".into(),
            name: if label.is_empty() { format!("USB {vid}:{pid}") } else { label },
            conn: "USB".into(),
            keys: 0,
            path: format!("/dev/{name}"),
        });
    }
    // MIDI : /sys/class/sound/midiCxDy, la carte dans /proc/asound/cards.
    let cards = read(root.join("proc/asound/cards"));
    for (name, _) in sorted(root.join("sys/class/sound")) {
        let Some(rest) = name.strip_prefix("midiC") else { continue };
        let Some((card, dev)) = rest.split_once('D') else { continue };
        let short = read(root.join(format!("sys/class/sound/card{card}/id")));
        // «  1 [Mini           ]: USB-Audio - X-TOUCH MINI »
        let long = cards
            .lines()
            .find(|l| l.split_whitespace().next() == Some(card) && l.contains('['))
            .and_then(|l| l.split_once(" - ").map(|(_, n)| n.trim().to_string()))
            .unwrap_or_default();
        let label = if !long.is_empty() {
            long
        } else if !short.is_empty() {
            short.clone()
        } else {
            format!("MIDI {card}")
        };
        let usb = cards.lines().any(|l| l.split_whitespace().next() == Some(card) && l.contains("USB"));
        out.push(Device {
            id: format!("midi:{}:{dev}", if short.is_empty() { card.to_string() } else { slug(&short) }),
            kind: "midi".into(),
            name: if dev == "0" { label } else { format!("{label} {}", dev.parse::<u32>().unwrap_or(0) + 1) },
            conn: if usb { "MIDI · USB".into() } else { "MIDI".into() },
            keys: 128,
            path: format!("/dev/snd/{name}"),
        });
    }
    // GPIO : /sys/bus/gpio/devices/gpiochipN (son nom et ses lignes dans /sys/class/gpio, s'il y est).
    for (name, p) in sorted(root.join("sys/bus/gpio/devices")) {
        if !name.starts_with("gpiochip") {
            continue;
        }
        let label = [read(p.join("label")), read(root.join(format!("sys/class/gpio/{name}/label")))]
            .into_iter()
            .find(|l| !l.is_empty())
            .unwrap_or_else(|| name.clone());
        let lines =
            [read(p.join("ngpio")), read(root.join(format!("sys/class/gpio/{name}/ngpio")))].into_iter().find_map(|n| n.parse::<u32>().ok()).unwrap_or(0);
        out.push(Device {
            id: format!("gpi:{}", slug(&label)),
            kind: "gpi".into(),
            name: label,
            conn: if lines > 0 { format!("GPIO · {lines}") } else { "GPIO".into() },
            keys: lines,
            path: format!("/dev/{name}"),
        });
    }
    out
}

// ---------- Ce que voit l'appli ----------

/// `control` de `runtime` : l'API (et sa clé), chaque protocole, les périphériques donnés.
pub fn runtime(s: &Shared, m: &AppManifest) -> Option<Value> {
    if !declared(m) {
        return None;
    }
    let conf = get(&s.data_dir, &m.id);
    let detected = detect_here();
    let devices: Vec<Value> = conf
        .devices
        .iter()
        .filter(|d| d.enabled)
        .map(|d| {
            let path = detected.iter().find(|x| x.id == d.id).map(|x| x.path.clone());
            json!({ "id": d.id, "kind": d.kind, "name": d.name, "path": path, "keys": d.keys })
        })
        .collect();
    Some(json!({
        "enabled": conf.enabled,
        "key": key_of(&s.data_dir, &m.id).unwrap_or_default(),
        "protocols": protocols(m, &conf),
        "devices": devices,
    }))
}

/// L'état vivant de l'appli (`[api] state`) ; rien si elle ne répond pas.
fn live(a: &Installed) -> Option<Value> {
    let path = a.manifest.api.as_ref()?.state.clone()?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(1500))).http_status_as_error(false).build().into();
    let mut res = agent.get(&format!("http://127.0.0.1:{}{path}", a.manifest.port)).call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    res.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object)
}

/// Ce que montrent les onglets Contrôle et API.
fn view(s: &Shared, a: &Installed) -> Result<Value, String> {
    let m = &a.manifest;
    let conf = get(&s.data_dir, &m.id);
    let kinds = m.control.as_ref().map(|c| c.devices.clone()).unwrap_or_default();
    let detected: Vec<Device> = detect_here().into_iter().filter(|d| kinds.contains(&d.kind)).collect();
    // Qui tient chaque périphérique (une autre appli).
    let held: BTreeMap<String, String> = s
        .apps
        .list()
        .into_iter()
        .filter(|o| o.manifest.id != m.id)
        .flat_map(|o| get(&s.data_dir, &o.manifest.id).devices.into_iter().filter(|d| d.enabled).map(move |d| (d.id, o.manifest.name.clone())))
        .collect();
    let key = key_of(&s.data_dir, &m.id)?;
    let running = a.manifest.run.is_none() || s.supervisor.running().contains(&m.id);
    Ok(json!({
        "api": m.api,
        "control": m.control,
        "enabled": conf.enabled,
        "protocols": protocols(m, &conf),
        "devices": conf.devices,
        "detected": detected.iter().map(|d| { let mut v = json!(d); v["heldBy"] = json!(held.get(&d.id)); v }).collect::<Vec<_>>(),
        "key": masked(&key),
        "live": if a.active && running { live(a) } else { None },
    }))
}

// ---------- API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/control/{id}", routing::get(get_view).put(put_conf))
        .route("/api/control/{id}/key", routing::get(get_key).post(post_key))
        .route("/api/control/{id}/changed", routing::post(changed))
}

fn app_of(s: &Shared, id: &str) -> ApiResult<Installed> {
    s.apps.get(id).filter(|a| declared(&a.manifest)).ok_or((StatusCode::NOT_FOUND, "no such app".into()))
}

async fn get_view(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || view(&s2, &a)).await?.map_err(bad)?))
}

async fn put_conf(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    Json(mut b): Json<ControlConf>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    let who = me.username.clone();
    let out = blocking(move || -> Result<Value, String> {
        clean(&s2, &a.manifest, &mut b, &detect_here())?;
        save(&s2.data_dir, &a.manifest.id, &b)?;
        tracing::info!("{} : réglages de contrôle changés par {who}", a.manifest.id);
        view(&s2, &a)
    })
    .await?
    .map_err(bad)?;
    crate::appconf::notify(&s, &id);
    Ok(Json(out))
}

/// La clé en entier (pour la copier).
async fn get_key(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    let k = blocking(move || key_of(&s2.data_dir, &a.manifest.id)).await?.map_err(bad)?;
    Ok(Json(json!({ "key": k })))
}

/// Une nouvelle clé : l'ancienne ne vaut plus.
async fn post_key(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    let k = blocking(move || renew_key(&s2.data_dir, &a.manifest.id)).await?.map_err(bad)?;
    tracing::info!("{id} : nouvelle clé d'API faite par {}", me.username);
    crate::appconf::notify(&s, &id);
    Ok(Json(json!({ "key": k })))
}

/// L'appli dit que son état vivant a changé (depuis la machine) : les pages ouvertes le relisent
/// (le domaine `control` augmente avec cette écriture).
async fn changed(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<StatusCode> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    app_of(&s, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(extra: &str) -> AppManifest {
        AppManifest::parse(&format!("id = \"gx\"\nname = \"Gx\"\nversion = \"0.1.0\"\nport = 8103\n[requires]\ncore = \">=0.1\"\n{extra}"), "t").unwrap()
    }

    #[test]
    fn protocols_follow_the_manifest() {
        let m = manifest("[control]\nosc = 9000\ntcp = 9001\n[api]\nhttp = \"/api/v1\"\n");
        let p = protocols(&m, &ControlConf::default());
        assert_eq!(p.keys().collect::<Vec<_>>(), ["http", "osc", "tcp"]);
        // Un port de tally TSL : montré comme les autres ports, éteint au début.
        let t = protocols(&manifest("[control]\ntsl = 9002\n"), &ControlConf::default());
        assert_eq!(t.keys().collect::<Vec<_>>(), ["tsl"]);
        assert_eq!((t["tsl"].port, t["tsl"].enabled), (9002, false));
        assert!(listens("tsl") && listens("osc") && !listens("http"));
        assert!(p["http"].enabled && p["http"].key);
        assert!(!p["osc"].enabled);
        assert_eq!((p["osc"].port, p["tcp"].port), (9000, 9001));
        let mut c = ControlConf::default();
        c.protocols.insert("osc".into(), Proto { enabled: true, port: 8000, ..Proto::default() });
        assert_eq!(protocols(&m, &c)["osc"].port, 8000);
        assert!(protocols(&manifest(""), &c).is_empty());
        assert!(!declared(&manifest("")));
    }

    #[test]
    fn addresses() {
        assert!(valid_allow("10.0.0.31") && valid_allow("10.0.0.0/24") && valid_allow("fd00::/8"));
        assert!(!valid_allow("10.0.0.0/33") && !valid_allow("ten") && !valid_allow(""));
        assert!(valid_target("10.0.0.31:12321") && valid_target("regie-a.local:9000"));
        assert!(!valid_target("10.0.0.31") && !valid_target(":9000") && !valid_target("a b:1"));
        assert_eq!(masked("sk_0123456789abcdef3f9a"), "sk_••••••••••3f9a");
        assert!(new_key().starts_with("sk_") && new_key().len() == 43);
    }

    #[test]
    fn detects_devices() {
        let root = std::env::temp_dir().join(format!("strata-ctl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let w = |p: &str, t: &str| {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        };
        w("sys/class/hidraw/hidraw2/device/uevent", "DRIVER=hid-generic\nHID_ID=0003:00000FD9:0000006C\nHID_NAME=Pad XL\nHID_UNIQ=CL12K\n");
        w("sys/class/hidraw/hidraw3/device/uevent", "HID_ID=0005:0000046D:0000B023\nHID_NAME=Bluetooth mouse\n");
        w("sys/class/sound/card1/id", "Mini");
        std::fs::create_dir_all(root.join("sys/class/sound/midiC1D0")).unwrap();
        w("proc/asound/cards", " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n 1 [Mini           ]: USB-Audio - Mini Fader\n                      Maker Mini at usb-0000:00:14.0-2\n");
        w("sys/bus/gpio/devices/gpiochip0/ngpio", "8");
        w("sys/class/gpio/gpiochip0/label", "gpi-card");
        let d = detect(&root);
        assert_eq!(d.len(), 3, "{d:?}");
        assert_eq!((d[0].id.as_str(), d[0].name.as_str(), d[0].path.as_str()), ("usb:fd9:6c:cl12k", "Pad XL", "/dev/hidraw2"));
        assert_eq!((d[1].id.as_str(), d[1].name.as_str(), d[1].conn.as_str(), d[1].keys), ("midi:mini:0", "Mini Fader", "MIDI · USB", 128));
        assert_eq!((d[2].id.as_str(), d[2].name.as_str(), d[2].keys, d[2].path.as_str()), ("gpi:gpi-card", "gpi-card", 8, "/dev/gpiochip0"));
        assert!(detect(&root.join("nothing")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
