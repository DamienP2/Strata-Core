//! Ce que la page des studios montre en direct : le niveau de ses micros, les invités de Strata Call, les habillages de
//! Strata Graphics, les voies de Strata Air, les modèles d'IA.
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
const GRAPHICS: &str = "graphics";
const AIR: &str = "air";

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

/// Lit chez un plugin, au nom de la personne ; None : il n'est pas là, ou refuse.
fn read(s: &Shared, me: &crate::auth::User, app: &str, path: &str) -> Option<Value> {
    behalf::by(s, me, app, Method::GET, path, None).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

/// D'un projet de Graphics, ce que montre la page : ses modèles et ses zones.
fn dress_of(id: &str, p: &Value) -> Value {
    let l = |k: &str| p[k].as_array().cloned().unwrap_or_default();
    let named = |x: &Value| Some((x["id"].as_str()?.to_string(), x["name"].as_str().unwrap_or_default().to_string()));
    let templates: Vec<Value> = l("templates").iter().filter_map(named).map(|(t, n)| json!({ "id": t, "name": n })).collect();
    let zones: Vec<Value> = l("zones").iter().filter_map(named).map(|(z, n)| json!({ "id": z, "name": n })).collect();
    json!({ "id": id, "name": p["name"], "templates": templates, "layers": zones })
}

/// Les canaux de Strata Graphics et les projets qui y sont chargés (`absent` : pas de Graphics).
pub(super) async fn graphics(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || {
        let Some(Value::Array(l)) = read(&s, &me, GRAPHICS, "/api/channels") else { return Json(json!({ "channels": [], "projects": [], "absent": true })) };
        let project = |c: &Value| c["projectId"].as_str().or(c["project_id"].as_str()).filter(|p| valid_name(p)).map(str::to_string);
        let channels: Vec<Value> = l.iter().map(|c| json!({ "id": c["id"], "name": c["name"], "project": project(c) })).collect();
        let mut seen = std::collections::BTreeSet::new();
        let loaded = l.iter().filter_map(project).filter(|p| seen.insert(p.clone()));
        let projects: Vec<Value> = loaded.filter_map(|p| read(&s, &me, GRAPHICS, &format!("/api/projects/{p}")).map(|v| dress_of(&p, &v))).collect();
        Json(json!({ "channels": channels, "projects": projects }))
    })
    .await
}

/// Un identifiant de Graphics, sans rien qui sorte de son adresse.
fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(super) async fn template(State(s): State<Shared>, CurrentUser(me): CurrentUser, Path((p, t)): Path<(String, String)>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let none = || (StatusCode::NOT_FOUND, "no picture".to_string());
    if !valid_name(&p) || !valid_name(&t) {
        return Err(none());
    }
    let path = format!("/api/projects/{p}/templates/{t}/thumbnail.png?w=480");
    let b = blocking(move || behalf::by(&s, &me, GRAPHICS, Method::GET, &path, None)).await?.map_err(|_| none())?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=60")], b))
}

/// D'Air, ce que montre la page : ses voies, ce qu'elles lisent ou enregistrent, ses profils.
fn air_of(v: &Value) -> Value {
    let l = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let channel = |c: &Value| {
        let clips: Vec<Value> = l(&c["playlist"]).iter().map(|i| json!({ "id": i["id"], "name": i["name"] })).collect();
        json!({ "id": c["id"], "kind": c["kind"], "name": c["name"], "source": c["source"], "codecs": c["codecs"], "clips": clips,
            "state": c["play"]["state"], "clip": c["play"]["clip"], "posMs": c["play"]["posMs"], "outMs": c["play"]["outMs"], "recording": !c["rec"]["clip"].is_null() })
    };
    let profile = |p: &Value| json!({ "id": p["id"], "name": p["name"], "spec": p["spec"] });
    json!({ "channels": l(&v["channels"]).iter().map(channel).collect::<Vec<_>>(), "profiles": l(&v["profiles"]).iter().map(profile).collect::<Vec<_>>() })
}

pub(super) async fn air(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || Json(read(&s, &me, AIR, "/api/state").map_or(Value::Null, |v| air_of(&v)))).await
}

/// Les modèles d'un service de Système › IA.
pub(super) async fn models(State(s): State<Shared>, CurrentUser(me): CurrentUser, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || crate::ai::models_of(&s, &id).map(|l| Json(json!({ "models": l }))).map_err(bad)).await?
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
    fn what_the_page_shows_of_graphics_and_air() {
        let p = json!({ "name": "Le Club", "templates": [{ "id": "t", "name": "Synthé", "layers": [1] }, { "name": "sans id" }], "zones": [{ "id": "lower", "name": "Bas" }] });
        assert_eq!(
            dress_of("p", &p),
            json!({ "id": "p", "name": "Le Club", "templates": [{ "id": "t", "name": "Synthé" }], "layers": [{ "id": "lower", "name": "Bas" }] })
        );
        let v = air_of(
            &json!({ "channels": [{ "id": "E", "kind": "recorder", "source": "sdi/1", "rec": { "clip": "x" }, "playlist": [] }], "profiles": [{ "id": "profile:a", "name": "XDCAM", "parts": {} }] }),
        );
        assert_eq!((&v["channels"][0]["recording"], &v["profiles"][0]["name"]), (&json!(true), &json!("XDCAM")));
        assert!(valid_name("p-1_a") && !valid_name("../x") && !valid_name("a/b") && !valid_name(""));
    }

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
