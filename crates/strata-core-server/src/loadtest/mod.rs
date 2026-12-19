//! Réglages › Système › Tests : ce que coûte une unité de chaque élément (un flux du Core, une
//! unité déclarée par un plugin) sur chaque ressource du serveur (processeurs, mémoire, encodeur
//! et décodeur GPU, réseau, disque), mesuré par des tests ; la répartition (une réserve par
//! élément) et, appliquée, le refus de ce qui la dépasse (`plan`).
pub mod plan;
pub mod run;

use std::collections::BTreeMap;

use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    state::{AppState, Shared},
};

/// Ce que vaut 100 % de chaque ressource.
pub struct Caps {
    cores: f64,
    memory: f64,
    encoders: f64,
    decoders: f64,
    /// Les réseaux comptés : (id de la ressource, b/s), et si ce sont les ports média.
    nets: Vec<(String, f64)>,
    media: bool,
    /// En 2022-7, un flux passe par les deux ports média.
    redundant: bool,
    disk: Option<f64>,
}

impl Caps {
    pub fn of(s: &AppState, r: Option<&run::Results>) -> Caps {
        let m = r.map(|r| r.machine.clone()).unwrap_or_default();
        let now = s.resources.now();
        let cores = if m.cores > 0 { m.cores as f64 } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64 };
        let memory = now.as_ref().map(|n| n.mem_total).filter(|v| *v > 0).unwrap_or(m.memory) as f64;
        let hw = crate::hardware::HardwareConfig::load(&s.data_dir);
        let media: Vec<&str> = [hw.network.media1.as_str(), hw.network.media2.as_str()].into_iter().filter(|n| !n.is_empty()).collect();
        let nics = crate::hardware::net::nics();
        let speed = |name: &str| nics.iter().find(|c| c.name == name).and_then(|c| c.speed).map(|v| v as f64 * 1e6);
        let nets: Vec<(String, f64)> = if media.is_empty() {
            let total: f64 = nics.iter().filter(|c| c.kind != Some("virtual")).filter_map(|c| c.speed).map(|v| v as f64 * 1e6).sum();
            vec![("net".to_string(), total)]
        } else {
            media.iter().enumerate().map(|(i, n)| (format!("net{}", i + 1), speed(n).unwrap_or(0.0))).collect()
        };
        Caps {
            cores,
            memory,
            encoders: m.encoders as f64,
            decoders: m.decoders as f64,
            media: !media.is_empty(),
            redundant: hw.network.media_mode == crate::hardware::MediaMode::Redundant,
            nets,
            disk: m.disk_write,
        }
    }

    /// Les ressources, dans l'ordre des colonnes.
    pub fn ids(&self) -> Vec<String> {
        let mut v: Vec<String> = ["cpu", "mem", "enc", "dec"].map(String::from).to_vec();
        v.extend(self.nets.iter().map(|(id, _)| id.clone()));
        v.push("disk".into());
        v
    }

    /// La part de chaque ressource prise par une unité (%), pour ce qui est mesuré.
    pub fn shares(&self, m: &run::Measure) -> BTreeMap<String, f32> {
        let mut out = BTreeMap::new();
        let mut put = |k: &str, v: f64| {
            if v.is_finite() {
                out.insert(k.to_string(), ((v * 100.0).round() / 100.0) as f32);
            }
        };
        if let Some(c) = m.cores {
            put("cpu", c as f64 / self.cores * 100.0);
        }
        if let (Some(b), true) = (m.memory, self.memory > 0.0) {
            put("mem", b / self.memory * 100.0);
        }
        if let (Some(e), true) = (m.encoder, self.encoders > 0.0) {
            put("enc", e as f64 / self.encoders);
        }
        if let (Some(d), true) = (m.decoder, self.decoders > 0.0) {
            put("dec", d as f64 / self.decoders);
        }
        if let Some(n) = m.net {
            if self.media == m.media {
                let split = if m.media && !self.redundant { self.nets.len().max(1) as f64 } else { 1.0 };
                for (id, cap) in &self.nets {
                    if *cap > 0.0 {
                        put(id, n / split / cap * 100.0);
                    }
                }
            }
        }
        if let (Some(d), Some(cap)) = (m.disk, self.disk) {
            put("disk", d / cap * 100.0);
        }
        out
    }
}

/// Le plus d'unités qu'un élément tient seul dans la marge.
fn max_alone(shares: &BTreeMap<String, f32>) -> Option<u32> {
    shares.values().filter(|c| **c > 0.0).map(|c| (plan::MARGIN / c).floor() as u32).min()
}

