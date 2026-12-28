//! Le journal des actions (Santé › Journal › Actions) : qui a fait quoi, d'où, quand, et pour un
//! réglage ce qu'il valait avant et après.
//!
//! Tout se fait ici, d'un seul endroit : la couche `track` voit passer chaque écriture de l'API
//! faite par une personne connectée ; avant de la laisser passer, elle lit le document JSON que
//! l'adresse change (`users.json`, `hardware.json`… voir `FILES`), le relit après, et garde la
//! différence, valeur par valeur. Les secrets (mots de passe, clés, jetons, adresses qui en portent)
//! ne sont jamais gardés : « *** ». Les connexions (réussies ou non) et les déconnexions sont notées
//! par `auth`, `sso` et `cluster` ; la purge par `health`.
//!
//! Gardé dans `<données>/health/actions-<jour>.jsonl` : un an au plus, 100 Mo au plus (les plus
//! anciens jours partent d'abord). Chaque action augmente la révision `actions` : la page suit.
use axum::{
    extract::{ConnectInfo, Query, Request, State},
    http::{header, HeaderMap, Method},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    fs,
    io::Write as _,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use crate::{
    api::{blocking, require, ApiResult},
    auth::{token_from, CurrentUser, User},
    logs::now_ms,
    state::{AppState, Shared},
};

/// Jours gardés.
pub const KEEP_DAYS: i64 = 366;
/// Taille gardée au plus (tous les jours ensemble).
const MAX_BYTES: u64 = 100 * 1024 * 1024;
/// Au plus ce nombre de valeurs changées par action (les suivantes : comptées).
const MAX_CHANGES: usize = 30;
const DAY_MS: i64 = 86_400_000;
pub const MASKED: &str = "***";

/// Une valeur changée : où dans le document, avant, après (absente : n'existait pas).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Change {
    pub what: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// Une action.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    /// ms depuis 1970.
    pub at: i64,
    /// Le compte (vide : inconnu, une connexion ratée).
    pub user: String,
    /// Son nom affiché (ou le nom tapé).
    pub name: String,
    pub ip: String,
    /// La page d'où l'action est partie (`/reglages/applis/air`).
    pub page: String,
    /// La partie du Core (`users`, `hardware`…, `auth`, `health`).
    pub domain: String,
    /// Ce qui a été fait, en quelques mots (anglais, traduit par l'interface).
    pub action: String,
    /// Sur quoi (un nom).
    pub object: String,
    pub changes: Vec<Change>,
    /// Une précision (la purge : le nombre de jours, ou `all`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Les valeurs changées au-delà de `MAX_CHANGES`.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

// ---------- Les secrets ----------

/// Un nom de champ qui porte un secret.
pub fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    ["password", "passwd", "passphrase", "secret", "token", "apikey", "api_key", "key", "pass", "hash", "webhook", "community", "pem", "cookie"]
        .iter()
        .any(|s| k == *s || k.ends_with(s))
}

/// Une valeur qui porte un secret : une adresse avec un mot de passe, ou une clé dans ses paramètres.
pub fn secret_value(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    if let Some((_, rest)) = l.split_once("://") {
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        if auth.contains('@') {
            return true;
        }
    }
    ["passphrase=", "password=", "pass=", "key=", "token=", "secret=", "streamid=", "sig="].iter().any(|p| l.contains(p)) || l.starts_with("-----begin")
}

// ---------- La différence ----------

/// Le nom d'un objet d'une liste : son nom, sinon son identifiant.
fn label(v: &Value, names: &HashMap<String, String>) -> Option<String> {
    let o = v.as_object()?;
    for k in ["name", "label", "displayName", "username", "title"] {
        if let Some(s) = o.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
    }
    let id = o.get("id").and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|n| n.to_string())))?;
    Some(names.get(&id).cloned().unwrap_or(id))
}

/// L'identité d'un objet d'une liste (pour retrouver le même avant et après).
fn identity(v: &Value) -> Option<String> {
    let o = v.as_object()?;
    for k in ["id", "name", "username", "key"] {
        if let Some(x) = o.get(k) {
            if let Some(s) = x.as_str() {
                return Some(format!("{k}:{s}"));
            }
            if let Some(n) = x.as_i64() {
                return Some(format!("{k}:{n}"));
            }
        }
    }
    None
}

