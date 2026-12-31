//! Les envois d'une appli vers les serveurs de stockage du Core : l'appli confie un fichier de ses
//! dossiers au Core, qui le copie (SMB, SFTP, FTP, WebDAV, dossier) et en donne l'avancement.
//!
//! `POST /api/apps/{id}/sends {server, file, dir, name}` → `{id}` ;
//! `GET /api/apps/{id}/sends/{job}` → `{state: queued|running|done|error, error?, bytes}`.
//! Depuis la machine seulement ; le serveur doit être permis à l'appli (ses réglages), le fichier
//! dans un de ses dossiers.
//!
//! La lecture (`[reads]`), sur les serveurs permis à l'appli pour la lecture (une liste à part) :
//! `GET /api/apps/{id}/reads/{server}?dir=` → `{exists, entries: [{name, dir, size?}]}` ;
//! `POST /api/apps/{id}/reads/{server}/get {dir, name, to}` → `{id}`, suivi comme un envoi
//! (`GET /api/apps/{id}/sends/{job}`) : le fichier est rapatrié sous un nom provisoire à côté de
//! `to` (un nouveau fichier dans un de ses dossiers), puis renommé.
use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

use crate::{
    api::{bad, ApiResult},
    guard,
    state::Shared,
};

#[derive(Clone)]
struct Job {
    app: String,
    state: &'static str,
    error: Option<String>,
    bytes: u64,
    /// The name it got there (another one with `exists: rename`), or `skipped`.
    name: String,
    at: Instant,
}

static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);
/// Deux envois à la fois au plus.
static SLOTS: std::sync::OnceLock<Arc<Semaphore>> = std::sync::OnceLock::new();

fn set(id: &str, f: impl FnOnce(&mut Job)) {
    if let Some(j) = JOBS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get_mut(id) {
        f(j);
    }
}

#[derive(Deserialize)]
struct SendReq {
    server: String,
    file: String,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    name: String,
    /// A file of that name already there: `rename` (another name, the default), `replace`, `skip`.
    #[serde(default)]
    exists: String,
    /// La taille du fichier est relue là-bas, une fois envoyé.
    #[serde(default)]
    verify: bool,
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/apps/{id}/sends", post(send))
        .route("/api/apps/{id}/sends/{job}", get(status))
        .route("/api/apps/{id}/reads/{server}", get(read_dir))
        .route("/api/apps/{id}/reads/{server}/get", post(read_get))
}

/// Un dossier là-bas valable : relatif, sans `..` ni caractère de contrôle.
fn valid_dir(dir: &str) -> bool {
    !dir.split(['/', '\\']).any(|p| p == "..") && !dir.chars().any(char::is_control)
}

/// Un nom de fichier valable : sans dossier, ni point en tête, ni caractère de contrôle.
fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && !name.starts_with('.') && !name.chars().any(char::is_control)
}

/// Le nouveau fichier `to` est-il dans un des dossiers de l'appli (son dossier existe, lui pas encore) ?
fn new_inside(s: &Shared, app: &str, to: &Path) -> bool {
    let Some(a) = s.apps.get(app) else { return false };
    let (Some(parent), Some(name)) = (to.parent(), to.file_name()) else { return false };
    if !valid_name(&name.to_string_lossy()) || to.exists() {
        return false;
    }
    let Ok(real) = parent.canonicalize() else { return false };
    let mut dirs: Vec<PathBuf> = crate::appconf::spaces(&s.data_dir, &a.manifest).into_iter().map(|(_, _, d)| d).collect();
    dirs.push(s.data_dir.join("app-data").join(app));
    dirs.iter().filter_map(|d| d.canonicalize().ok()).any(|d| real.starts_with(d))
}

/// Le serveur permis à l'appli pour la lecture.
fn read_target(s: &Shared, app: &str, server: &str) -> Result<crate::storage::Target, (StatusCode, String)> {
    let a = s.apps.get(app).ok_or((StatusCode::NOT_FOUND, "no such app".into()))?;
    if a.manifest.reads.is_none() {
        return Err(bad("this app does not declare [reads]"));
    }
    let conf = crate::appconf::get(&s.data_dir, app);
    if !conf.reads().iter().any(|x| x == server) {
        return Err(bad("this storage server is not allowed for this app to read (its settings in Strata Core)"));
    }
    crate::storage::find(&s.data_dir, server).ok_or_else(|| bad("no such storage server"))
}

#[derive(Deserialize)]
struct DirQuery {
    #[serde(default)]
    dir: String,
}

