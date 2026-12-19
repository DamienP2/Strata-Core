//! Le garde-fou des ressources, le même pour toutes les applis (Santé › Ressources) : au-delà de ces
//! limites, une appli refuse ce qu'on lance à la main (un enregistrement, un live) en disant
//! pourquoi ; ce qui tourne déjà continue. L'appli demande `GET /api/guard` avant de lancer.
//! Avant d'ouvrir une unité de plus (un canal, un invité : ses unités de test, Réglages › Tests),
//! elle demande `GET /api/guard?unit=<unité>&running=<ouvertes>` : quand la répartition est
//! appliquée, la réserve de l'unité est vérifiée aussi (`unit`, et `ok` faux avec la raison).
use axum::{
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{net::SocketAddr, path::Path};

use crate::{
    api::{bad, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    guard,
    state::{AppState, Shared},
};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Guard {
    pub enabled: bool,
    /// % de tous les processeurs.
    pub max_cpu: u8,
    /// % de la mémoire.
    pub max_memory: u8,
    /// Mb/s envoyés par toutes les cartes réseau ; 0 : pas de limite.
    pub max_out_mbps: u32,
}

impl Default for Guard {
    fn default() -> Self {
        Guard { enabled: true, max_cpu: 90, max_memory: 90, max_out_mbps: 0 }
    }
}

fn path_of(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("guard.json")
}

pub fn load(data_dir: &Path) -> Guard {
    strata_core::files::read_json(&path_of(data_dir)).unwrap_or_default()
}

/// Ce qui dépasse, avec la mesure et la limite.
pub fn status(s: &AppState) -> Value {
    let g = load(&s.data_dir);
    let now = s.resources.now();
    let cpu = now.as_ref().map(|n| n.cpu).unwrap_or(0.0);
    let memory = now
        .as_ref()
        .map(|n| if n.mem_total > 0 { (n.mem_total.saturating_sub(n.mem_available)) as f32 * 100.0 / n.mem_total as f32 } else { 0.0 })
        .unwrap_or(0.0);
    let out = now.as_ref().map(|n| n.nets.iter().map(|x| x.tx).sum::<f64>() / 1e6).unwrap_or(0.0);
    let mut over = Vec::new();
    if g.enabled {
        if cpu > g.max_cpu as f32 {
            over.push(json!({ "what": "cpu", "value": cpu.round(), "max": g.max_cpu }));
        }
        if memory > g.max_memory as f32 {
            over.push(json!({ "what": "memory", "value": memory.round(), "max": g.max_memory }));
        }
        if g.max_out_mbps > 0 && out > g.max_out_mbps as f64 {
            over.push(json!({ "what": "out", "value": out.round(), "max": g.max_out_mbps }));
        }
    }
    json!({
        "enabled": g.enabled,
        "ok": over.is_empty(),
        "over": over,
        "cpu": cpu.round(),
        "memory": memory.round(),
        "outMbps": (out * 10.0).round() / 10.0,
        "limits": g,
    })
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/guard", get(get_status).put(put_guard))
}

/// Une unité qu'un plugin veut ouvrir : laquelle, combien il en a déjà ; le plugin est nommé par
/// `X-Strata-App` (ou `app`).
#[derive(Deserialize, Default)]
#[serde(default)]
struct Ask {
    unit: Option<String>,
    running: u32,
    app: Option<String>,
}

/// Pour les applis (depuis la machine) et toute personne connectée.
async fn get_status(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<Ask>,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some()) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let mut v = status(&s);
    if let Some(unit) = q.unit.filter(|u| !u.is_empty()) {
        let app = crate::sources::app_of(&headers).or(q.app).ok_or_else(|| bad("name the app (X-Strata-App)"))?;
        let u = crate::loadtest::plan::check_unit(&s, &app, &unit, q.running);
        if u["ok"] == false {
            v["ok"] = json!(false);
            if let Some(over) = v["over"].as_array_mut() {
                over.push(json!({ "what": "reserve", "unit": unit, "value": q.running + 1, "max": u["reserved"] }));
            }
            v["reason"] = u["reason"].clone();
        }
        v["unit"] = u;
    }
    Ok(Json(v))
}

async fn put_guard(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut g): Json<Guard>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    g.max_cpu = g.max_cpu.clamp(30, 100);
    g.max_memory = g.max_memory.clamp(30, 100);
    g.max_out_mbps = g.max_out_mbps.min(400_000);
    strata_core::files::write_json(&path_of(&s.data_dir), &g, false).map_err(|e| bad(format!("cannot save the guard: {e}")))?;
    tracing::info!("garde des ressources changée par {}", me.username);
    Ok(Json(status(&s)))
}
