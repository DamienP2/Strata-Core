//! Les sources du serveur, pour les applis (Strata Probe, Multiview…) : tout ce qu'on peut lire en
//! MXL (entrées SDI, flux ST 2110 reçus ou envoyés, flux réseau, destinations, sources NDI et
//! AES67 du réseau, flux écrits par les autres applis), et l'état d'une source (réception IP,
//! PTP, flux réseau, timecode).
//!
//! Depuis la machine (les applis) ou un administrateur. Les applis voient les sources actives et
//! celles en veille (`flows::rule` : non reliées ; `standby` et `onDemand` à vrai), pas les
//! coupées (sauf avec `?all=1`, Probe) ; elles se nomment avec l'en-tête `X-Strata-App`. Lire une
//! source en veille (son état, son aperçu) la réveille (le Core la reçoit tant qu'on la lit) ; une
//! source coupée se lit sans se rallumer. Un administrateur active ou coupe une source (le garde-fou estime d'abord ce qu'elle coûtera), règle
//! ses plafonds et suit ce que prend chacune.
use axum::{
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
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
        .route("/api/sources/thumb.jpg", get(thumb))
        .route("/api/sources/enabled", put(set_enabled))
        .route("/api/sources/limits", put(set_limits))
        .route("/api/sources/usage", get(usage))
        .route("/api/sources/quotas", get(get_quotas))
}

fn allowed(peer: SocketAddr, headers: &HeaderMap, admin: bool) -> ApiResult<()> {
    if guard::this_machine(peer, headers) || admin {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the apps of this server".into()))
    }
}

/// Qui lit une source dont on regarde l'aperçu dans le Core (`quota::readers`).
pub const PREVIEW: &str = "aperçu";

