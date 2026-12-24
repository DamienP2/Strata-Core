//! L'état des serveurs de stockage, mesuré en tâche de fond toutes les 30 s : joignable ou non, place
//! libre et totale quand le protocole la donne. Les applis le lisent pour les serveurs qui leur sont
//! permis : `GET /api/apps/{id}/storage-health` (depuis la machine), et dans `runtime`.
//!
//! Rien n'est écrit chez eux : la mesure ne fait que lire (statvfs, `du`, PROPFIND, une liste).
use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{api::ApiResult, auth::MaybeUser, guard, state::Shared, storage};

/// Tous les combien les serveurs sont mesurés.
const EVERY: Duration = Duration::from_secs(30);
/// Le temps laissé à une mesure (un serveur qui ne répond pas est injoignable).
const LIMIT: Duration = Duration::from_secs(25);

/// L'état d'un serveur de stockage, à sa dernière mesure.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub id: String,
    /// None : pas encore mesuré.
    pub reachable: Option<bool>,
    /// Octets libres et totaux ; None quand le protocole ne le dit pas.
    pub free: Option<u64>,
    pub total: Option<u64>,
    /// Quand (ms depuis 1970) ; 0 : jamais.
    pub at: u64,
    pub error: Option<String>,
}

static HEALTH: Mutex<Option<HashMap<String, Health>>> = Mutex::new(None);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// L'état connu d'un serveur (pas encore mesuré : `reachable` vide).
pub fn of(id: &str) -> Health {
    let g = HEALTH.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().and_then(|m| m.get(id).cloned()).unwrap_or_else(|| Health { id: id.to_string(), ..Health::default() })
}

/// Une mesure posée à la main (essais).
#[cfg(test)]
pub(crate) fn put(h: Health) {
    HEALTH.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(h.id.clone(), h);
}

fn keep(all: Vec<Health>) {
    let mut g = HEALTH.lock().unwrap_or_else(|e| e.into_inner());
    *g = Some(all.into_iter().map(|h| (h.id.clone(), h)).collect());
}

/// Ce qu'a donné une mesure.
fn health_of(id: &str, r: Result<Option<(u64, u64)>, String>, at: u64) -> Health {
    match r {
        Ok(sp) => Health { id: id.into(), reachable: Some(true), free: sp.map(|s| s.0), total: sp.map(|s| s.1), at, error: None },
        Err(e) => Health { id: id.into(), reachable: Some(false), free: None, total: None, at, error: Some(e) },
    }
}

/// Mesure tous les serveurs (en même temps, chacun borné à `LIMIT`).
pub async fn measure(s: &Shared) {
    let targets = storage::load(&s.data_dir);
    let jobs = targets.iter().map(|t| {
        let data = s.data_dir.clone();
        async move {
            let tr = storage::Transfer::new(t, &data);
            let r = match tokio::time::timeout(LIMIT, tr.space()).await {
                Ok(r) => r,
                Err(_) => Err("no answer".to_string()),
            };
            health_of(&t.id, r, now_ms())
        }
    });
    keep(futures_util::future::join_all(jobs).await);
}

/// La mesure toutes les 30 s, dès le démarrage.
pub fn start(s: &Shared) {
    let s = s.clone();
    tokio::spawn(async move {
        loop {
            // Un montage voulu qui manque (NAS éteint, réseau coupé) : redemandé.
            crate::mounts::keep_up(&s);
            measure(&s).await;
            tokio::time::sleep(EVERY).await;
        }
    });
}

/// L'état des serveurs permis à une appli, dans l'ordre de ses réglages.
pub fn for_app(s: &Shared, app: &str) -> Vec<Value> {
    let conf = crate::appconf::get(&s.data_dir, app);
    let targets = storage::load(&s.data_dir);
    conf.sends.iter().filter(|id| targets.iter().any(|t| t.id == **id)).map(|id| serde_json::to_value(of(id)).unwrap_or_default()).collect()
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/apps/{id}/storage-health", get(api))
}

async fn api(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    if s.apps.get(&id).is_none() {
        return Err((StatusCode::NOT_FOUND, "no such app".into()));
    }
    let s2 = s.clone();
    let servers = crate::api::blocking(move || for_app(&s2, &id)).await?;
    Ok(Json(json!({ "servers": servers })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measure_says_reachable_and_space() {
        let h = health_of("nas", Ok(Some((10, 100))), 5);
        assert_eq!((h.reachable, h.free, h.total, h.at), (Some(true), Some(10), Some(100), 5));
        let h = health_of("ftp", Ok(None), 5);
        assert_eq!((h.reachable, h.free), (Some(true), None));
        let h = health_of("mam", Err("no answer".into()), 5);
        assert_eq!((h.reachable, h.error.as_deref()), (Some(false), Some("no answer")));
        keep(vec![health_of("nas", Ok(Some((1, 2))), 7)]);
        assert_eq!(of("nas").free, Some(1));
        assert_eq!(of("other").reachable, None);
    }

    #[tokio::test]
    async fn a_folder_of_the_server_gives_its_space() {
        let dir = std::env::temp_dir().join(format!("strata-storehealth-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = storage::Target { id: "d".into(), name: "D".into(), kind: "dir".into(), path: dir.to_string_lossy().into_owned(), ..Default::default() };
        let tr = storage::Transfer::new(&t, &dir);
        let (free, total) = tr.space().await.unwrap().unwrap();
        assert!(total > 0 && free <= total);
        let gone = storage::Target { path: dir.join("missing").to_string_lossy().into_owned(), ..t.clone() };
        assert!(storage::Transfer::new(&gone, &dir).space().await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