/// Une valeur montrée : un texte court (les longs coupés), un nombre, oui/non ; une liste de
/// valeurs simples en une ligne ; un objet par son nom.
fn shown(v: &Value, masked: bool, names: &HashMap<String, String>) -> Value {
    if masked && !v.is_null() {
        return json!(MASKED);
    }
    match v {
        Value::String(s) if secret_value(s) => json!(MASKED),
        Value::String(s) => {
            let s = names.get(s).cloned().unwrap_or_else(|| s.clone());
            if s.chars().count() > 120 {
                json!(format!("{}…", s.chars().take(119).collect::<String>()))
            } else {
                json!(s)
            }
        }
        Value::Array(a) if a.iter().all(|x| !x.is_object() && !x.is_array()) => {
            let parts: Vec<String> = a.iter().map(|x| shown(x, false, names)).map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect();
            shown(&json!(parts.join(", ")), false, names)
        }
        Value::Array(a) => json!(format!("{} ×", a.len())),
        Value::Object(_) => label(v, names).map(Value::String).unwrap_or_else(|| json!("…")),
        _ => v.clone(),
    }
}

/// Les noms à mettre à la place des identifiants (groupes, comptes, applis).
pub fn names_of(s: &AppState) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for g in s.groups.list() {
        m.insert(g.id, g.name);
    }
    for u in s.auth.users() {
        let n = u.name().to_string();
        m.insert(u.id, n);
    }
    for a in s.apps.list() {
        m.insert(a.manifest.id, a.manifest.name);
    }
    m
}

/// Les valeurs qui diffèrent entre deux documents JSON (`None` : le document n'existait pas).
pub fn diff(before: Option<&Value>, after: Option<&Value>, names: &HashMap<String, String>) -> Vec<Change> {
    let mut out = Vec::new();
    walk(&mut Vec::new(), before, after, false, names, &mut out);
    // Un document enregistré pour la première fois : ses valeurs vides ne disent rien.
    if before.is_none() {
        out.retain(|c| !matches!(&c.after, Some(Value::String(s)) if s.is_empty()) && !matches!(c.after, Some(Value::Bool(false)) | Some(Value::Null)));
    }
    out
}

/// Une valeur « présente » (un objet ajouté ou retiré d'une liste).
fn presence_change(c: &Change) -> bool {
    c.before.as_ref().is_some_and(|v| v == "present") || c.after.as_ref().is_some_and(|v| v == "present")
}

fn walk(path: &mut Vec<String>, a: Option<&Value>, b: Option<&Value>, masked: bool, names: &HashMap<String, String>, out: &mut Vec<Change>) {
    if out.len() > MAX_CHANGES * 4 {
        return;
    }
    let seg = |k: &str| names.get(k).cloned().unwrap_or_else(|| k.to_string());
    match (a, b) {
        (Some(Value::Object(x)), Some(Value::Object(y))) => {
            let keys: Vec<&String> = x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))).collect();
            for k in keys {
                path.push(seg(k));
                walk(path, x.get(k), y.get(k), masked || secret_key(k), names, out);
                path.pop();
            }
        }
        (None, Some(Value::Object(y))) if path.is_empty() => {
            // Un document qui n'existait pas : chaque valeur.
            walk(path, Some(&Value::Object(Map::new())), Some(&Value::Object(y.clone())), masked, names, out);
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) if x != y => {
            let simple = x.iter().chain(y).all(|v| !v.is_object() && !v.is_array());
            let ids: Option<Vec<String>> = x.iter().chain(y).map(identity).collect();
            if simple {
                out.push(Change {
                    what: path.clone(),
                    before: Some(shown(&Value::Array(x.clone()), masked, names)),
                    after: Some(shown(&Value::Array(y.clone()), masked, names)),
                });
            } else if ids.is_some() {
                // Des objets avec une identité : retrouvés par elle.
                for v in x {
                    let same = y.iter().find(|w| identity(w) == identity(v));
                    path.push(label(v, names).unwrap_or_default());
                    match same {
                        Some(w) => walk(path, Some(v), Some(w), masked, names, out),
                        None => out.push(Change { what: path.clone(), before: Some(json!("present")), after: None }),
                    }
                    path.pop();
                }
                for w in y.iter().filter(|w| !x.iter().any(|v| identity(v) == identity(w))) {
                    path.push(label(w, names).unwrap_or_default());
                    out.push(Change { what: path.clone(), before: None, after: Some(json!("present")) });
                    path.pop();
                }
            } else {
                for i in 0..x.len().max(y.len()) {
                    let l = x.get(i).or(y.get(i)).and_then(|v| label(v, names)).unwrap_or_else(|| format!("#{}", i + 1));
                    path.push(l);
                    walk(path, x.get(i), y.get(i), masked, names, out);
                    path.pop();
                }
            }
        }
        (Some(x), Some(y)) if x == y => {}
        (None, None) => {}
        (Some(Value::Object(_)), None) | (Some(Value::Array(_)), None) if !masked => {
            out.push(Change { what: path.clone(), before: Some(shown(a.unwrap_or(&Value::Null), false, names)), after: None });
        }
        (x, y) => {
            let (x, y) = (x.filter(|v| !v.is_null()), y.filter(|v| !v.is_null()));
            if x.is_none() && y.is_none() {
                return;
            }
            let (sx, sy) = (x.map(|v| shown(v, masked, names)), y.map(|v| shown(v, masked, names)));
            // Un secret changé se dit (*** → ***), sans rien montrer.
            out.push(Change { what: path.clone(), before: sx, after: sy });
        }
    }
}