/// Les éléments : ceux du Core (selon les fonctions actives), puis une ligne par unité de test
/// déclarée par un plugin actif.
fn elements(s: &AppState, caps: &Caps, res: Option<&run::Results>, p: &plan::Plan) -> Vec<Value> {
    let core = plan::core_now(s);
    let plugins = plan::plugins_now(s);
    let cost = |id: &str| res.and_then(|r| r.costs.get(id)).cloned();
    let mut out = Vec::new();
    for c in plan::CORE.iter().filter(|c| c.feature.is_none_or(|f| s.features.on(f))) {
        let m = cost(c.id);
        let shares = m.as_ref().map(|m| caps.shares(m)).unwrap_or_default();
        out.push(json!({
            "id": c.id, "group": "core", "name": c.name, "detail": c.detail, "icon": c.icon,
            "how": m.map(|m| m.how).unwrap_or_default(),
            "cost": shares, "maxAlone": max_alone(&shares),
            "reserved": p.reserve.get(c.id), "used": core.get(c.id).copied().unwrap_or(0),
        }));
    }
    for a in s.apps.list().into_iter().filter(|a| a.active) {
        let Some(t) = &a.manifest.tests else { continue };
        for u in &t.units {
            let id = format!("app/{}/{}", a.manifest.id, u.id);
            let m = cost(&id);
            let shares = m.as_ref().map(|m| caps.shares(m)).unwrap_or_default();
            out.push(json!({
                "id": id, "group": "plugins", "app": a.manifest.id, "name": a.manifest.name, "detail": u.name,
                "icon": if u.icon.is_empty() { a.manifest.icon.clone() } else { u.icon.clone() },
                "how": m.map(|m| m.how).unwrap_or_default(),
                "cost": shares, "maxAlone": max_alone(&shares),
                "reserved": p.reserve.get(&id), "used": plugins.get(&id).copied().unwrap_or(0),
            }));
        }
    }
    out
}

pub fn view(s: &AppState) -> Value {
    let res = run::load_results(&s.data_dir);
    let caps = Caps::of(s, res.as_ref());
    let p = plan::load(&s.data_dir);
    let now = s.resources.now();
    let m = res.as_ref().map(|r| r.machine.clone()).unwrap_or_default();
    let running = run::running();
    let (on_air, busy) = if running.is_some() { (0, 0) } else { (plan::on_air(s), plan::running(s)) };
    json!({
        "margin": plan::MARGIN,
        "last": res.as_ref().map(|r| json!({ "at": r.at, "mode": r.mode })),
        "run": running,
        "onAir": on_air,
        "busy": busy,
        "apply": p.apply,
        "resources": caps.ids(),
        "elements": elements(s, &caps, res.as_ref(), &p),
        "machine": {
            "cores": m.cores, "cpu": m.cpu, "free": now.as_ref().map(|n| (100.0 - n.cpu).max(0.0).round()),
            "memory": m.memory, "memoryBw": m.memory_bw, "huge": m.huge, "mxlCores": m.mxl_cores,
            "gpus": m.gpus, "diskWrite": m.disk_write, "diskRead": m.disk_read, "diskMount": m.disk_mount,
            "nets": m.nets, "sdi": m.sdi, "sdiModels": m.sdi_models,
        },
        "history": run::history(&s.data_dir),
        "simulated": run::simulated(),
    })
}

async fn get_view(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(blocking(move || view(&s)).await?))
}

#[derive(Deserialize)]
struct Start {
    mode: String,
    /// Lancer même si des entrées ou des plugins tournent (confirmé par l'utilisateur).
    #[serde(default)]
    force: bool,
}

async fn post_run(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Start>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || run::start(&s2, &b.mode, b.force)).await??;
    tracing::info!("essai lancé par {}", me.username);
    Ok(Json(blocking(move || view(&s)).await?))
}

async fn post_stop(CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(run::stop).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PlanBody {
    apply: Option<bool>,
    /// Les réserves changées ; `null` : sans limite.
    #[serde(default)]
    reserve: BTreeMap<String, Option<u32>>,
}

async fn put_plan(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<PlanBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let mut p = plan::load(&s2.data_dir);
        if let Some(a) = b.apply {
            p.apply = a;
        }
        for (k, n) in b.reserve {
            if k.len() > 120 {
                return Err(bad("unknown element"));
            }
            match n {
                Some(n) => p.reserve.insert(k, n.min(100_000)),
                None => p.reserve.remove(&k),
            };
        }
        plan::save(&s2.data_dir, &p).map_err(bad)?;
        Ok::<_, (StatusCode, String)>(view(&s2))
    })
    .await??;
    s.revs.bump("tests");
    tracing::info!("plan d'essai changé par {}", me.username);
    Ok(Json(v))
}

/// Conseiller : des réserves qui tiennent dans la marge sans descendre sous ce qui tourne,
/// enregistrées.
async fn post_advise(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let res = run::load_results(&s2.data_dir);
        let caps = Caps::of(&s2, res.as_ref());
        let mut p = plan::load(&s2.data_dir);
        let want: Vec<plan::Want> = elements(&s2, &caps, res.as_ref(), &p)
            .into_iter()
            .map(|e| plan::Want {
                id: e["id"].as_str().unwrap_or_default().to_string(),
                cost: e["cost"].as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()? as f32))).collect()).unwrap_or_default(),
                used: e["used"].as_u64().unwrap_or(0) as u32,
                reserved: e["reserved"].as_u64().map(|n| n as u32),
            })
            .collect();
        p.reserve.extend(plan::advise(&want, plan::MARGIN));
        plan::save(&s2.data_dir, &p).map_err(bad)?;
        Ok::<_, (StatusCode, String)>(view(&s2))
    })
    .await??;
    s.revs.bump("tests");
    Ok(Json(v))
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/tests", get(get_view))
        .route("/api/tests/run", post(post_run))
        .route("/api/tests/stop", post(post_stop))
        .route("/api/tests/plan", put(put_plan))
        .route("/api/tests/advise", post(post_advise))
}
