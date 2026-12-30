//! Un plugin en commande un autre au nom d'une personne (Control : un bouton lance un player d'Air).
//!
//! `POST /api/apps/{id}/ask`, depuis la machine, par une appli nommée (`X-Strata-App`) : le Core envoie
//! la demande à l'appli `id` comme si la personne la faisait elle-même, avec ses droits dans cette appli
//! et ce que son poste peut mettre à l'antenne. Au nom d'un poste seul (`station:<id>`) : ce que la fiche
//! de l'appli qui demande prévoit (`[alone] asks`). Sans personne : une lecture seulement, comme le Core.
use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde::Deserialize;
use serde_json::Value;
use std::{net::SocketAddr, time::Duration};

use crate::{
    access::{Who, STATION},
    api::{bad, blocking, ApiResult},
    appconf,
    apps::Installed,
    hardware::gpu_queue::caller,
    relay,
    state::Shared,
};

const LIMIT: u64 = 16 << 20;

#[derive(Deserialize)]
#[serde(default)]
struct Ask {
    method: String,
    path: String,
    body: Option<Value>,
    /// L'id de la personne (`X-Strata-User-Id`) ; vide : le Core, qui ne fait que lire.
    user: String,
    /// Son poste (`X-Strata-Station`).
    station: String,
}

impl Default for Ask {
    fn default() -> Self {
        Ask { method: "GET".into(), path: String::new(), body: None, user: String::new(), station: String::new() }
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/apps/{id}/ask", post(ask))
}

/// Les en-têtes de la demande : la personne, ses droits, son poste.
fn heads(s: &Shared, a: &Installed, b: &Ask, from: &str) -> ApiResult<HeaderMap> {
    let mut h = HeaderMap::new();
    if b.user.is_empty() {
        for (k, v) in Who::core().headers() {
            relay::set(&mut h, k, &v);
        }
        relay::station(s, &mut h, None, true, &a.manifest);
        let all = appconf::rights_of(&a.manifest, &appconf::get(&s.data_dir, &a.manifest.id), true, &[]);
        relay::set(&mut h, "x-strata-rights", &all.join(","));
        return Ok(h);
    }
    if let Some(id) = b.user.strip_prefix(STATION) {
        let no = |m: &str| (StatusCode::FORBIDDEN, m.to_string());
        let st = s.stations.get(id).ok_or_else(|| no("no such station"))?;
        let asks = s.apps.get(from).and_then(|x| x.manifest.alone.clone()).and_then(|x| x.asks.get(&a.manifest.id).cloned());
        let mut rights = asks.ok_or_else(|| no("a station alone cannot ask this app"))?;
        rights.retain(|r| a.manifest.rights.iter().any(|x| x.id == *r));
        // Ce qu'il fait à travers l'appli passe par l'antenne de celle-ci, déjà vérifiée par elle.
        relay::station(s, &mut h, Some(&st), true, &a.manifest);
        relay::alone(&mut h, &st, &rights);
        return Ok(h);
    }
    let u = s.auth.get(&b.user).filter(|u| !u.disabled).ok_or((StatusCode::FORBIDDEN, "no such person".to_string()))?;
    if !appconf::visible_to(&appconf::get(&s.data_dir, &a.manifest.id), u.admin, &u.groups) {
        return Err((StatusCode::FORBIDDEN, "this app is not open to this person".into()));
    }
    let st = s.stations.get(&b.station);
    relay::station(s, &mut h, st.as_ref(), u.admin, &a.manifest);
    relay::person(s, &mut h, &a.manifest, &u);
    Ok(h)
}

fn name_of(s: &Shared, user: &str) -> String {
    match user.strip_prefix(STATION) {
        Some(id) => s.stations.get(id).map(|x| x.name),
        None => s.auth.get(user).map(|u| u.username),
    }
    .unwrap_or_default()
}

fn send(port: u16, method: Method, b: &Ask, h: HeaderMap) -> Result<(StatusCode, String, Vec<u8>), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).http_status_as_error(false).build().into();
    let mut req = axum::http::Request::builder().method(method).uri(format!("http://127.0.0.1:{port}{}", b.path));
    for (k, v) in &h {
        req = req.header(k, v);
    }
    let body = match &b.body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            serde_json::to_vec(v).unwrap_or_default()
        }
        None => Vec::new(),
    };
    let res = agent.run(req.body(body).map_err(|e| e.to_string())?).map_err(|_| "the app does not answer".to_string())?;
    let status = res.status();
    let kind = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("text/plain").to_string();
    let body = res.into_body().with_config().limit(LIMIT).read_to_vec().map_err(|e| e.to_string())?;
    Ok((status, kind, body))
}

/// Une demande du Core à une appli, faite par cette personne depuis les réglages, avec ses droits.
pub fn by(s: &Shared, u: &crate::auth::User, app: &str, method: Method, path: &str, body: Option<Value>) -> Result<Vec<u8>, String> {
    let a = s.apps.get(app).filter(|a| a.active && a.compatible).ok_or("no such app")?;
    let mut h = HeaderMap::new();
    relay::station(s, &mut h, None, u.admin, &a.manifest);
    relay::person(s, &mut h, &a.manifest, u);
    let b = Ask { path: path.into(), body, ..Ask::default() };
    let (st, _, out) = send(a.manifest.port, method, &b, h)?;
    if st.is_success() {
        Ok(out)
    } else {
        Err(String::from_utf8_lossy(&out).chars().take(300).collect())
    }
}

async fn ask(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Ask>,
) -> ApiResult<Response> {
    let from = caller(&s, peer, &headers)?;
    let a = s.apps.get(&id).filter(|a| a.active && a.compatible).ok_or((StatusCode::NOT_FOUND, "no such app".to_string()))?;
    let method: Method = b.method.to_ascii_uppercase().parse().map_err(|_| bad("method"))?;
    // Un chemin de l'appli, rien d'autre : jamais une autre machine.
    if !b.path.starts_with('/') || b.path.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(bad("path"));
    }
    if b.user.is_empty() && method != Method::GET {
        return Err((StatusCode::FORBIDDEN, "a change needs a person".into()));
    }
    // Ce que le Core seul demande à une appli ne se demande pas au nom de quelqu'un.
    if !b.user.is_empty() && b.path.starts_with("/strata/") {
        return Err((StatusCode::FORBIDDEN, "only the Core asks this".into()));
    }
    let h = heads(&s, &a, &b, &from)?;
    if method != Method::GET {
        tracing::info!("{from} → {id} {method} {} (au nom de {})", b.path, name_of(&s, &b.user));
    }
    let port = a.manifest.port;
    let (status, kind, body) = blocking(move || send(port, method, &b, h)).await?.map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok((status, [(header::CONTENT_TYPE, kind)], Bytes::from(body)).into_response())
}