// ---------- Les fichiers par jour ----------

fn day_of(ms: i64) -> String {
    crate::health::day_of(ms)
}

/// Les fichiers `<préfixe><jour>.jsonl` d'un dossier : (jour, chemin), le plus récent d'abord.
pub fn day_files(dir: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            Some((n.strip_prefix(prefix)?.strip_suffix(".jsonl")?.to_string(), e.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
}

/// Retire les lignes d'avant `cutoff` (ms ; `None` : toutes) des fichiers par jour.
pub fn purge_days(dir: &Path, prefix: &str, cutoff: Option<i64>) -> std::io::Result<()> {
    let first = cutoff.map(day_of);
    for (day, path) in day_files(dir, prefix) {
        match (&first, cutoff) {
            (Some(f), Some(c)) if day == *f => {
                // Le jour de la limite : ses lignes d'avant seulement.
                let text = fs::read_to_string(&path)?;
                let kept: String = text
                    .lines()
                    .filter(|l| serde_json::from_str::<Value>(l).ok().and_then(|v| v.get("at").and_then(Value::as_i64)).is_none_or(|at| at >= c))
                    .map(|l| format!("{l}\n"))
                    .collect();
                strata_core::files::write_atomic(&path, kept.as_bytes(), false)?;
            }
            (Some(f), _) if day > *f => {}
            _ => fs::remove_file(&path)?,
        }
    }
    Ok(())
}

fn dir_of(s: &AppState) -> PathBuf {
    s.data_dir.join("health")
}

/// Ajoute une action, puis garde la limite (un an, 100 Mo).
pub fn append(dir: &Path, e: &Entry) {
    let _ = fs::create_dir_all(dir);
    let Ok(line) = serde_json::to_string(e) else { return };
    match fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("actions-{}.jsonl", day_of(e.at)))) {
        Ok(mut f) => {
            let _ = writeln!(f, "{line}");
        }
        Err(err) => {
            tracing::warn!("impossible de garder une action : {err}");
            return;
        }
    }
    let old = day_of(e.at - KEEP_DAYS * DAY_MS);
    let mut total = 0;
    for (day, path) in day_files(dir, "actions-") {
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        total += size;
        if day < old || (total > MAX_BYTES && day != day_of(e.at)) {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Note une action (et la page Actions suit).
pub fn record(s: &AppState, mut e: Entry) {
    if e.at == 0 {
        e.at = now_ms();
    }
    if e.changes.len() > MAX_CHANGES {
        e.more = e.changes.len() - MAX_CHANGES;
        e.changes.truncate(MAX_CHANGES);
    }
    append(&dir_of(s), &e);
    s.revs.bump("actions");
}

/// Une connexion, une déconnexion, une connexion refusée.
pub fn sign(s: &AppState, user: Option<&User>, typed: &str, ip: &str, action: &str, object: &str) {
    record(
        s,
        Entry {
            user: user.map(|u| u.id.clone()).unwrap_or_default(),
            name: user.map(|u| u.name().to_string()).unwrap_or_else(|| typed.chars().filter(|c| !c.is_control()).take(64).collect()),
            ip: ip.into(),
            domain: "auth".into(),
            action: action.into(),
            object: object.into(),
            ..Entry::default()
        },
    );
}

/// Les actions les plus récentes d'abord, avant `before`.
pub fn read(dir: &Path, before: Option<i64>, keep: impl Fn(&Entry) -> bool, limit: usize) -> Vec<Entry> {
    let mut out = Vec::new();
    for (_, path) in day_files(dir, "actions-") {
        let Ok(text) = fs::read_to_string(path) else { continue };
        let mut v: Vec<Entry> =
            text.lines().filter_map(|l| serde_json::from_str::<Entry>(l).ok()).filter(|e| before.is_none_or(|b| e.at < b) && keep(e)).collect();
        v.reverse();
        out.extend(v);
        if out.len() >= limit {
            out.truncate(limit);
            break;
        }
    }
    out
}

// ---------- La couche sur les écritures ----------

/// Les documents qu'une adresse change (le premier début d'adresse qui va).
const FILES: &[(&str, &[&str])] = &[
    ("/api/users", &["users.json"]),
    ("/api/groups", &["groups.json"]),
    ("/api/sso", &["config.json"]),
    ("/api/stations", &["stations.json"]),
    ("/api/station", &["stations.json"]),
    ("/api/studios", &["studios.json", "stations.json"]),
    ("/api/gates", &["gates.json"]),
    ("/api/cluster/rooms", &["stations.json"]),
    ("/api/cluster", &["cluster.json"]),
    ("/api/apps", &["apps.json", "app-config.json"]),
    ("/api/control", &["app-control.json"]),
    ("/api/guard", &["guard.json"]),
    ("/api/hardware", &["hardware.json", "nmos.json", "gpus.json"]),
    ("/api/flows/delete", &["hardware.json", "streams.json", "patterns.json", "source-meta.json", "dest-channels.json", "dest-pins.json"]),
    ("/api/sources", &["source-meta.json"]),
    ("/api/features", &["features.json"]),
    ("/api/server", &["config.json"]),
    ("/api/https", &["config.json"]),
    ("/api/updates", &["config.json"]),
    ("/api/health/alerts", &["alerts.json"]),
    ("/api/health/snmp", &["snmp.json"]),
    ("/api/mos", &["mos.json"]),
    ("/api/profiles", &["profiles.json"]),
    ("/api/storage", &["storage.json"]),
    ("/api/backups", &["backup-copy.json"]),
    ("/api/streams", &["streams.json"]),
    ("/api/patterns", &["patterns.json"]),
];

#[cfg(test)]
pub(crate) fn all_files() -> impl Iterator<Item = &'static str> {
    FILES.iter().flat_map(|(_, f)| f.iter().copied())
}

fn under(path: &str, p: &str) -> bool {
    path == p || path.strip_prefix(p).is_some_and(|r| r.starts_with('/'))
}

fn files_of(path: &str) -> &'static [&'static str] {
    FILES.iter().find(|(p, _)| under(path, p)).map(|(_, f)| *f).unwrap_or(&[])
}

/// Les écritures qui ne sont pas des actions de quelqu'un : celles des applis et des serveurs entre
/// eux, la présence, ce qui ne change rien, et ce qui est noté ailleurs (connexion, purge).
fn not_an_action(path: &str) -> bool {
    crate::revs::changes_nothing(path)
        || [
            "/api/auth",
            "/api/presence",
            "/api/me/prefs",
            "/api/me/changes",
            "/api/health/seen",
            "/api/health/purge",
            "/api/health/alerts/app",
            "/api/cluster/beat",
            "/api/cluster/access",
            "/api/cluster/enrol",
            "/api/cluster/login",
            "/api/apps/jobs/dismiss",
            "/api/updates/check",
            "/api/mos/stat",
            "/api/mos/ncs",
        ]
        .iter()
        .any(|p| under(path, p))
        // Une appli qui dit que son état a changé.
        || (path.starts_with("/api/control/") && path.ends_with("/changed"))
}

/// Ce que fait une adresse, quand ce n'est pas seulement créer, changer ou supprimer.
const VERBS: &[(&str, &str, &str)] = &[
    ("POST", "/api/server/restart", "Restarted the Core"),
    ("POST", "/api/apps/*/restart", "Restarted"),
    ("POST", "/api/apps/install", "Installed a plugin"),
    ("POST", "/api/apps/upload", "Installed a plugin"),
    ("POST", "/api/apps/*/update", "Updated"),
    ("DELETE", "/api/apps/*", "Uninstalled"),
    ("POST", "/api/apps/*/destinations/*/start", "Started"),
    ("POST", "/api/apps/*/destinations/*/stop", "Stopped"),
    ("POST", "/api/control/*/key", "Made a new API key"),
    ("POST", "/api/updates/core", "Updated the Core"),
    ("POST", "/api/updates/core/upload", "Updated the Core"),
    ("POST", "/api/backups", "Made a backup"),
    ("POST", "/api/backups/upload", "Added a backup"),
    ("POST", "/api/backups/copy", "Copied the backups"),
    ("POST", "/api/backups/*/restore", "Restored a backup"),
    ("POST", "/api/users/*/password", "Changed the password"),
    ("POST", "/api/disks/extend", "Extended a disk"),
    ("POST", "/api/hardware/clock/apply", "Applied the clock settings"),
    ("POST", "/api/hardware/ip/confirm", "Confirmed the network settings"),
    ("POST", "/api/hardware/ip/revert", "Went back to the previous network settings"),
    ("POST", "/api/cluster/invite", "Invited a server"),
    ("POST", "/api/cluster/join", "Joined a cockpit"),
    ("POST", "/api/cluster/leave", "Left the cockpit"),
    ("POST", "/api/cluster/detach", "Detached the server"),
    ("POST", "/api/https/import", "Imported a certificate"),
    ("POST", "/api/features/*/license", "Added a license"),
    ("DELETE", "/api/features/*/license", "Removed a license"),
];

fn matches(pattern: &str, path: &str) -> bool {
    let (p, a): (Vec<&str>, Vec<&str>) = (pattern.split('/').collect(), path.split('/').collect());
    p.len() == a.len() && p.iter().zip(&a).all(|(x, y)| *x == "*" || x == y)
}

/// Ce qui a été fait, d'après la méthode et l'adresse.
pub fn verb(method: &Method, path: &str) -> &'static str {
    if let Some((_, _, v)) = VERBS.iter().find(|(m, p, _)| *m == method.as_str() && matches(p, path)) {
        return v;
    }
    let depth = path.trim_end_matches('/').split('/').count();
    match *method {
        Method::DELETE => "Deleted",
        // `/api/users` : une collection.
        Method::POST if depth == 3 => "Created",
        _ => "Changed",
    }
}

