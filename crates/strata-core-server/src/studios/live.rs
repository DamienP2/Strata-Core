//! Ce que la page des studios montre du plateau en marche : le niveau de ses micros, et les invités de Strata Call.
use axum::{
    extract::{Path, Query, State},
    http::{header, Method, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{app_of, ask, valid_id};
use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    behalf,
    state::Shared,
};

/// Le plugin des invités à distance.
const CALL: &str = "call";

#[derive(Deserialize)]
pub(super) struct Of {
    studio: String,
}

/// Le niveau de chaque entrée qui a du son (vide : le plugin ne répond pas).
pub(super) async fn levels(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Of>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if !valid_id(&q.studio) {
        return Err(bad("no such studio"));
    }
    blocking(move || {
        let v = app_of(&s).filter(|(a, _)| a.active).and_then(|(a, p)| ask(&a, &format!("{p}/levels?studio={}", q.studio), None));
        Json(v.filter(Value::is_object).unwrap_or_else(|| json!({ "inputs": {} })))
    })
    .await
}

/// De l'état de Call, ce que montre la page.
fn shown(v: &Value) -> Value {
    let guest = |g: &Value| match g["id"].as_str() {
        Some(id) if !id.is_empty() => json!({ "id": id, "name": g["name"] }),
        _ => Value::Null,
    };
    let l = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    let on: Vec<Value> = l("channels").iter().map(|c| json!({ "n": c["n"], "guest": guest(&c["guest"]) })).collect();
    let waiting: Vec<Value> = l("waiting").iter().map(guest).filter(|g| !g.is_null()).collect();
    json!({ "channels": on, "waiting": waiting })
}

pub(super) async fn calls(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || {
        let v = behalf::by(&s, &me, CALL, Method::GET, "/api/state", None).ok();
        Json(v.and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map_or(Value::Null, |v| shown(&v)))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Place {
    guest: String,
    ch: u8,
}

pub(super) async fn place(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Place>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || {
        let body = json!({ "guest": b.guest, "ch": b.ch });
        behalf::by(&s, &me, CALL, Method::POST, "/api/place", Some(body)).map_err(bad)?;
        tracing::info!("studios : un invité placé sur Call {} par {}", b.ch, me.username);
        Ok(Json(json!({ "ok": true })))
    })
    .await?
}

pub(super) async fn snap(State(s): State<Shared>, CurrentUser(me): CurrentUser, Path(guest): Path<String>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let none = || (StatusCode::NOT_FOUND, "no picture".to_string());
    if !valid_id(&guest) {
        return Err(none());
    }
    let b = blocking(move || behalf::by(&s, &me, CALL, Method::GET, &format!("/api/guests/{guest}/snap"), None)).await?.map_err(|_| none())?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_shows_of_call() {
        let v = json!({
            "channels": [{ "n": 1, "guest": { "id": "a", "name": "Ann", "token": "secret" } }, { "n": 2, "guest": null }],
            "waiting": [{ "id": "b", "name": "Bo", "token": "secret" }], "invites": [1],
        });
        let want = json!({
            "channels": [{ "n": 1, "guest": { "id": "a", "name": "Ann" } }, { "n": 2, "guest": null }],
            "waiting": [{ "id": "b", "name": "Bo" }],
        });
        assert_eq!(shown(&v), want);
        assert_eq!(shown(&Value::Null), json!({ "channels": [], "waiting": [] }));
    }
}
