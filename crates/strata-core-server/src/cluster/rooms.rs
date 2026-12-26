//! Exploitation › Postes sur plusieurs serveurs : sur un maître, les plugins des membres apportent
//! aussi leurs players, recorders et sorties aux régies.
//!
//! - Côté membre, deux routes signées par le maître : lire (l'état MOS de ses plugins comme
//!   `/api/mos` le donne, et leurs réglages `newsroom/rooms`), enregistrer des réglages d'un plugin.
//! - Côté maître, deux routes pour la page (administrateurs) : `GET /api/cluster/rooms` (chaque
//!   membre joignable ; un membre qui ne répond pas est laissé de côté) et
//!   `PUT /api/cluster/members/{id}/apps/{app}/settings`.
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::call_member;
use crate::{
    access::Who,
    api::{blocking, require, ApiResult},
    auth::CurrentUser,
    state::Shared,
};

const READ: &str = "/api/cluster/rooms/read";
const WRITE: &str = "/api/cluster/rooms/write";
/// Un membre lit les réglages de chacun de ses plugins : plus long qu'un battement.
const WAIT: Duration = Duration::from_secs(8);

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/cluster/rooms", axum::routing::get(rooms))
        .route("/api/cluster/members/{id}/apps/{app}/settings", put(member_settings))
        .route(READ, post(read))
        .route(WRITE, post(write))
}

/// Ne garde d'un document de réglages que ses sections `newsroom/rooms`.
fn rooms_only(mut doc: Value) -> Value {
    if let Some(list) = doc.get_mut("sections").and_then(Value::as_array_mut) {
        list.retain(|x| x["place"] == "newsroom/rooms");
    }
    doc
}

/// Ce que ce serveur apporte aux régies : `{mos: {apps, settingsOf}, docs: {<plugin>: <réglages>},
/// apps: [{id, name, icon}]}` (les plugins qui ont des réglages, pour leur nom et leur logo).
async fn local_rooms(s: &Shared, who: &Who) -> ApiResult<Value> {
    let v = crate::mos::view(s, &HeaderMap::new()).await?;
    let ids: Vec<String> = serde_json::from_value(v["settingsOf"].clone()).unwrap_or_default();
    let reads = ids.into_iter().map(|id| {
        let (s, who) = (s.clone(), who.clone());
        async move {
            let r = blocking({
                let id = id.clone();
                move || crate::appconf::read_settings(&s, &id, &who)
            })
            .await;
            match r {
                Ok(Ok(doc)) => Some((id, rooms_only(doc))),
                Ok(Err((_, e))) => {
                    tracing::debug!("settings of {id}: {e}");
                    None
                }
                Err(_) => None,
            }
        }
    });
    let docs: serde_json::Map<String, Value> = futures_util::future::join_all(reads).await.into_iter().flatten().collect();
    let apps: Vec<Value> = s
        .apps
        .list()
        .into_iter()
        .filter(|a| docs.contains_key(&a.manifest.id))
        .map(|a| json!({ "id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon }))
        .collect();
    Ok(json!({ "mos": { "apps": v["apps"], "settingsOf": v["settingsOf"] }, "docs": docs, "apps": apps }))
}

#[derive(Deserialize)]
struct ReadAsk {
    who: Who,
}

/// Côté membre : ce que ce serveur apporte aux régies du maître.
async fn read(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err((code, e)) = s.cluster.check_master("POST", READ, &headers, &body) {
        return s.cluster.signed(code, json!({ "error": e }));
    }
    let Ok(ask) = serde_json::from_slice::<ReadAsk>(&body) else {
        return s.cluster.signed(StatusCode::BAD_REQUEST, json!({ "error": "bad request" }));
    };
    match local_rooms(&s, &ask.who).await {
        Ok(v) => s.cluster.signed(StatusCode::OK, v),
        Err((code, e)) => s.cluster.signed(code, json!({ "error": e })),
    }
}

#[derive(Deserialize)]
struct WriteAsk {
    who: Who,
    app: String,
    body: Value,
}

/// Côté membre : le maître enregistre des réglages d'un de ses plugins.
async fn write(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err((code, e)) = s.cluster.check_master("POST", WRITE, &headers, &body) {
        return s.cluster.signed(code, json!({ "error": e }));
    }
    let Ok(ask) = serde_json::from_slice::<WriteAsk>(&body) else {
        return s.cluster.signed(StatusCode::BAD_REQUEST, json!({ "error": "bad request" }));
    };
    let s2 = s.clone();
    match blocking(move || crate::appconf::write_settings(&s2, &ask.app, &ask.who, ask.body)).await {
        Ok(Ok(v)) => s.cluster.signed(StatusCode::OK, v),
        Ok(Err((code, e))) | Err((code, e)) => s.cluster.signed(code, json!({ "error": e })),
    }
}

/// Côté maître : ce que chaque membre joignable apporte aux régies, et le nom de ce serveur.
async fn rooms(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let body = json!({ "who": Who::of(&s, &me) });
    let calls = s.cluster.live_members().into_iter().filter_map(|(m, b)| b.map(|b| (m, b.name))).map(|(m, name)| {
        let (s, body) = (s.clone(), body.clone());
        async move {
            let id = m.id.clone();
            let r = tokio::task::spawn_blocking(move || call_member(&s.cluster, &m, READ, &body, WAIT)).await;
            match r {
                Ok(Ok((200, v))) => Some(json!({ "server": { "id": id, "name": name }, "mos": v["mos"], "docs": v["docs"], "apps": v["apps"] })),
                Ok(Ok((code, v))) => {
                    tracing::debug!("control rooms of {id}: HTTP {code} {v}");
                    None
                }
                Ok(Err(e)) => {
                    tracing::debug!("control rooms of {id}: {e}");
                    None
                }
                Err(_) => None,
            }
        }
    });
    let servers: Vec<Value> = futures_util::future::join_all(calls).await.into_iter().flatten().collect();
    Ok(Json(json!({ "id": s.cluster.id, "name": s.config.load().name, "servers": servers })))
}

/// Côté maître : enregistre des réglages d'un plugin d'un membre (comme `PUT /api/apps/<id>/settings`).
async fn member_settings(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((id, app)): UrlPath<(String, String)>,
    Json(b): Json<Value>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let m = s
        .cluster
        .live_members()
        .into_iter()
        .find(|(m, b)| m.id == id && b.is_some())
        .map(|(m, _)| m)
        .ok_or((StatusCode::BAD_GATEWAY, "this server does not answer".to_string()))?;
    let body = json!({ "who": Who::of(&s, &me), "app": app, "body": b });
    let s2 = s.clone();
    let (code, v) = blocking(move || call_member(&s2.cluster, &m, WRITE, &body, WAIT)).await?.map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    if code != 200 {
        let msg = v["error"].as_str().unwrap_or("the server refused these settings").to_string();
        return Err((StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY), msg));
    }
    tracing::info!("{app} sur {id} : ses propres réglages changés par {}", me.username);
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_rooms() {
        let doc = json!({"sections": [{"id": "a", "place": "newsroom/rooms"}, {"id": "b"}, {"id": "c", "place": "newsroom/connectors"}]});
        assert_eq!(rooms_only(doc), json!({"sections": [{"id": "a", "place": "newsroom/rooms"}]}));
        assert_eq!(rooms_only(json!({})), json!({}));
    }
}