/// Un nom pour l'identifiant `id` : cherché dans les documents (un objet dont c'est l'`id`).
fn find_name(docs: &[Option<Value>], id: &str, names: &HashMap<String, String>) -> Option<String> {
    fn look(v: &Value, id: &str, names: &HashMap<String, String>) -> Option<String> {
        match v {
            Value::Object(o) => {
                if o.get("id").and_then(Value::as_str) == Some(id) {
                    return label(v, names);
                }
                o.values().find_map(|x| look(x, id, names))
            }
            Value::Array(a) => a.iter().find_map(|x| look(x, id, names)),
            _ => None,
        }
    }
    names.get(id).cloned().or_else(|| docs.iter().flatten().find_map(|d| look(d, id, names)))
}

/// Sur quoi porte l'action : les identifiants de l'adresse, par leur nom.
fn object_of(path: &str, docs: &[Option<Value>], names: &HashMap<String, String>) -> String {
    let segs: Vec<&str> = path.trim_start_matches("/api/").split('/').collect();
    let mut out: Vec<String> = Vec::new();
    for (i, seg) in segs.iter().enumerate().skip(1) {
        let seg = urlencoding_decode(seg);
        if let Some(n) = find_name(docs, &seg, names) {
            out.push(n);
        } else if matches!((segs[0], i), ("backups", 1) | ("features", 1) | ("updates", 1))
            && !["copy", "upload", "check", "settings", "core"].contains(&seg.as_str())
        {
            out.push(seg);
        }
    }
    out.join(" › ")
}

