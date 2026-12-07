//! Les sources du serveur, pour les applis (Strata Probe, Multiview…) : tout ce qu'on peut lire en
//! MXL (entrées SDI, flux ST 2110 reçus ou envoyés, flux réseau, destinations, sources NDI et
//! AES67 du réseau, flux écrits par les autres applis), et l'état d'une source (réception IP,
//! PTP, flux réseau, timecode).
//!
//! Depuis la machine (les applis) ou un administrateur. Les applis ne voient que les sources
//! actives (écrites en MXL en permanence), et seulement celles que leur quota permet ; elles se
//! nomment avec l'en-tête `X-Strata-App`. Un administrateur voit tout (`?all=1`), active ou coupe
//! une source (le garde-fou estime d'abord ce qu'elle coûtera), règle ses plafonds, suit ce que
//! prend chacune et fixe les quotas des applis.
use axum::{
    extract::{ConnectInfo, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    guard, sources,
    state::Shared,
};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/sources", get(list))
        .route("/api/sources/status", get(status))
        .route("/api/sources/meta", put(set_meta))
        .route("/api/sources/preview.jpg", get(preview))
        .route("/api/sources/enabled", put(set_enabled))
        .route("/api/sources/limits", put(set_limits))
        .route("/api/sources/usage", get(usage))
        .route("/api/sources/quotas", get(get_quotas).put(set_quota))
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

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListQ {
    all: Option<String>,
}

/// Les sources que voit celui qui demande : toutes pour un administrateur qui le demande
/// (`?all=1`), sinon les actives, et pour une appli qui se nomme, celles que son quota permet.
fn visible(s: &crate::state::AppState, headers: &HeaderMap, admin: bool, all: bool) -> Vec<sources::Source> {
    if admin && all {
        return sources::sources(s);
    }
    let mut v = sources::active(s);
    if let Some(app) = sources::app_of(headers) {
        let q = sources::quota::of(&s.data_dir, &app);
        v.retain(|x| q.allows(&x.key));
    }
    v
}

async fn list(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<ListQ>,
) -> ApiResult<Json<Value>> {
    let admin = user.is_some_and(|u| u.admin);
    allowed(peer, &headers, admin)?;
    let s2 = s.clone();
    let all = q.all.is_some_and(|a| a == "1" || a == "true");
    let v = blocking(move || {
        let list: Vec<Value> = visible(&s2, &headers, admin, all)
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

/// La source demandée, si celui qui demande la voit ; une appli qui se nomme est comptée comme
/// la lisant (son quota de sources).
fn pick(s: &crate::state::AppState, headers: &HeaderMap, admin: bool, key: &str) -> Result<sources::Source, (StatusCode, String)> {
    // Comme `visible` (un administrateur voit tout, les autres les sources actives, une appli
    // celles de son quota), sur la liste gardée une seconde.
    let app = sources::app_of(headers);
    let src = sources::recent(s)
        .iter()
        .find(|x| x.key == key && (admin || (x.enabled && app.as_ref().is_none_or(|a| sources::quota::of(&s.data_dir, a).allows(key)))))
        .cloned()
        .ok_or((StatusCode::NOT_FOUND, "no such source, or it is off (Core › Sources)".to_string()))?;
    if let Some(app) = app {
        sources::quota::note_read(&s.data_dir, &app, key).map_err(|e| (StatusCode::TOO_MANY_REQUESTS, e))?;
    }
    Ok(src)
}

async fn status(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<Pick>,
) -> ApiResult<Json<Value>> {
    let admin = user.is_some_and(|u| u.admin);
    allowed(peer, &headers, admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let src = pick(&s2, &headers, admin, &q.source)?;
        sources::keep_receiving(&s2, &src);
        let mut v = json!({ "source": src, "ptp": s2.clock.read().ptp, "settling": false });
        if src.kind == "2110" || src.kind == "audio" {
            v["ip"] = sources::ip_view(&s2, &src);
        }
        if let Some(r) = s2.ondemand.status(&src.key) {
            v["receiver"] = json!(r);
        }
        // Le relais encodé par le Core : qui le lit, avec quel encodeur.
        if let Some(r) = s2.relays.status(&src.key) {
            v["relayStatus"] = json!(r);
        }
        if let Some(id) = src.key.strip_prefix("stream-in/") {
            // Un flux réseau dont le Core sort l'aperçu : ce qu'il y voit et entend, sous la même
            // forme que pour une source qu'il encode.
            if let Some(st) = s2.streams.input_status(id).filter(|st| st.proxy) {
                let running = st.state == crate::streams::engine::State::Running;
                v["relayStatus"] =
                    json!({ "state": if running { "running" } else { "starting" }, "black": st.black, "frozen": st.frozen, "silent": st.silent });
            }
            let st = s2.streams.input_status(id);
            // La réception n'est pas encore stable (elle part, ou vient d'être relancée) : aux
            // applis de montrer « réception en cours » plutôt qu'une image qui va et vient.
            v["settling"] = json!(st.as_ref().is_none_or(crate::streams::engine::InputStatus::unsettled));
            v["stream"] = json!(st);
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

#[derive(Deserialize)]
struct GiveMeta {
    key: String,
    #[serde(flatten)]
    meta: sources::meta::Meta,
}

/// Donne un libellé et un logo à une source (un administrateur) : les applis les reprennent.
async fn set_meta(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(g): Json<GiveMeta>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if g.key.is_empty() || g.key.len() > 512 {
        return Err(bad("no source"));
    }
    let s2 = s.clone();
    blocking(move || sources::meta::set(&s2.data_dir, &g.key, g.meta).map_err(bad)).await??;
    Ok(Json(json!({ "ok": true })))
}

/// L'image d'une source, même quand personne ne l'enregistre (une vignette dans les applis) :
/// lue dans son flux MXL, petite, partagée entre ceux qui la demandent.
async fn preview(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<Pick>,
) -> ApiResult<impl IntoResponse> {
    let admin = user.is_some_and(|u| u.admin);
    allowed(peer, &headers, admin)?;
    let s2 = s.clone();
    let j = blocking(move || {
        let src = pick(&s2, &headers, admin, &q.source).map_err(|e| e.1)?;
        let video = src.video.clone().ok_or("no picture")?;
        if on_demand(&src.key) {
            sources::keep_receiving(&s2, &src);
        }
        let mxl = crate::hardware::mxl_of(&s2).ok_or("no MXL")?;
        s2.previews.jpeg(&format!("source/{}", src.key), || crate::hardware::preview::Feed::Mxl { mxl, id: sources::flow_of(&video), reader: None, last: None })
    })
    .await?
    .map_err(|e: String| (StatusCode::NOT_FOUND, e))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], (*j).clone()))
}

#[derive(Deserialize)]
struct Enable {
    key: String,
    enabled: bool,
    /// Activer même au-delà du garde-fou.
    #[serde(default)]
    force: bool,
}

/// Le garde-fou à l'activation : ce que la source coûtera, ajouté à ce que prend la machine,
/// comparé à ses limites (Santé › Ressources). Refusé (409) avec le détail au-delà.
fn check_room(s: &crate::state::AppState, src: &sources::Source) -> Result<Value, (StatusCode, String)> {
    let limits = sources::meta::load(&s.data_dir).get(&src.key).map(|m| m.limits.clone()).unwrap_or_default();
    let cost = sources::cost_of(s, src, &limits);
    let g = crate::appguard::load(&s.data_dir);
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    let now = s.resources.now();
    let cpu = now.as_ref().map(|x| x.cpu).unwrap_or(0.0);
    let cpu_after = cpu + cost.cores * 100.0 / n;
    let (used, total) = now.as_ref().map(|x| (x.mem_total.saturating_sub(x.mem_available), x.mem_total)).unwrap_or((0, 0));
    let mem_after = if total > 0 { (used + cost.memory_mb as u64 * 1_048_576) as f32 * 100.0 / total as f32 } else { 0.0 };
    let detail = json!({ "cost": cost, "cpu": cpu.round(), "cpuAfter": cpu_after.round(), "maxCpu": g.max_cpu, "memoryAfter": mem_after.round(), "maxMemory": g.max_memory });
    if g.enabled && (cpu_after > g.max_cpu as f32 || mem_after > g.max_memory as f32) {
        let what = if cpu_after > g.max_cpu as f32 {
            format!("the processors would reach {}% (limit {}%)", cpu_after.round(), g.max_cpu)
        } else {
            format!("the memory would reach {}% (limit {}%)", mem_after.round(), g.max_memory)
        };
        return Err((StatusCode::CONFLICT, format!("not enough room for this source: {what}")));
    }
    Ok(detail)
}

/// Active ou coupe une source (un administrateur). Une source active est écrite en MXL en
/// permanence et offerte aux applis ; coupée, elle n'existe plus pour elles.
async fn set_enabled(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(e): Json<Enable>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let user = me.username.clone();
    let v = blocking(move || {
        let src = sources::sources(&s2).into_iter().find(|x| x.key == e.key).ok_or((StatusCode::NOT_FOUND, "no such source".to_string()))?;
        let detail = if e.enabled && !src.enabled && !e.force { check_room(&s2, &src)? } else { json!({}) };
        let key = src.key.as_str();
        if sources::state_in_meta(key) {
            let sdp = if key.starts_with("aes67/") {
                s2.sap.heard().into_iter().find(|h| format!("aes67/{}:{}", h.group, h.port) == key).map(|h| h.sdp)
            } else {
                None
            };
            sources::meta::update(&s2.data_dir, key, |m| {
                m.enabled = (e.enabled != !sources::discovered(key)).then_some(e.enabled);
                if let Some(sdp) = sdp {
                    m.sdp = sdp;
                }
                if !e.enabled {
                    m.sdp.clear();
                }
            })
            .map_err(bad)?;
            // Coupée alors qu'elle n'est plus vue : elle est retirée (son libellé, son logo, ses
            // plafonds avec).
            if !e.enabled && sources::discovered(key) && !sources::seen(&s2, key) {
                sources::meta::update(&s2.data_dir, key, |m| *m = Default::default()).map_err(bad)?;
            }
            if key.starts_with("sdi/") {
                crate::hardware::reconcile_inputs(&s2);
            } else if e.enabled {
                sources::keep_receiving(&s2, &sources::Source { enabled: true, ..src.clone() });
            } else {
                s2.ondemand.keep_only(|k| k != key);
            }
        } else if let Some(id) = key.strip_prefix("stream-in/") {
            let mut cfg = crate::streams::StreamsConfig::load(&s2.data_dir);
            let i = cfg.inputs.iter_mut().find(|i| i.id == id).ok_or(bad("no such network input"))?;
            i.enabled = e.enabled;
            cfg.save(&s2.data_dir).map_err(bad)?;
            crate::streams::reconcile(&s2);
        } else if let Some(id) = key.strip_prefix("pattern/") {
            let mut cfg = crate::patterns::PatternsConfig::load(&s2.data_dir);
            let g = cfg.generators.iter_mut().find(|g| g.id == id).ok_or(bad("no such test pattern"))?;
            g.enabled = e.enabled;
            cfg.save(&s2.data_dir).map_err(|e| bad(e.to_string()))?;
            crate::patterns::reconcile(&s2);
        } else {
            return Err(bad("this source is turned on and off where it is set (ST 2110, destinations, apps)"));
        }
        tracing::info!("source {key} {} by {user}", if e.enabled { "on" } else { "off" });
        Ok::<_, (StatusCode, String)>(json!({ "ok": true, "room": detail }))
    })
    .await??;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct GiveLimits {
    key: String,
    limits: sources::meta::Limits,
}

/// Les plafonds d'une source (un administrateur) : appliqués aussitôt (sa réception relancée).
async fn set_limits(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(g): Json<GiveLimits>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    g.limits.check().map_err(bad)?;
    let s2 = s.clone();
    blocking(move || {
        let src = sources::sources(&s2).into_iter().find(|x| x.key == g.key).ok_or((StatusCode::NOT_FOUND, "no such source".to_string()))?;
        sources::meta::update(&s2.data_dir, &src.key, |m| m.limits = g.limits).map_err(bad)?;
        if src.key.starts_with("stream-in/") {
            crate::streams::reconcile(&s2);
        } else if sources::discovered(&src.key) && src.enabled {
            sources::keep_receiving(&s2, &src);
        }
        Ok::<_, (StatusCode, String)>(())
    })
    .await??;
    Ok(Json(json!({ "ok": true })))
}

/// Ce que prend chaque source (un administrateur) : mesuré (cœurs) quand elle tourne, estimé
/// sinon ; ses plafonds ; les applis qui la lisent ; et la machine.
async fn usage(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let measured = sources::usage::cores();
        let readers = sources::quota::readers();
        let given = sources::meta::load(&s2.data_dir);
        let list: Vec<Value> = sources::sources(&s2)
            .into_iter()
            .filter(|x| x.way == "in")
            .map(|x| {
                let limits = given.get(&x.key).map(|m| m.limits.clone()).unwrap_or_default();
                json!({
                    "key": x.key,
                    "label": x.label,
                    "kind": x.kind,
                    "enabled": x.enabled,
                    "onDemand": on_demand(&x.key),
                    "format": sources::format_now(&s2, &x.key),
                    "cores": measured.get(&x.key).map(|c| (c * 100.0).round() / 100.0),
                    "estimate": sources::cost_of(&s2, &x, &limits),
                    "limits": limits,
                    "apps": readers.get(&x.key).cloned().unwrap_or_default(),
                })
            })
            .collect();
        let now = s2.resources.now();
        json!({
            "sources": list,
            "machine": {
                "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
                "cpu": now.as_ref().map(|n| n.cpu.round()),
                "memTotal": now.as_ref().map(|n| n.mem_total),
                "memAvailable": now.as_ref().map(|n| n.mem_available),
            },
            "guard": crate::appguard::load(&s2.data_dir),
        })
    })
    .await?;
    Ok(Json(v))
}

/// Les quotas des applis (un administrateur), avec ce que chacune prend et lit en ce moment.
async fn get_quotas(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let quotas = sources::quota::load(&s.data_dir);
    let readers = sources::quota::readers();
    let mut reading: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (key, apps) in readers {
        for a in apps {
            reading.entry(a).or_default().push(key.clone());
        }
    }
    let cores: std::collections::BTreeMap<String, f32> =
        s.resources.now().map(|n| n.uses.into_iter().map(|u| (u.id, (u.cores * 100.0).round() / 100.0)).collect()).unwrap_or_default();
    Ok(Json(json!({ "quotas": quotas, "reading": reading, "cores": cores })))
}

#[derive(Deserialize)]
struct GiveQuota {
    app: String,
    #[serde(flatten)]
    quota: sources::quota::Quota,
}

async fn set_quota(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(g): Json<GiveQuota>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if g.app.is_empty() || g.app.len() > 64 || !g.app.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err(bad("no app"));
    }
    sources::quota::set(&s.data_dir, &g.app, g.quota).map_err(bad)?;
    tracing::info!("sources quota of {} changed by {}", g.app, me.username);
    Ok(Json(json!({ "ok": true })))
}