/// Ce qu'il y a dans un dossier d'un serveur permis à l'appli pour la lecture.
async fn read_dir(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath((app, server)): UrlPath<(String, String)>,
    axum::extract::Query(q): axum::extract::Query<DirQuery>,
) -> ApiResult<Json<Value>> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let target = read_target(&s, &app, &server)?;
    if !valid_dir(&q.dir) {
        return Err(bad("the folder is not valid"));
    }
    let dir = q.dir.trim_matches('/').to_string();
    let t = crate::storage::Transfer::new(&target, &s.data_dir);
    let r = tokio::time::timeout(Duration::from_secs(30), t.entries(&dir)).await.map_err(|_| bad("no answer from the server"))?.map_err(bad)?;
    // Un dossier de ce serveur (ou monté par le Core) : la taille de chaque fichier.
    let local = target.local_dir().map(|d| d.join(&dir));
    let entries: Vec<Value> = r
        .iter()
        .flatten()
        .map(|(name, is_dir)| {
            let size = if *is_dir { None } else { local.as_ref().and_then(|d| std::fs::metadata(d.join(name)).ok()).map(|m| m.len()) };
            json!({ "name": name, "dir": is_dir, "size": size })
        })
        .collect();
    Ok(Json(json!({ "exists": r.is_some(), "dir": dir, "entries": entries })))
}

#[derive(Deserialize)]
struct GetReq {
    #[serde(default)]
    dir: String,
    name: String,
    to: String,
}