fn urlencoding_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(n) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// La page d'où part la requête (`Referer` du même serveur), sans ses paramètres.
pub fn page_of(headers: &HeaderMap) -> String {
    let Some(r) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) else { return String::new() };
    let Some((_, rest)) = r.split_once("://") else { return String::new() };
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    if crate::auth::host(headers).is_some_and(|h| !h.eq_ignore_ascii_case(host)) {
        return String::new();
    }
    format!("/{}", path.split(['?', '#']).next().unwrap_or("")).chars().take(200).collect()
}

/// Ce que l'action change : les documents, ou les réglages propres d'une appli (qu'elle tient).
fn snapshot(s: &Shared, path: &str, who: &crate::access::Who) -> Vec<Option<Value>> {
    let segs: Vec<&str> = path.split('/').collect();
    if let ["", "api", "apps", id, "settings"] = segs.as_slice() {
        return vec![crate::appconf::read_settings(s, id, who).ok()];
    }
    files_of(path).iter().map(|f| fs::read_to_string(s.data_dir.join(f)).ok().and_then(|t| serde_json::from_str(&t).ok())).collect()
}

/// Note chaque écriture réussie d'une personne connectée, avec ce qu'elle a changé.
pub async fn track(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    if matches!(method, Method::GET | Method::HEAD | Method::OPTIONS) || !path.starts_with("/api/") || not_an_action(&path) {
        return next.run(req).await;
    }
    let Some(user) = token_from(req.headers()).and_then(|t| s.auth.user_for_token(&t)).filter(|u| !u.disabled) else {
        return next.run(req).await;
    };
    let headers = req.headers().clone();
    let ip = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| crate::guard::client_ip(c.0, &headers).to_string()).unwrap_or_default();
    let who = crate::access::Who::of(&s, &user);
    let (s2, p2, w2) = (s.clone(), path.clone(), who.clone());
    let before = tokio::task::spawn_blocking(move || {
        let names = names_of(&s2);
        let docs = snapshot(&s2, &p2, &w2);
        let object = object_of(&p2, &docs, &names);
        (docs, object, names)
    })
    .await;
    let res = next.run(req).await;
    if !res.status().is_success() {
        return res;
    }
    let Ok((docs, object, names)) = before else { return res };
    let s2 = s.clone();
    tokio::task::spawn_blocking(move || {
        let after = snapshot(&s2, &path, &who);
        let mut changes = Vec::new();
        for (b, a) in docs.iter().zip(&after) {
            changes.extend(diff(b.as_ref(), a.as_ref(), &names));
        }
        // Un objet créé ou supprimé : son nom dit sur quoi ; la ligne « ajouté » ou « retiré » de
        // ce même objet n'apprend rien de plus.
        let mut object = object;
        if object.is_empty() {
            if let [c] = changes.as_slice() {
                if presence_change(c) {
                    object = c.what.last().cloned().unwrap_or_default();
                }
            }
        }
        if !object.is_empty() {
            changes.retain(|c| !(presence_change(c) && c.what.last() == Some(&object)));
        }
        record(
            &s2,
            Entry {
                at: now_ms(),
                user: user.id.clone(),
                name: user.name().to_string(),
                ip,
                page: page_of(&headers),
                domain: crate::revs::domain_of(&path)
                    .map(String::from)
                    .unwrap_or_else(|| path.trim_start_matches("/api/").split('/').next().unwrap_or("").to_string()),
                action: verb(&method, &path).into(),
                object,
                changes,
                ..Entry::default()
            },
        );
    });
    res
}