/// Une source reçue à la demande : le Core la reçoit (NDI, AES67) quand on la regarde.
fn on_demand(key: &str) -> bool {
    key.starts_with("ndi-in/") || key.starts_with("aes67/")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListQ {
    all: Option<String>,
}

impl ListQ {
    fn all(&self) -> bool {
        self.all.as_deref().is_some_and(|a| a == "1" || a == "true")
    }
}

/// Les sources, avec ce qu'en dit la règle d'activation : toutes quand on le demande (`?all=1`),
/// sinon les actives et celles en veille (les mêmes pour toutes les applis).
fn visible(s: &crate::state::AppState, all: bool) -> (Vec<sources::Source>, crate::flows::Decisions) {
    let rule = crate::flows::decisions(s);
    let list = sources::sources(s).into_iter().filter(|x| all || offered(&rule, x)).collect();
    (list, rule)
}

/// Une source que voient les applis : pas coupée (un récepteur débranché par NMOS reste, montré
/// « Non connecté »).
fn offered(rule: &crate::flows::Decisions, x: &sources::Source) -> bool {
    x.disconnected || !matches!(rule.get(&x.key), Some(crate::flows::rule::Decision::Off(_)))
}

/// L'état d'une source, comme dans le Routage (`active`, `standby`, `warming`, `fault`, `off`) ; le
/// flux d'une appli où rien ne s'écrit (pas encore créé, ou un player au noir) est en veille, et
/// redevient actif dès qu'il reprend.
fn state_of(s: &crate::state::AppState, mxl: Option<&strata_mxl::Mxl>, rule: &crate::flows::Decisions, src: &sources::Source) -> crate::flows::graph::St {
    let flow = src.video.as_deref().or(src.audio.first().map(String::as_str)).filter(|_| src.way != "in");
    if let Some(flow) = flow {
        if !mxl.is_some_and(|m| sources::written::fresh(m, sources::flow_of(flow), src.video.is_some())) {
            return crate::flows::graph::St::Standby;
        }
    }
    let (st, cause) = crate::flows::graph::source_state(rule.get(&src.key), crate::manage::run_state(s, src).0);
    crate::flows::graph::offline(src, st, cause).0
}

/// Le protocole d'un flux réseau (`srt`, `hls`, `udp`…), d'après son adresse.
fn protocol_of(url: &str) -> Option<&'static str> {
    crate::streams::scheme(url.trim()).map(|p| if p.starts_with("http") { "hls" } else { p })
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
    let all = q.all();
    let v = blocking(move || {
        // Les plugins qui la lisent : pour les pages Flux (un administrateur).
        let readers = if admin { sources::quota::readers() } else { Default::default() };
        let (visible, decisions) = visible(&s2, all);
        let mxl = crate::hardware::mxl_of(&s2);
        let streams = crate::streams::StreamsConfig::load(&s2.data_dir);
        let list: Vec<Value> = visible
            .into_iter()
            .map(|src| {
                let standby = decisions.get(&src.key) == Some(&crate::flows::rule::Decision::Standby);
                let mut v = json!(src);
                // En veille : offerte comme active, reçue à la demande (la lire la réveille).
                if standby && !(admin && all) {
                    v["enabled"] = json!(true);
                }
                v["onDemand"] = json!(on_demand(&src.key) || standby);
                v["standby"] = json!(standby);
                v["state"] = json!(state_of(&s2, mxl.as_deref(), &decisions, &src));
                let url = src.key.strip_prefix("stream-in/").and_then(|id| streams.inputs.iter().find(|i| i.id == id)).map(|i| i.url.as_str());
                if let Some(p) = url.and_then(protocol_of) {
                    v["protocol"] = json!(p);
                }
                v["keepActive"] = json!(crate::flows::graph::keep_active(&decisions, &src));
                if let Some(r) = readers.get(&src.key) {
                    v["usedBy"] = json!(r);
                }
                v
            })
            .collect();
        json!({ "sources": list, "mxl": mxl.map(|m| m.domain().display().to_string()) })
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Pick {
    source: String,
}

/// La source demandée, si celui qui demande la voit (`all` : même coupée) ; une appli qui se nomme
/// est comptée comme la lisant.
fn pick(s: &crate::state::AppState, headers: &HeaderMap, all: bool, key: &str) -> Result<sources::Source, (StatusCode, String)> {
    // Comme `visible`, sur la liste gardée une seconde.
    let app = sources::app_of(headers);
    let rule = crate::flows::decisions(s);
    let src = sources::recent(s)
        .iter()
        .find(|x| x.key == key && (all || offered(&rule, x)))
        .cloned()
        .ok_or((StatusCode::NOT_FOUND, "no such source, or it is off (Core › Sources)".to_string()))?;
    if let Some(app) = app {
        sources::quota::note_read(&app, key);
    }
    Ok(src)
}

async fn status(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<Pick>,
    Query(l): Query<ListQ>,
) -> ApiResult<Json<Value>> {
    let admin = user.is_some_and(|u| u.admin);
    allowed(peer, &headers, admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let src = pick(&s2, &headers, admin || l.all(), &q.source)?;
        sources::keep_receiving(&s2, &src);
        // Lue : en veille, elle se réveille.
        crate::flows::touch(&s2, &src);
        let mut v = json!({ "source": src, "ptp": s2.clock.read().ptp, "settling": false });
        if src.kind == "2110" || src.kind == "audio" {
            v["ip"] = sources::ip_view(&s2, &src);
        }
        if let Some(r) = s2.ondemand.status(&src.key) {
            v["receiver"] = json!(r);
        }
        // Une source d'appli : son écriture, vue par le Core (images/s, écrites, manquantes).
        if src.way == "app" {
            if let (Some(video), Some(mxl)) = (src.video.as_deref(), crate::hardware::mxl_of(&s2)) {
                v["receiver"] = json!(sources::written::status(mxl, &src.key, video, src.audio.first().map(String::as_str)));
            }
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
    Query(l): Query<crate::hardware::preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    let admin = user.is_some_and(|u| u.admin);
    allowed(peer, &headers, admin)?;
    crate::hardware::preview::answer(l.on(), move || {
        let src = pick(&s, &headers, admin, &q.source).map_err(|e| e.1)?;
        let video = src.video.clone().ok_or("no picture")?;
        if on_demand(&src.key) {
            sources::keep_receiving(&s, &src);
        }
        // Regardée dans le Core (sans appli qui se nomme) : l'aperçu la réveille le temps qu'on la
        // regarde (30 s après la dernière image demandée).
        if sources::app_of(&headers).is_none() && !on_demand(&src.key) {
            sources::quota::note_read(PREVIEW, &src.key);
        }
        crate::flows::touch(&s, &src);
        let mxl = crate::hardware::mxl_of(&s).ok_or("no MXL")?;
        s.previews.jpeg(&format!("source/{}", src.key), || crate::hardware::preview::Feed::Mxl { mxl, id: sources::flow_of(&video), reader: None, last: None })
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ThumbQ {
    /// Une source (sa clé).
    source: String,
    /// Une destination (son id) : l'image qu'elle envoie.
    dest: String,
}

/// Le flux vidéo que montre la vignette d'une source : le sien, si la règle la tient active ;
/// en veille, coupée ou sans image : aucun ([`wakes`] : regardée, une entrée en veille est reçue).
fn thumb_flow<'a>(src: &'a sources::Source, rule: &crate::flows::Decisions) -> Option<&'a str> {
    rule.runs(&src.key, src.enabled).then_some(src.video.as_deref()).flatten()
}

/// Le nom NDI d'une entrée NDI présente sur le réseau mais que le Core ne reçoit pas (non reliée).
fn idle_ndi<'a>(src: &'a sources::Source, rule: &crate::flows::Decisions) -> Option<&'a str> {
    src.key.strip_prefix(crate::hardware::ndi_in::KEY).filter(|_| !src.offline && !rule.runs(&src.key, src.enabled))
}

/// Une entrée que la vignette fait recevoir tant qu'on la regarde (30 s après la dernière image
/// demandée) : reliée ou non, une entrée se voit. Pas celles que la règle tient déjà active, ni une
/// coupée, ni NDI et AES67 (reçues à part).
fn wakes(src: &sources::Source, rule: &crate::flows::Decisions) -> bool {
    use crate::flows::rule::{Decision, Why};
    src.video.is_some() && !on_demand(&src.key) && matches!(rule.get(&src.key), Some(Decision::Standby | Decision::Active(Why::Read(_))))
}

/// Une vignette : l'image, ou pourquoi il n'y en a pas.
type Thumb = Result<std::sync::Arc<Vec<u8>>, String>;

/// Ce que montre la vignette d'une destination.
#[derive(Debug, PartialEq)]
enum Shown<'a> {
    /// L'image de la source qu'elle envoie (active).
    Source(&'a sources::Source),
    /// Le flux qu'un plugin écrit pour elle.
    Own(String),
}

/// La vignette d'une destination : le flux qu'un plugin écrit pour elle s'il l'écrit, sinon la
/// source qu'elle envoie quand celle-ci est active ; son seul, sans source ou source inactive : rien.
fn dest_thumb<'a>(d: &crate::dests::Dest, list: &'a [sources::Source], rule: &crate::flows::Decisions, writing: &dyn Fn(&str) -> bool) -> Option<Shown<'a>> {
    if d.audio_only {
        return None;
    }
    if !d.plugin.is_empty() && !d.own.is_empty() && writing(&d.own) {
        return Some(Shown::Own(d.own.clone()));
    }
    crate::flows::source_of(&d.source, list).filter(|src| thumb_flow(src, rule).is_some()).map(Shown::Source)
}

/// La vignette d'une source ou d'une destination dans les listes du Core (Entrées, Sorties) :
/// une image de ce qui tourne déjà, lue sans compter comme une lecture (la règle d'activation ne
/// la voit pas). Rien à montrer (en veille, coupée, pas d'image) : 204 ; inconnue : 404.
async fn thumb(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<ThumbQ>) -> ApiResult<axum::response::Response> {
    use crate::hardware::preview::Feed;
    require(me.admin)?;
    if q.source.is_empty() == q.dest.is_empty() {
        return Err(bad("a source or a destination"));
    }
    use axum::{http::header, response::IntoResponse};
    // Inconnue : Err(404) ; rien à montrer : Ok(Err).
    let unknown = |what: &str| (StatusCode::NOT_FOUND, what.to_string());
    let got = blocking(move || -> Result<Thumb, (StatusCode, String)> {
        let rule = crate::flows::decisions(&s);
        let list = sources::recent(&s);
        let mxl = crate::hardware::mxl_of(&s);
        let shown = if q.dest.is_empty() {
            Shown::Source(list.iter().find(|x| x.key == q.source).ok_or_else(|| unknown("no such source"))?)
        } else {
            let d = crate::dests::all(&s).into_iter().find(|d| d.id == q.dest).ok_or_else(|| unknown("no such destination"))?;
            let writing = |n: &str| mxl.as_ref().is_some_and(|m| m.is_active(sources::flow_of(n)));
            let Some(shown) = dest_thumb(&d, &list, &rule, &writing) else { return Ok(Err("nothing to show".into())) };
            shown
        };
        let (key, flow) = match shown {
            Shown::Own(flow) => (format!("dest/{}", q.dest), flow),
            Shown::Source(src) => {
                // Une entrée NDI en veille : son flux réduit, reçu tant qu'on regarde la liste.
                if let Some(name) = idle_ndi(src, &rule).filter(|_| q.dest.is_empty()) {
                    return Ok(s.previews.jpeg(&format!("ndi/{name}"), || Feed::Ndi(None, name.to_string())));
                }
                let woken = q.dest.is_empty() && wakes(src, &rule);
                if woken {
                    sources::quota::note_read(PREVIEW, &src.key);
                    crate::flows::touch(&s, src);
                }
                let flow = if woken { src.video.as_deref() } else { thumb_flow(src, &rule) };
                let Some(flow) = flow else { return Ok(Err("nothing to show".into())) };
                // Une entrée SDI captée sans MXL : son partage.
                if let (None, Some((card, n))) = (&mxl, src.key.strip_prefix("sdi/").and_then(|x| x.rsplit_once('/'))) {
                    let Some(path) = s.captures.share_of(card, n.parse().unwrap_or(0)) else { return Ok(Err("not captured".into())) };
                    return Ok(s.previews.jpeg(&format!("in/{card}/{n}"), || Feed::share(path)));
                }
                (format!("source/{}", src.key), flow.to_string())
            }
        };
        let Some(mxl) = mxl else { return Ok(Err("no MXL".into())) };
        Ok(s.previews.jpeg(&key, || Feed::Mxl { mxl, id: sources::flow_of(&flow), reader: None, last: None }))
    })
    .await??;
    Ok(match got {
        Ok(j) => ([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], (*j).clone()).into_response(),
        Err(_) => StatusCode::NO_CONTENT.into_response(),
    })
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
    let limits = sources::meta::shared(&s.data_dir).get(&src.key).map(|m| m.limits.clone()).unwrap_or_default();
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

/// Active ou coupe une source (un administrateur). Son interrupteur : allumée, elle est épinglée
/// (toujours active) ; coupée, elle suit la règle d'activation (`flows::rule` : active si reliée,
/// en veille sinon ; une entrée SDI ou en écoute coupée ne tourne pas).
async fn set_enabled(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(e): Json<Enable>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let user = me.username.clone();
    let v = blocking(move || set_switch(&s2, &e.key, e.enabled, e.force, &user)).await??;
    Ok(Json(v))
}

/// L'interrupteur d'une source (`force` : au-delà du garde-fou) ; aussi l'épingle de Flux ›
/// Routage. Rend ce que coûtera la source (`room`).
pub(crate) fn set_switch(s: &Shared, key: &str, enabled: bool, force: bool, user: &str) -> Result<Value, (StatusCode, String)> {
    let src = sources::sources(s).into_iter().find(|x| x.key == key).ok_or((StatusCode::NOT_FOUND, "no such source".to_string()))?;
    // La répartition appliquée (Réglages › Tests) : pas au-delà de la réserve de l'élément.
    if let (true, false, Some(el)) = (enabled, src.enabled, crate::loadtest::plan::element_of_source(&src.key)) {
        let n = crate::loadtest::plan::units_of(&sources::format_now(s, &src.key).unwrap_or_default()).ceil() as u32;
        crate::loadtest::plan::check_core(s, None, None, &[(el, n.max(1))])?;
    }
    let detail = if enabled && !src.enabled && !force { check_room(s, &src)? } else { json!({}) };
    let key = src.key.as_str();
    if sources::state_in_meta(key) {
        let sdp =
            if key.starts_with("aes67/") { s.sap.heard().into_iter().find(|h| format!("aes67/{}:{}", h.group, h.port) == key).map(|h| h.sdp) } else { None };
        sources::meta::update(&s.data_dir, key, |m| {
            m.enabled = (enabled != !sources::discovered(key)).then_some(enabled);
            if let Some(sdp) = sdp {
                m.sdp = sdp;
            }
            if !enabled {
                m.sdp.clear();
            }
        })
        .map_err(bad)?;
        // Coupée alors qu'elle n'est plus vue : elle est retirée (son libellé, son logo, ses
        // plafonds avec).
        if !enabled && key.starts_with("aes67/") && !sources::heard(s, key) {
            sources::meta::update(&s.data_dir, key, |m| *m = Default::default()).map_err(bad)?;
        }
        if key.starts_with("sdi/") {
            crate::hardware::reconcile_inputs(s);
        } else if enabled {
            sources::keep_receiving(s, &sources::Source { enabled: true, ..src.clone() });
        } else if !crate::flows::decisions(s).runs(key, false) {
            // Coupée et plus utilisée : plus reçue (reliée ou lue, elle reste : la règle).
            s.ondemand.keep_only(|k| k != key);
        }
    } else if let Some(id) = key.strip_prefix("stream-in/") {
        {
            let _w = crate::streams::write_lock();
            let mut cfg = crate::streams::StreamsConfig::load(&s.data_dir);
            let i = cfg.inputs.iter_mut().find(|i| i.id == id).ok_or(bad("no such network input"))?;
            i.enabled = enabled;
            cfg.save(&s.data_dir).map_err(bad)?;
        }
        crate::streams::reconcile(s);
    } else if let Some(id) = key.strip_prefix("pattern/") {
        {
            let _w = crate::patterns::write_lock();
            let mut cfg = crate::patterns::PatternsConfig::load(&s.data_dir);
            let g = cfg.generators.iter_mut().find(|g| g.id == id).ok_or(bad("no such test pattern"))?;
            g.enabled = enabled;
            cfg.save(&s.data_dir).map_err(|e| bad(e.to_string()))?;
        }
        crate::patterns::reconcile(s);
    } else {
        return Err(bad("this source is turned on and off where it is set (ST 2110, destinations, apps)"));
    }
    tracing::info!("source {key} {} par {user}", if enabled { "allumée" } else { "coupée" });
    Ok(json!({ "ok": true, "room": detail }))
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
        let given = sources::meta::shared(&s2.data_dir);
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

/// Ce que chaque appli prend et lit en ce moment (un administrateur).
async fn get_quotas(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let readers = sources::quota::readers();
    let mut reading: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (key, apps) in readers {
        for a in apps {
            reading.entry(a).or_default().push(key.clone());
        }
    }
    let cores: std::collections::BTreeMap<String, f32> =
        s.resources.now().map(|n| n.uses.into_iter().map(|u| (u.id, (u.cores * 100.0).round() / 100.0)).collect()).unwrap_or_default();
    Ok(Json(json!({ "reading": reading, "cores": cores })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flows::rule::{Decision, Why};

    fn src(key: &str, video: Option<&str>) -> sources::Source {
        sources::Source {
            key: key.into(),
            label: key.into(),
            name: key.into(),
            logo: None,
            kind: "2110",
            way: "in",
            video: video.map(Into::into),
            audio: vec![format!("{key}/audio")],
            data: None,
            enabled: true,
            relay: None,
            proxy: None,
            raw: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        }
    }

    fn dest(source: &str, plugin: &str) -> crate::dests::Dest {
        crate::dests::Dest {
            id: "sdi:c0/2".into(),
            kind: "sdi",
            name: "SDI 2".into(),
            plugin: plugin.into(),
            channel: String::new(),
            source: source.into(),
            enabled: true,
            audio_only: false,
            own: "sdi-out/c0/2".into(),
        }
    }

    #[test]
    fn a_thumbnail_shows_only_what_already_runs() {
        let list =
            vec![src("2110in/cam1", Some("2110/cam1")), src("2110in/cam2", Some("2110/cam2")), src("2110in/snd", None), src("2110in/cut", Some("2110/cut"))];
        let mut rule = crate::flows::Decisions::default();
        rule.map.insert("2110in/cam1".into(), Decision::Active(Why::Linked));
        rule.map.insert("2110in/cam2".into(), Decision::Standby);
        rule.map.insert("2110in/snd".into(), Decision::Active(Why::Linked));
        rule.map.insert("2110in/cut".into(), Decision::Off("coupée"));
        let flow = |k: &str| thumb_flow(list.iter().find(|x| x.key == k).unwrap(), &rule);
        assert_eq!(flow("2110in/cam1"), Some("2110/cam1"), "active: its picture");
        assert_eq!(flow("2110in/cam2"), None, "in standby: never woken for a thumbnail");
        assert_eq!(flow("2110in/snd"), None, "no picture");
        assert_eq!(flow("2110in/cut"), None, "cut");

        // Regardée, une entrée en veille est reçue, puis gardée tant qu'on la regarde.
        let wake = |k: &str| wakes(list.iter().find(|x| x.key == k).unwrap(), &rule);
        assert!(wake("2110in/cam2"), "standby");
        assert!(!wake("2110in/cam1"), "linked: already on");
        assert!(!wake("2110in/snd") && !wake("2110in/cut"));
        let mut read = rule.clone();
        read.map.insert("2110in/cam2".into(), Decision::Active(Why::Read(PREVIEW.into())));
        assert!(wakes(list.iter().find(|x| x.key == "2110in/cam2").unwrap(), &read), "kept while watched");

        // Une entrée NDI en veille : regardée à part, sauf absente du réseau.
        let ndi = src("ndi-in/PC (A)", Some("ndi-in/PC (A)"));
        rule.map.insert(ndi.key.clone(), Decision::Standby);
        assert_eq!(idle_ndi(&ndi, &rule), Some("PC (A)"));
        assert_eq!(idle_ndi(&sources::Source { offline: true, ..ndi.clone() }, &rule), None);
        assert_eq!(idle_ndi(&list[1], &rule), None, "not NDI");
        rule.map.insert(ndi.key.clone(), Decision::Active(Why::Linked));
        assert_eq!(idle_ndi(&ndi, &rule), None, "received: its flow");

        // Une sortie : l'image de sa source active, celle qu'un plugin écrit pour elle.
        let none = |_: &str| false;
        assert_eq!(dest_thumb(&dest("2110/cam1", ""), &list, &rule, &none), Some(Shown::Source(&list[0])));
        assert_eq!(dest_thumb(&dest("2110in/cam2", ""), &list, &rule, &none), None, "its source in standby");
        assert_eq!(dest_thumb(&dest("", ""), &list, &rule, &none), None, "no source");
        let writes = |n: &str| n == "sdi-out/c0/2";
        assert_eq!(dest_thumb(&dest("", "livecut"), &list, &rule, &writes), Some(Shown::Own("sdi-out/c0/2".into())));
        assert_eq!(dest_thumb(&dest("", "livecut"), &list, &rule, &none), None, "the plugin does not write it");
        assert_eq!(dest_thumb(&crate::dests::Dest { audio_only: true, ..dest("2110/cam1", "") }, &list, &rule, &none), None, "sound only");
    }
}
