//! Les sources du serveur, pour les applis (Strata Probe, Multiview…) : tout ce qu'on peut lire en
//! MXL (entrées SDI, flux ST 2110 reçus ou envoyés, flux réseau, destinations, sources NDI et
//! AES67 du réseau, flux écrits par les autres applis), et l'état d'une source (réception IP,
//! PTP, flux réseau, timecode).
//!
//! Depuis la machine (les applis) ou un administrateur. Une source reçue à la demande (NDI,
//! AES67) est reçue par le Core tant qu'une appli demande son état (au moins toutes les 20 s).
use axum::{
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;

use crate::{
    analyze,
    api::{blocking, ApiResult},
    auth::MaybeUser,
    guard,
    state::Shared,
};

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/sources", get(list)).route("/api/sources/status", get(status))
}

fn allowed(peer: SocketAddr, headers: &HeaderMap, admin: bool) -> ApiResult<()> {
    if guard::this_machine(peer, headers) || admin {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the apps of this server".into()))
    }
}

/// Une source reçue à la demande : le Core la reçoit (NDI, AES67) quand on la regarde.
fn on_demand(key: &str) -> bool {
    key.starts_with("ndi-in/") || key.starts_with("aes67/")
}

async fn list(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, MaybeUser(user): MaybeUser) -> ApiResult<Json<Value>> {
    allowed(peer, &headers, user.is_some_and(|u| u.admin))?;
    let s2 = s.clone();
    let v = blocking(move || {
        let list: Vec<Value> = analyze::sources(&s2)
            .into_iter()
            .map(|src| {
                let mut v = json!(src);
                v["onDemand"] = json!(on_demand(&src.key));
                v
            })
            .collect();
        let mxl = crate::hardware::mxl_of(&s2).map(|m| m.domain().display().to_string());
        json!({ "sources": list, "mxl": mxl })
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Pick {
    source: String,
}

async fn status(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<Pick>,
) -> ApiResult<Json<Value>> {
    allowed(peer, &headers, user.is_some_and(|u| u.admin))?;
    let s2 = s.clone();
    let v = blocking(move || {
        let src = analyze::sources(&s2).into_iter().find(|x| x.key == q.source).ok_or((StatusCode::NOT_FOUND, "no such source".to_string()))?;
        analyze::keep_receiving(&s2, &src);
        let mut v = json!({ "source": src, "ptp": s2.clock.read().ptp });
        if src.kind == "2110" || src.kind == "audio" {
            v["ip"] = analyze::ip_view(&s2, &src);
        }
        if let Some(r) = s2.analyzer.ondemand.status(&src.key) {
            v["receiver"] = json!(r);
        }
        if let Some(id) = src.key.strip_prefix("stream-in/") {
            v["stream"] = json!(s2.streams.input_status(id));
        }
        if src.kind == "sdi" && src.way == "in" {
            let tc = s2.captures.list().into_iter().find(|c| format!("sdi/{}/{}", c.card, c.connector) == src.key).and_then(|c| c.timecode);
            v["timecode"] = json!(tc);
        }
        Ok::<_, (StatusCode, String)>(v)
    })
    .await??;
    Ok(Json(v))
}