// ---------- Les routes ----------

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    before: Option<i64>,
    #[serde(default)]
    limit: Option<usize>,
}

fn text_of(e: &Entry) -> String {
    let mut t = format!("{} {} {} {} {} {}", e.name, e.page, e.domain, e.action, e.object, e.ip);
    for c in &e.changes {
        t.push(' ');
        t.push_str(&c.what.join(" "));
        for v in [&c.before, &c.after].into_iter().flatten() {
            t.push(' ');
            t.push_str(v.as_str().map(String::from).unwrap_or_else(|| v.to_string()).as_str());
        }
    }
    t.to_lowercase()
}

fn filter(q: &ListQuery) -> impl Fn(&Entry) -> bool {
    let user = q.user.clone().filter(|u| !u.is_empty() && u != "all");
    let needle = q.q.clone().unwrap_or_default().trim().to_lowercase();
    move |e: &Entry| user.as_ref().is_none_or(|u| &e.user == u) && (needle.is_empty() || text_of(e).contains(&needle))
}

async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let limit = q.limit.unwrap_or(200).min(2000);
    let dir = dir_of(&s);
    let before = q.before;
    let keep = filter(&q);
    let entries = blocking(move || read(&dir, before, keep, limit + 1)).await?;
    let more = entries.len() > limit;
    let people: Vec<Value> = s.auth.users().iter().map(|u| json!({ "id": u.id, "name": u.name() })).collect();
    Ok(Json(json!({ "entries": &entries[..entries.len().min(limit)], "more": more, "people": people })))
}