/// Rapatrie un fichier d'un serveur permis à l'appli pour la lecture dans un de ses dossiers.
async fn read_get(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath((app, server)): UrlPath<(String, String)>,
    Json(b): Json<GetReq>,
) -> ApiResult<Json<Value>> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let target = read_target(&s, &app, &server)?;
    if !valid_dir(&b.dir) {
        return Err(bad("the folder is not valid"));
    }
    if !valid_name(&b.name) {
        return Err(bad("the name is not valid"));
    }
    let to = PathBuf::from(&b.to);
    if !to.is_absolute() || !new_inside(&s, &app, &to) {
        return Err(bad("the file must be a new file in a folder of the app"));
    }
    let id = strata_core::new_id();
    {
        let mut g = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        let jobs = g.get_or_insert_with(HashMap::new);
        jobs.retain(|_, j| !(matches!(j.state, "done" | "error") && j.at.elapsed() > Duration::from_secs(86_400)));
        jobs.insert(id.clone(), Job { app: app.clone(), state: "queued", error: None, bytes: 0, name: b.name.clone(), at: Instant::now() });
    }
    let slots = SLOTS.get_or_init(|| Arc::new(Semaphore::new(2))).clone();
    let data_dir = s.data_dir.clone();
    let job = id.clone();
    let dir = b.dir.trim_matches('/').to_string();
    tokio::spawn(async move {
        let _slot = slots.acquire_owned().await;
        set(&job, |j| j.state = "running");
        let t = crate::storage::Transfer::new(&target, &data_dir);
        // Sous un nom provisoire (caché) à côté, puis le bon : l'appli ne voit jamais un fichier à moitié là.
        let part = to.with_file_name(format!(".{}.part", to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        let mut result = t.get(&dir, &b.name, &part).await;
        if result.is_ok() {
            result = std::fs::rename(&part, &to).map_err(|e| format!("cannot write the file: {e}"));
        }
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        let bytes = std::fs::metadata(&to).map(|m| m.len()).unwrap_or(0);
        match &result {
            Ok(()) => tracing::info!("{app} : {} lu sur {}", b.name, target.name),
            Err(e) => tracing::warn!("{app} : {} pas lu sur {} : {e}", b.name, target.name),
        }
        set(&job, |j| {
            j.state = if result.is_ok() { "done" } else { "error" };
            j.error = result.err();
            j.bytes = bytes;
            j.at = Instant::now();
        });
    });
    Ok(Json(json!({ "id": id })))
}

/// Le fichier est-il dans un des dossiers de l'appli (ses espaces, ses données) ?
fn inside(s: &Shared, app: &str, file: &Path) -> bool {
    let Some(a) = s.apps.get(app) else { return false };
    let Ok(real) = file.canonicalize() else { return false };
    let mut dirs: Vec<PathBuf> = crate::appconf::spaces(&s.data_dir, &a.manifest).into_iter().map(|(_, _, d)| d).collect();
    dirs.push(s.data_dir.join("app-data").join(app));
    dirs.iter().filter_map(|d| d.canonicalize().ok()).any(|d| real.starts_with(d)) && real.is_file()
}

async fn send(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(app): UrlPath<String>,
    Json(b): Json<SendReq>,
) -> ApiResult<Json<Value>> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let a = s.apps.get(&app).ok_or((StatusCode::NOT_FOUND, "no such app".into()))?;
    if a.manifest.sends.is_none() {
        return Err(bad("this app does not declare [sends]"));
    }
    let conf = crate::appconf::get(&s.data_dir, &app);
    if !conf.sends.contains(&b.server) {
        return Err(bad("this storage server is not allowed for this app (its settings in Strata Core)"));
    }
    let target = crate::storage::find(&s.data_dir, &b.server).ok_or_else(|| bad("no such storage server"))?;
    let file = PathBuf::from(&b.file);
    if !inside(&s, &app, &file) {
        return Err(bad("the file is not in a folder of the app"));
    }
    let name =
        if b.name.trim().is_empty() { file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { b.name.trim().to_string() };
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') || name.chars().any(char::is_control) {
        return Err(bad("the name is not valid"));
    }
    if b.dir.split(['/', '\\']).any(|p| p == "..") || b.dir.chars().any(char::is_control) {
        return Err(bad("the folder is not valid"));
    }
    let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let id = strata_core::new_id();
    {
        let mut g = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        let jobs = g.get_or_insert_with(HashMap::new);
        // Les envois finis depuis plus d'un jour sont oubliés.
        jobs.retain(|_, j| !(matches!(j.state, "done" | "error") && j.at.elapsed() > Duration::from_secs(86_400)));
        jobs.insert(id.clone(), Job { app: app.clone(), state: "queued", error: None, bytes, name: name.clone(), at: Instant::now() });
    }
    let slots = SLOTS.get_or_init(|| Arc::new(Semaphore::new(2))).clone();
    let data_dir = s.data_dir.clone();
    let job = id.clone();
    let dir = b.dir.trim_matches('/').to_string();
    let b_exists = if b.exists.is_empty() { "rename".to_string() } else { b.exists.clone() };
    tokio::spawn(async move {
        let _slot = slots.acquire_owned().await;
        set(&job, |j| j.state = "running");
        let t = crate::storage::Transfer::new(&target, &data_dir);
        // A file of that name already there: another name, replaced, or not sent.
        let mut name = name;
        if b_exists != "replace" {
            if let Ok(Some(there)) = t.entries(&dir).await {
                let taken = |n: &str| there.iter().any(|(x, _)| x == n);
                if taken(&name) {
                    if b_exists == "skip" {
                        set(&job, |j| {
                            j.state = "done";
                            j.name = "skipped".into();
                            j.at = Instant::now();
                        });
                        return;
                    }
                    let (stem, ext) = match name.rsplit_once('.') {
                        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                        _ => (name.clone(), String::new()),
                    };
                    if let Some(free) = (2..1000).map(|i| format!("{stem} ({i}){ext}")).find(|n| !taken(n)) {
                        name = free;
                    }
                }
            }
        }
        set(&job, |j| j.name = name.clone());
        let mut result = t.put(&file, &dir, &name).await;
        if result.is_ok() && b.verify {
            result = t.whole(&dir, &name, bytes).await;
        }
        match &result {
            Ok(()) => tracing::info!("{app} : {} envoyé à {}", name, target.name),
            Err(e) => tracing::warn!("{app} : {} non envoyé à {} : {e}", name, target.name),
        }
        set(&job, |j| {
            j.state = if result.is_ok() { "done" } else { "error" };
            j.error = result.err();
            j.at = Instant::now();
        });
    });
    Ok(Json(json!({ "id": id })))
}

async fn status(ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, UrlPath((app, job)): UrlPath<(String, String)>) -> ApiResult<Json<Value>> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let j = JOBS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&job).cloned())
        .filter(|j| j.app == app)
        .ok_or((StatusCode::NOT_FOUND, "no such send".into()))?;
    Ok(Json(json!({ "state": j.state, "error": j.error, "bytes": j.bytes, "name": j.name })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_folders() {
        assert!(valid_dir("") && valid_dir("/JT/Archives") && valid_dir("a b/c"));
        assert!(!valid_dir("../x") && !valid_dir("a/../b") && !valid_dir("a\\..\\b") && !valid_dir("a\nb"));
        assert!(valid_name("Générique 20H.mxf"));
        assert!(!valid_name("") && !valid_name(".cache") && !valid_name("a/b") && !valid_name("a\\b") && !valid_name("a\tb"));
    }
}
