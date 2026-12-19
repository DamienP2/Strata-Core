//! Les envois d'une appli vers les serveurs de stockage du Core : l'appli confie un fichier de ses
//! dossiers au Core, qui le copie (SMB, SFTP, FTP, WebDAV, dossier) et en donne l'avancement.
//!
//! `POST /api/apps/{id}/sends {server, file, dir, name}` → `{id}` ;
//! `GET /api/apps/{id}/sends/{job}` → `{state: queued|running|done|error, error?, bytes}`.
//! Depuis la machine seulement ; le serveur doit être permis à l'appli (ses réglages), le fichier
//! dans un de ses dossiers.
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
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/apps/{id}/sends", post(send)).route("/api/apps/{id}/sends/{job}", get(status))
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
        let result = t.put(&file, &dir, &name).await;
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