fn csv(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn plain(v: &Option<Value>) -> String {
    match v {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}

/// Toutes les actions (filtrées comme la page), en CSV.
async fn export(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<ListQuery>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let dir = dir_of(&s);
    let keep = filter(&q);
    let body = blocking(move || {
        let tz = jiff::tz::TimeZone::system();
        let mut out = String::from("\u{feff}time,user,ip,page,action,object,changes\n");
        for e in read(&dir, None, keep, usize::MAX) {
            let at =
                jiff::Timestamp::from_millisecond(e.at).map(|t| t.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
            let changes: Vec<String> = e.changes.iter().map(|c| format!("{}: {} -> {}", c.what.join(" > "), plain(&c.before), plain(&c.after))).collect();
            out.push_str(&[csv(&at), csv(&e.name), csv(&e.ip), csv(&e.page), csv(&e.action), csv(&e.object), csv(&changes.join("; "))].join(","));
            out.push('\n');
        }
        out
    })
    .await?;
    let name = format!("strata-actions-{}.csv", day_of(now_ms()));
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))], body))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/health/actions", get(list)).route("/api/health/actions/export", get(export))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> HashMap<String, String> {
        HashMap::new()
    }

    #[test]
    fn a_change_is_kept_with_its_value_before_and_after() {
        let before = json!({ "name": "Régie A", "ptp": { "domain": 127, "enabled": true }, "cards": [
            { "id": "c1", "name": "Plateau", "connectors": [ { "n": 1, "mode": "input" }, { "n": 2, "mode": "input" } ] },
            { "id": "c2", "name": "Duo" } ], "tags": ["a", "b"] });
        let after = json!({ "name": "Régie A", "ptp": { "domain": 0, "enabled": true }, "cards": [
            { "id": "c1", "name": "Plateau", "connectors": [ { "n": 1, "mode": "input" }, { "n": 2, "mode": "output" } ] },
            { "id": "c3", "name": "8K Pro" } ], "tags": ["a", "b", "c"] });
        let d = diff(Some(&before), Some(&after), &none());
        assert!(d.contains(&Change { what: vec!["ptp".into(), "domain".into()], before: Some(json!(127)), after: Some(json!(0)) }), "{d:?}");
        assert!(
            d.contains(&Change {
                what: vec!["cards".into(), "Plateau".into(), "connectors".into(), "#2".into(), "mode".into()],
                before: Some(json!("input")),
                after: Some(json!("output"))
            }),
            "{d:?}"
        );
        assert!(d.contains(&Change { what: vec!["cards".into(), "Duo".into()], before: Some(json!("present")), after: None }));
        assert!(d.contains(&Change { what: vec!["cards".into(), "8K Pro".into()], before: None, after: Some(json!("present")) }));
        assert!(d.contains(&Change { what: vec!["tags".into()], before: Some(json!("a, b")), after: Some(json!("a, b, c")) }));
        assert_eq!(d.len(), 5);
        // Un document créé : chaque valeur.
        let d = diff(None, Some(&json!({ "enabled": true, "contact": "", "traps": [], "on": false, "port": 161 })), &none());
        assert_eq!(
            d,
            vec![
                Change { what: vec!["enabled".into()], before: None, after: Some(json!(true)) },
                Change { what: vec!["port".into()], before: None, after: Some(json!(161)) }
            ]
        );
        // Rien de changé : rien.
        assert!(diff(Some(&after), Some(&after), &none()).is_empty());
    }

    #[test]
    fn secrets_are_never_kept() {
        let names: HashMap<String, String> = [("g-123".to_string(), "Journalistes".to_string())].into();
        let before = json!({ "smtpPassword": "hunter2", "smtpHost": "smtp.a", "users": [{ "id": "u1", "username": "marie", "passwordHash": "$argon2$a" }],
            "rights": { "g-123": ["view"] }, "url": "srt://h:9000?passphrase=abc", "sso": { "clientSecret": "s1" } });
        let after = json!({ "smtpPassword": "hunter3", "smtpHost": "smtp.b", "users": [{ "id": "u1", "username": "marie", "passwordHash": "$argon2$b" }],
            "rights": { "g-123": ["view", "edit"] }, "url": "rtmp://user:pw@h/live", "sso": { "clientSecret": "s2" } });
        let d = diff(Some(&before), Some(&after), &names);
        let text = serde_json::to_string(&d).unwrap();
        for secret in ["hunter", "argon2", "passphrase", "abc", "pw@", "s1", "s2"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert!(d.contains(&Change { what: vec!["smtpPassword".into()], before: Some(json!(MASKED)), after: Some(json!(MASKED)) }));
        assert!(d.contains(&Change { what: vec!["smtpHost".into()], before: Some(json!("smtp.a")), after: Some(json!("smtp.b")) }));
        assert!(d.contains(&Change {
            what: vec!["users".into(), "marie".into(), "passwordHash".into()],
            before: Some(json!(MASKED)),
            after: Some(json!(MASKED))
        }));
        // Les identifiants par leur nom.
        assert!(d.contains(&Change { what: vec!["rights".into(), "Journalistes".into()], before: Some(json!("view")), after: Some(json!("view, edit")) }));
        assert!(secret_key("streamKey") && secret_key("community") && !secret_key("name"));
        assert!(secret_value("https://a:b@host/x") && !secret_value("https://host/x?page=2"));
    }

    #[test]
    fn actions_are_kept_read_and_purged() {
        let dir = std::env::temp_dir().join(format!("strata-audit-{}", strata_core::new_id()));
        let now = now_ms();
        for (i, days) in [40i64, 10, 1, 0].iter().enumerate() {
            append(&dir, &Entry { at: now - days * DAY_MS, user: format!("u{i}"), name: format!("N{i}"), action: "Changed".into(), ..Entry::default() });
        }
        let all = read(&dir, None, |_| true, 100);
        assert_eq!(all.iter().map(|e| e.user.as_str()).collect::<Vec<_>>(), ["u3", "u2", "u1", "u0"]);
        assert_eq!(read(&dir, None, |e| e.user == "u1", 100).len(), 1);
        assert_eq!(read(&dir, Some(now - 5 * DAY_MS), |_| true, 100).len(), 2);
        purge_days(&dir, "actions-", Some(now - 30 * DAY_MS)).unwrap();
        assert_eq!(read(&dir, None, |_| true, 100).len(), 3);
        purge_days(&dir, "actions-", Some(now - 7 * DAY_MS)).unwrap();
        assert_eq!(read(&dir, None, |_| true, 100).len(), 2);
        purge_days(&dir, "actions-", None).unwrap();
        assert!(read(&dir, None, |_| true, 100).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_address_says_what_was_done() {
        assert_eq!(verb(&Method::POST, "/api/users"), "Created");
        assert_eq!(verb(&Method::PATCH, "/api/users/x"), "Changed");
        assert_eq!(verb(&Method::DELETE, "/api/users/x"), "Deleted");
        assert_eq!(verb(&Method::POST, "/api/users/x/password"), "Changed the password");
        assert_eq!(verb(&Method::DELETE, "/api/apps/air"), "Uninstalled");
        assert_eq!(verb(&Method::POST, "/api/apps/air/restart"), "Restarted");
        assert!(not_an_action("/api/presence") && not_an_action("/api/auth/login") && not_an_action("/api/storage/test"));
        assert!(!not_an_action("/api/hardware/switch"));
        let names: HashMap<String, String> = [("u1".to_string(), "Marie L.".to_string())].into();
        assert_eq!(object_of("/api/users/u1/password", &[], &names), "Marie L.");
        let docs = vec![Some(json!({ "profiles": [{ "id": "p9", "name": "1080i50" }] }))];
        assert_eq!(object_of("/api/profiles/p9", &docs, &none()), "1080i50");
        assert_eq!(object_of("/api/backups/2026-12-01.tar.gz/restore", &[], &none()), "2026-12-01.tar.gz");
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "strata.test:8080".parse().unwrap());
        h.insert(header::REFERER, "http://strata.test:8080/reglages/applis/air?x=1".parse().unwrap());
        assert_eq!(page_of(&h), "/reglages/applis/air");
        h.insert(header::REFERER, "http://evil.test/reglages".parse().unwrap());
        assert_eq!(page_of(&h), "");
    }
}
