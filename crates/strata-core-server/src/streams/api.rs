//! L'API des flux réseau :
//!
//! - Réglages (administrateurs) : `GET/PUT /api/streams`, aperçus des entrées et des sorties.
//! - Applis (depuis la machine) : déclarer, changer, retirer leurs sorties
//!   (`/api/streams/app/outputs/:id`) ; l'appli écrit ensuite son flux MXL.
//! - HLS : `GET /hls/<sortie>/index.m3u8`, servi tel que la sortie l'écrit (sans session : un
//!   lecteur vidéo le lit).
//! - HTML5 : `GET /output/<adresse>` (la page, pour une source navigateur, comme les sorties HTML5
//!   de Strata Graphics) et `GET /live/<sortie>/stream.mp4` (le flux en MP4 fragmenté), sans
//!   session non plus.
use axum::{
    extract::{ConnectInfo, Path as UrlPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;

use super::{audio_of, input_flow, output_flow, Destination, OutputCfg, StreamsConfig};
use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    guard,
    hardware::{mxl_of, preview},
    state::Shared,
};

/// Une clé de diffusion n'est jamais renvoyée : ce masque la remplace (et la garde à l'écriture).
pub const MASK: &str = "••••••••";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/streams", get(read).put(write))
        .route("/api/streams/inputs/{id}/preview.jpg", get(input_preview))
        .route("/api/streams/outputs/{id}/preview.jpg", get(output_preview))
        .route("/api/streams/hls-variants", get(hls_variants))
        .route("/api/streams/probe.jpg", post(probe))
        .route("/api/streams/app/outputs", get(app_list))
        .route("/api/streams/app/outputs/{id}", post(app_put).delete(app_delete))
        .route("/api/apps/{app}/destinations", get(dest_list))
        .route("/api/apps/{app}/destinations/{id}/start", post(dest_start))
        .route("/api/apps/{app}/destinations/{id}/stop", post(dest_stop))
        .route("/hls/{id}/{file}", get(hls))
        .route("/output/{*path}", get(output_page))
        .route("/live/output.js", get(output_js))
        .route("/live/{id}/stream.mp4", get(live_stream))
}

/// L'adresse d'une destination servie par le Core (HLS, HTML5).
fn served_url(o: &OutputCfg) -> Value {
    match o.url.as_str() {
        "hls" => json!(format!("/hls/{}/index.m3u8", o.id)),
        "html5" => json!(format!("/output/{}", if o.path.is_empty() { &o.id } else { &o.path })),
        _ => Value::Null,
    }
}

fn mxl_id(name: &str) -> String {
    strata_mxl::flow_id(name).to_string()
}

/// Les réglages et l'état, clés masquées.
fn view(s: &Shared, cfg: &StreamsConfig) -> Value {
    let inputs: Vec<Value> = cfg
        .inputs
        .iter()
        .map(|i| {
            let mut shown = i.clone();
            shown.opts.mask(MASK);
            let mut v = serde_json::to_value(&shown).unwrap_or_default();
            v["mxlFlow"] = json!(mxl_id(&input_flow(&i.id)));
            v["audioFlow"] = json!(mxl_id(&audio_of(&input_flow(&i.id))));
            v["relayUrl"] = if i.relay && i.relay_port != 0 { json!(format!("tcp://127.0.0.1:{}", i.relay_port)) } else { Value::Null };
            v["status"] = json!(s.streams.input_status(&i.id));
            v
        })
        .collect();
    let outputs: Vec<Value> = cfg
        .outputs
        .iter()
        .map(|o| {
            let mut o = o.clone();
            if !o.key.is_empty() {
                o.key = MASK.into();
            }
            o.opts.mask(MASK);
            let mut v = serde_json::to_value(&o).unwrap_or_default();
            let src = if o.source.trim().is_empty() { output_flow(&o.id) } else { o.source.clone() };
            v["mxlFlow"] = json!(mxl_id(&src));
            v["audioFlow"] = json!(mxl_id(&audio_of(&src)));
            v["servedUrl"] = served_url(&o);
            v["status"] = json!(s.streams.output_status(&o.id));
            v
        })
        .collect();
    let mut youtube = cfg.youtube.clone();
    youtube.mask(MASK);
    json!({
        "ffmpeg": s.streams.ffmpeg().ok(),
        "ytdlp": super::web::found(&s.data_dir),
        "youtube": youtube,
        "problem": s.streams.problem(),
        "inputs": inputs,
        "outputs": outputs,
        "sources": sources(s, cfg),
    })
}

/// Les flux du serveur qu'une sortie peut envoyer : mires, entrées réseau, SDI, ST 2110 reçus.
pub(crate) fn sources(s: &Shared, cfg: &StreamsConfig) -> Vec<Value> {
    let mut v: Vec<Value> = crate::patterns::PatternsConfig::load(&s.data_dir)
        .generators
        .iter()
        .filter(|g| g.enabled)
        .map(|g| json!({"flow": crate::patterns::flow(&g.id), "label": g.name, "kind": "pattern"}))
        .collect();
    v.extend(cfg.inputs.iter().map(|i| json!({"flow": input_flow(&i.id), "label": i.name, "kind": "stream"})));
    let hw = crate::hardware::HardwareConfig::load(&s.data_dir);
    for c in &hw.cards {
        for (n, k) in c.connectors.iter().enumerate() {
            if k.function == crate::hardware::Function::Input {
                let label = if k.name.is_empty() { format!("{} · SDI {}", c.name, n + 1) } else { format!("{} · SDI {} · {}", c.name, n + 1, k.name) };
                v.push(json!({"flow": format!("sdi/{}/{}", c.id, n + 1), "label": label, "kind": "sdi"}));
            }
        }
    }
    for f in hw.flows.iter().filter(|f| f.essence == crate::hardware::Essence::Video && f.direction == crate::hardware::Direction::Input) {
        v.push(json!({"flow": format!("2110/{}", f.id), "label": f.name, "kind": "2110"}));
    }
    // Le flux qu'une appli écrit pour une destination : envoyé aussi ailleurs.
    for o in cfg.outputs.iter().filter(|o| o.source.trim().is_empty()) {
        v.push(json!({"flow": output_flow(&o.id), "label": o.name, "kind": "app", "output": o.id}));
    }
    v
}

/// Pour les applis (`/api/hardware/shared`) : les entrées (flux MXL à lire, relais local du flux
/// d'origine) et les sorties (flux MXL à écrire), sans les adresses ni les clés.
pub fn shared(s: &crate::state::AppState) -> Value {
    let cfg = StreamsConfig::load(&s.data_dir);
    let inputs: Vec<Value> = cfg
        .inputs
        .iter()
        .filter(|i| i.enabled)
        .map(|i| {
            let st = s.streams.input_status(&i.id);
            json!({
                "id": i.id,
                "name": i.name,
                "mxlFlow": mxl_id(&input_flow(&i.id)),
                "audioFlow": mxl_id(&audio_of(&input_flow(&i.id))),
                "relay": if i.relay && i.relay_port != 0 { json!(format!("tcp://127.0.0.1:{}", i.relay_port)) } else { Value::Null },
                "format": st.as_ref().and_then(|x| x.format.clone()),
                "live": st.as_ref().is_some_and(|x| x.state == super::engine::State::Running),
            })
        })
        .collect();
    let outputs: Vec<Value> = cfg
        .outputs
        .iter()
        .filter(|o| o.enabled && o.source.trim().is_empty())
        .map(|o| {
            let st = s.streams.output_status(&o.id);
            json!({
                "id": o.id,
                "name": o.name,
                "app": o.app,
                "mxlFlow": mxl_id(&output_flow(&o.id)),
                "audioFlow": mxl_id(&audio_of(&output_flow(&o.id))),
                "format": st.as_ref().and_then(|x| x.format.clone()),
                "sending": st.as_ref().is_some_and(|x| x.state == super::engine::State::Running),
            })
        })
        .collect();
    json!({ "inputs": inputs, "outputs": outputs })
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        let cfg = StreamsConfig::load(&s2.data_dir);
        Json(view(&s2, &cfg))
    })
    .await
}

/// Les clés masquées reprennent leur valeur gardée.
fn keep_keys(new: &mut StreamsConfig, old: &StreamsConfig) {
    for o in &mut new.outputs {
        let before = old.outputs.iter().find(|x| x.id == o.id);
        if o.key == MASK {
            o.key = before.map(|x| x.key.clone()).unwrap_or_default();
        }
        o.opts.keep(before.map(|x| &x.opts), MASK);
    }
    for i in &mut new.inputs {
        let old_i = old.inputs.iter().find(|x| x.id == i.id);
        i.opts.keep(old_i.map(|x| &x.opts), MASK);
    }
}

/// Les sorties déclarées par les applis vivent avec elles : celles déclarées depuis l'ouverture de
/// la page sont gardées, celles retirées entre-temps ne reviennent pas.
fn keep_app_outputs(new: &mut StreamsConfig, old: &StreamsConfig) {
    new.outputs.retain(|o| o.app.is_none() || old.outputs.iter().any(|x| x.id == o.id));
    for o in old.outputs.iter().filter(|o| o.app.is_some()) {
        if !new.outputs.iter().any(|x| x.id == o.id) {
            new.outputs.push(o.clone());
        }
    }
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut cfg): Json<StreamsConfig>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        let _w = super::write_lock();
        let old = StreamsConfig::load(&s2.data_dir);
        cfg.split_old_outputs();
        keep_app_outputs(&mut cfg, &old);
        keep_keys(&mut cfg, &old);
        cfg.youtube.keep(&old.youtube, MASK);
        cfg.check().map_err(bad)?;
        crate::loadtest::plan::check_core(&s2, None, Some(&cfg), &[])?;
        cfg.save(&s2.data_dir).map_err(bad)?;
        tracing::info!("network streams set by {}", me.username);
        super::reconcile(&s2);
        Ok(Json(view(&s2, &cfg)))
    })
    .await?
}

fn jpeg(j: std::sync::Arc<Vec<u8>>) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], (*j).clone())
}

/// L'aperçu d'un flux MXL du serveur.
async fn mxl_preview(s: Shared, key: String, flow: String) -> ApiResult<impl IntoResponse> {
    let j = blocking(move || {
        let mxl = mxl_of(&s).ok_or("no MXL")?;
        s.previews.jpeg(&key, || preview::Feed::Mxl { mxl, id: strata_mxl::flow_id(&flow), reader: None, last: None })
    })
    .await?
    .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(jpeg(j))
}

async fn input_preview(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    mxl_preview(s, format!("stream-in/{id}"), input_flow(&id)).await
}

async fn output_preview(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let cfg = StreamsConfig::load(&s.data_dir);
    let o = cfg.outputs.iter().find(|o| o.id == id).ok_or((StatusCode::NOT_FOUND, "no such output".to_string()))?;
    let src = if o.source.trim().is_empty() { output_flow(&o.id) } else { o.source.clone() };
    mxl_preview(s, format!("stream-out/{id}"), src).await
}

// ---------- Les applis ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppOutput {
    app: String,
    #[serde(default)]
    name: String,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    format: String,
    /// Le flux MXL envoyé : vide, le sien (`stream-out/<appli>-<id>`) ; sinon un autre (celui
    /// d'une autre de ses destinations : le même flux envoyé à plusieurs endroits).
    #[serde(default)]
    source: String,
    #[serde(default)]
    video_kbps: Option<u32>,
    #[serde(default)]
    audio_kbps: Option<u32>,
    #[serde(default)]
    encoder: Option<String>,
    /// Où elle part : `rtmp://…`, `srt://…`, `udp://…`, `rtp://…`, `rist://…`, `hls`, `html5`.
    #[serde(default)]
    url: String,
    /// La clé de diffusion ; absente : la précédente.
    #[serde(default)]
    key: String,
    #[serde(default)]
    opts: super::ProtoOpts,
    /// L'ancien format (plusieurs destinations) : découpé en plusieurs sorties.
    #[serde(default)]
    destinations: Vec<Destination>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct AppQuery {
    app: String,
}

/// Une appli de ce serveur, active (depuis la machine, ou un administrateur).
fn app_allowed(s: &Shared, peer: SocketAddr, headers: &HeaderMap, admin: bool, app: &str) -> ApiResult<()> {
    if !(guard::this_machine(peer, headers) || admin) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    if !s.apps.get(app).is_some_and(|a| a.active) {
        return Err(bad(format!("no active app: {app}")));
    }
    Ok(())
}

/// L'identifiant d'une sortie d'appli : `<appli>-<id>`.
fn app_output_id(app: &str, id: &str) -> String {
    format!("{app}-{id}").to_ascii_lowercase()
}

fn app_view(s: &Shared, o: &OutputCfg) -> Value {
    json!({
        "id": o.id,
        "name": o.name,
        "enabled": o.enabled,
        "mxlFlow": mxl_id(&output_flow(&o.id)),
        "audioFlow": mxl_id(&audio_of(&output_flow(&o.id))),
        "url": super::redacted(&o.url),
        "servedUrl": served_url(o),
        "status": s.streams.output_status(&o.id),
    })
}

#[derive(Deserialize)]
struct UrlQuery {
    url: String,
}

/// Les variantes d'un master playlist HLS (pour choisir celle à recevoir).
#[derive(Deserialize)]
struct Probe {
    url: String,
    #[serde(default)]
    opts: super::ProtoOpts,
}

/// Une image d'une source pas encore créée (l'aperçu de la fenêtre de création).
async fn probe(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(p): Json<Probe>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    if p.url.trim().is_empty() || !p.url.contains("://") {
        return Err(bad("an address"));
    }
    let dir = s.data_dir.clone();
    let jpeg = blocking(move || super::probe::still(&dir, p.url.trim(), &p.opts)).await?.map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], jpeg))
}

async fn hls_variants(CurrentUser(me): CurrentUser, Query(q): Query<UrlQuery>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if !q.url.starts_with("http://") && !q.url.starts_with("https://") {
        return Err(bad("an http(s) address"));
    }
    let list = blocking(move || super::hls::variants(&q.url)).await?.map_err(bad)?;
    Ok(Json(json!({ "variants": list })))
}

async fn app_list(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<AppQuery>,
) -> ApiResult<Json<Value>> {
    app_allowed(&s, peer, &headers, user.is_some_and(|u| u.admin), &q.app)?;
    let cfg = StreamsConfig::load(&s.data_dir);
    let list: Vec<Value> = cfg.outputs.iter().filter(|o| o.app.as_deref() == Some(q.app.as_str())).map(|o| app_view(&s, o)).collect();
    Ok(Json(json!({ "outputs": list })))
}

/// Déclare (ou change) une sortie de l'appli. Une clé absente garde la précédente.
async fn app_put(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<AppOutput>,
) -> ApiResult<Json<Value>> {
    app_allowed(&s, peer, &headers, user.is_some_and(|u| u.admin), &b.app)?;
    let s2 = s.clone();
    blocking(move || {
        let _w = super::write_lock();
        let mut cfg = StreamsConfig::load(&s2.data_dir);
        let old = cfg.clone();
        let oid = app_output_id(&b.app, &id);
        if let Some(o) = cfg.outputs.iter().find(|o| o.id == oid) {
            if o.app.as_deref() != Some(b.app.as_str()) {
                return Err(bad(format!("the output {oid} belongs to someone else")));
            }
        }
        let mut o = OutputCfg {
            id: oid.clone(),
            name: if b.name.trim().is_empty() { id.clone() } else { b.name.clone() },
            enabled: b.enabled,
            format: b.format.clone(),
            source: b.source.trim().to_string(),
            url: b.url.clone(),
            key: if b.key.is_empty() { MASK.into() } else { b.key.clone() },
            opts: b.opts.clone(),
            destinations: b.destinations.clone(),
            app: Some(b.app.clone()),
            ..OutputCfg::default()
        };
        if let Some(k) = b.video_kbps {
            o.video_kbps = k;
        }
        if let Some(k) = b.audio_kbps {
            o.audio_kbps = k;
        }
        if let Some(e) = &b.encoder {
            o.encoder = e.clone();
        }
        // Une clé non redonnée : la précédente.
        for d in &mut o.destinations {
            if d.key.is_empty() {
                d.key = MASK.into();
            }
        }
        // L'ancien format redonné : ses sorties découpées la fois d'avant sont remplacées.
        if o.destinations.len() > 1 {
            let tail = format!("{oid}-");
            cfg.outputs.retain(|x| !(x.app.as_deref() == Some(b.app.as_str()) && x.id.starts_with(&tail)));
        }
        match cfg.outputs.iter_mut().find(|x| x.id == oid) {
            Some(x) => *x = o,
            None => cfg.outputs.push(o),
        }
        cfg.split_old_outputs();
        keep_keys(&mut cfg, &old);
        cfg.check().map_err(bad)?;
        crate::loadtest::plan::check_core(&s2, None, Some(&cfg), &[])?;
        cfg.save(&s2.data_dir).map_err(bad)?;
        super::reconcile(&s2);
        let o = cfg.outputs.iter().find(|x| x.id == oid).cloned().unwrap_or_default();
        Ok(Json(app_view(&s2, &o)))
    })
    .await?
}

async fn app_delete(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath(id): UrlPath<String>,
    Query(q): Query<AppQuery>,
) -> ApiResult<Json<Value>> {
    app_allowed(&s, peer, &headers, user.is_some_and(|u| u.admin), &q.app)?;
    let s2 = s.clone();
    blocking(move || {
        let _w = super::write_lock();
        let mut cfg = StreamsConfig::load(&s2.data_dir);
        let oid = app_output_id(&q.app, &id);
        let before = cfg.outputs.len();
        cfg.outputs.retain(|o| !(o.id == oid && o.app.as_deref() == Some(q.app.as_str())));
        if cfg.outputs.len() == before {
            return Err((StatusCode::NOT_FOUND, format!("no output {oid}")));
        }
        cfg.save(&s2.data_dir).map_err(bad)?;
        super::reconcile(&s2);
        Ok(Json(json!({ "ok": true })))
    })
    .await?
}

// ---------- HLS ----------

/// Un fichier HLS d'une sortie : la liste ou un segment, rien d'autre.
async fn hls(State(s): State<Shared>, UrlPath((id, file)): UrlPath<(String, String)>) -> ApiResult<impl IntoResponse> {
    let ok_id = !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let segment = file.strip_prefix("seg").and_then(|f| f.strip_suffix(".ts")).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if !ok_id || !(file == "index.m3u8" || segment) {
        return Err((StatusCode::NOT_FOUND, "not found".into()));
    }
    let cfg = StreamsConfig::load(&s.data_dir);
    if !cfg.outputs.iter().any(|o| o.id == id && o.enabled && o.url == "hls") {
        return Err((StatusCode::NOT_FOUND, "not found".into()));
    }
    let path = s.data_dir.join("streams").join("hls").join(&id).join(&file);
    let body = tokio::fs::read(&path).await.map_err(|_| (StatusCode::NOT_FOUND, "not found".to_string()))?;
    let kind = if segment { "video/mp2t" } else { "application/vnd.apple.mpegurl" };
    Ok((
        [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, if segment { "max-age=60" } else { "no-cache" }), (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
        body,
    ))
}

// ---------- HTML5 ----------

/// La sortie a-t-elle une destination HTML5 en marche ? (son nom, pour la page)
fn live_output(s: &Shared, id: &str) -> Option<String> {
    let cfg = StreamsConfig::load(&s.data_dir);
    cfg.outputs.into_iter().find(|o| o.id == id && o.enabled && o.url == "html5").map(|o| o.name)
}

/// La page d'une sortie HTML5, par son adresse (`/output/<adresse>`, sans tenir compte de la
/// casse).
async fn output_page(State(s): State<Shared>, UrlPath(path): UrlPath<String>) -> ApiResult<impl IntoResponse> {
    let want = path.trim_matches('/').to_ascii_lowercase();
    let cfg = StreamsConfig::load(&s.data_dir);
    let o = cfg
        .outputs
        .into_iter()
        .find(|o| o.enabled && o.url == "html5" && (if o.path.is_empty() { &o.id } else { &o.path }).to_ascii_lowercase() == want)
        .ok_or((StatusCode::NOT_FOUND, "no such HTML5 output".to_string()))?;
    let codecs = s.streams.live.get(&o.id).and_then(|c| c.codecs());
    let page = super::live::output_page(&o.name, &format!("/live/{}/stream.mp4", o.id), codecs.as_deref(), &o.background);
    Ok((
        [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache"), (header::CONTENT_SECURITY_POLICY, super::live::OUTPUT_CSP)],
        page,
    ))
}

async fn output_js() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], super::live::OUTPUT_JS)
}

/// Le flux d'un spectateur : l'en-tête, puis les fragments à partir d'une image clé.
async fn live_stream(State(s): State<Shared>, UrlPath(id): UrlPath<String>) -> ApiResult<impl IntoResponse> {
    use tokio::sync::broadcast::error::RecvError;
    if live_output(&s, &id).is_none() {
        return Err((StatusCode::NOT_FOUND, "not found".into()));
    }
    let Some((init, _, gen, rx)) = s.streams.live.get(&id).and_then(|c| c.join()) else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "the stream is not there yet".into()));
    };
    struct St {
        rx: tokio::sync::broadcast::Receiver<super::live::Frag>,
        init: Option<axum::body::Bytes>,
        gen: u64,
        synced: bool,
    }
    let start = St { rx, init: Some(init), gen, synced: false };
    let body = futures_util::stream::unfold(start, |mut st| async move {
        if let Some(i) = st.init.take() {
            return Some((Ok::<_, std::io::Error>(i), st));
        }
        loop {
            // Rien pendant 5 s : le flux est arrêté ; le lecteur se reconnecte.
            match tokio::time::timeout(std::time::Duration::from_secs(5), st.rx.recv()).await {
                Ok(Ok(f)) if f.gen != st.gen => return None,
                Ok(Ok(f)) => {
                    if !st.synced && !f.key {
                        continue;
                    }
                    st.synced = true;
                    return Some((Ok(f.data), st));
                }
                // En retard : on saute jusqu'à la prochaine image clé.
                Ok(Err(RecvError::Lagged(_))) => st.synced = false,
                Ok(Err(RecvError::Closed)) | Err(_) => return None,
            }
        }
    });
    Ok((
        [(header::CONTENT_TYPE, "video/mp4"), (header::CACHE_CONTROL, "no-store"), (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
        axum::body::Body::from_stream(body),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masked_keys_keep_their_value() {
        let d = |key: &str| StreamsConfig {
            outputs: vec![OutputCfg { id: "p".into(), url: "rtmp://x/live".into(), key: key.into(), ..Default::default() }],
            ..Default::default()
        };
        let old = d("secret");
        let mut new = d(MASK);
        keep_keys(&mut new, &old);
        assert_eq!(new.outputs[0].key, "secret");
        let mut changed = d("new");
        keep_keys(&mut changed, &old);
        assert_eq!(changed.outputs[0].key, "new");
    }

    #[test]
    fn an_app_sends_its_flow_to_a_st2110_sender() {
        use crate::hardware::{Direction, Essence, Flow, HardwareConfig};
        let f = |id: &str, dir: Direction, essence: Essence, group: &str| Flow {
            id: id.into(),
            name: group.into(),
            direction: dir,
            essence,
            group: group.into(),
            ..Default::default()
        };
        let mut hw = HardwareConfig {
            flows: vec![
                f("pgm", Direction::Output, Essence::Video, "pgm"),
                f("pgm-a", Direction::Output, Essence::Audio, "pgm"),
                f("pgm-anc", Direction::Output, Essence::Data, "pgm"),
                f("snd", Direction::Output, Essence::Audio, "snd"),
                f("cam", Direction::Input, Essence::Video, "cam"),
            ],
            ..Default::default()
        };
        // Les flux envoyés, un par groupe (l'image, ou le son seul) ; pas un flux reçu.
        let ids: Vec<String> = st2110_senders(&hw).map(|f| crate::hardware::st2110_dest(f.group_key())).collect();
        assert_eq!(ids, vec!["2110:pgm", "2110:snd"]);
        assert!(crate::appconf::is_hw("2110:pgm"));
        // Toutes ses essences envoient le flux de l'appli ; une key est ignorée.
        apply_hw_destination(&mut hw, "2110:pgm", "graphics/pgm", "graphics/pgm/key").unwrap();
        assert!(hw.flows.iter().filter(|x| x.group == "pgm").all(|x| x.feed == "graphics/pgm"));
        let m = hw.send_flows();
        assert_eq!((m["pgm"].as_str(), m["pgm-a"].as_str()), ("graphics/pgm", "graphics/pgm/audio"));
        let v = hw_view(&hw, "2110:pgm").unwrap();
        assert_eq!(
            (v["kind"].as_str(), v["source"].as_str(), v["alpha"].as_bool(), v["enabled"].as_bool()),
            (Some("2110"), Some("graphics/pgm"), Some(false), Some(true))
        );
        // Rendu : il envoie de nouveau le flux `2110/<id>`.
        apply_hw_destination(&mut hw, "2110:pgm", "", "").unwrap();
        assert!(hw.flows.iter().all(|x| x.feed.is_empty()));
        assert_eq!(hw.send_flows()["pgm"], "2110/pgm");
        assert_eq!(hw_view(&hw, "2110:pgm").unwrap()["enabled"], false);
        // Un son seul envoie le son du flux de l'appli.
        apply_hw_destination(&mut hw, "2110:snd", "sound/a", "").unwrap();
        assert_eq!(hw.send_flows()["snd"], "sound/a/audio");
        let v = hw_view(&hw, "2110:snd").unwrap();
        assert_eq!((v["audioOnly"].as_bool(), v["url"].as_str()), (Some(true), Some("ST 2110-30 · 0.0.0.0:0")));
        // Lui-même, un flux reçu : refusés.
        assert!(apply_hw_destination(&mut hw, "2110:pgm", "2110/pgm-a", "").is_err());
        assert!(apply_hw_destination(&mut hw, "2110:cam", "graphics/pgm", "").is_err());
        assert!(hw_view(&hw, "2110:cam").is_none());
    }
}

// ---------- Les destinations du Core qu'une appli utilise (`[outputs]` de sa fiche) ----------
//
// Réglées dans le Core (Destinations › Flux réseau : adresse, clé, encodage) ; l'appli en reçoit
// celles que ses réglages permettent (Réglages › l'appli › Destinations), y envoie une source du
// serveur (`start {source, key?}`) et l'arrête (`stop`).

/// Les destinations dont la clé a été donnée pour un live (oubliée à son arrêt).
static LIVE_KEYS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn dest_allowed(s: &Shared, peer: SocketAddr, headers: &HeaderMap, admin: bool, app: &str, id: Option<&str>) -> ApiResult<()> {
    app_allowed(s, peer, headers, admin, app)?;
    if s.apps.get(app).is_none_or(|a| a.manifest.outputs.is_none()) {
        return Err(bad("this app does not declare [outputs]"));
    }
    if let Some(id) = id {
        if !crate::appconf::get(&s.data_dir, app).outputs.iter().any(|x| x == id) {
            // Une destination libre (à aucune appli) : l'appli qui l'utilise la prend.
            if !app_destinations(s).iter().any(|d| d["id"] == id) || !crate::appconf::is_free(s, id) {
                return Err((StatusCode::FORBIDDEN, "this destination is not allowed for this app (its settings in Strata Core)".into()));
            }
            crate::appconf::claim(&s.data_dir, app, id).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        }
    }
    Ok(())
}

/// Les destinations du Core qu'une appli peut utiliser (Réglages › son appli › Destinations) :
/// les flux réseau (leur id), les sorties NDI (`ndi:<id>`), les sorties des cartes SDI
/// (`sdi:<carte>/<n>`) et les flux ST 2110 envoyés (`2110:<flux>`, avec image ou son seul)
/// réglés dans le Core.
pub fn app_destinations(s: &crate::state::AppState) -> Vec<Value> {
    let mut v: Vec<Value> = StreamsConfig::load(&s.data_dir)
        .outputs
        .iter()
        .filter(|o| o.app.is_none())
        .map(|o| json!({ "id": o.id, "name": o.name, "kind": "stream", "url": super::redacted(&o.url) }))
        .collect();
    let hw = crate::hardware::HardwareConfig::load(&s.data_dir);
    for o in hw.ndi_outputs.iter().filter(|o| o.app.is_none()) {
        v.push(json!({ "id": format!("ndi:{}", o.id), "name": o.name, "kind": "ndi", "url": format!("NDI · {}", o.name) }));
    }
    for c in &hw.cards {
        for (i, k) in c.connectors.iter().enumerate().filter(|(_, k)| k.function == crate::hardware::Function::Output) {
            let n = i + 1;
            let name = if k.name.is_empty() { format!("{} · SDI {n}", c.name) } else { format!("{} · SDI {n} · {}", c.name, k.name) };
            v.push(json!({ "id": format!("sdi:{}/{n}", c.id), "name": name, "kind": "sdi", "url": format!("SDI {n}") }));
        }
    }
    for f in st2110_senders(&hw) {
        let audio = f.essence == crate::hardware::Essence::Audio;
        v.push(json!({ "id": crate::hardware::st2110_dest(f.group_key()), "name": f.name, "kind": "2110", "url": st2110_url(f), "audioOnly": audio }));
    }
    for d in &mut v {
        let id = d["id"].as_str().unwrap_or_default().to_string();
        d["heldBy"] = json!(crate::appconf::holders(s, &id));
    }
    v
}

/// Les flux ST 2110 envoyés qu'une appli peut prendre, un par groupe : sa vidéo, ou son premier
/// son quand il n'a pas d'image (2110-30 / AES67 seul).
fn st2110_senders(hw: &crate::hardware::HardwareConfig) -> impl Iterator<Item = &crate::hardware::Flow> {
    use crate::hardware::{Direction, Essence};
    let sent = |f: &&crate::hardware::Flow| f.direction == Direction::Output;
    hw.flows
        .iter()
        .enumerate()
        .filter(move |(i, f)| {
            sent(f)
                && match f.essence {
                    Essence::Video => true,
                    Essence::Audio => {
                        let g = f.group_key();
                        let same = |x: &&crate::hardware::Flow| sent(x) && x.group_key() == g;
                        !hw.flows.iter().any(|x| same(&x) && x.essence == Essence::Video)
                            && !hw.flows[..*i].iter().any(|x| same(&x) && x.essence == Essence::Audio)
                    }
                    Essence::Data => false,
                }
        })
        .map(|(_, f)| f)
}

/// L'adresse montrée d'une destination ST 2110 : `-30` quand elle n'envoie que du son.
fn st2110_url(f: &crate::hardware::Flow) -> String {
    if f.essence == crate::hardware::Essence::Audio {
        format!("ST 2110-30 · {}", f.red)
    } else {
        format!("ST 2110 · {}", f.red)
    }
}

/// Une sortie NDI, SDI ou ST 2110 du Core prise par une appli : elle envoie ce flux (vide : rendue).
pub(crate) fn set_hw_destination(s: &crate::state::AppState, id: &str, flow: &str, alpha: &str) -> Result<Value, String> {
    let _w = crate::hardware::write_lock();
    let mut hw = crate::hardware::HardwareConfig::load(&s.data_dir);
    apply_hw_destination(&mut hw, id, flow, alpha)?;
    strata_core::files::write_json(&crate::hardware::HardwareConfig::path(&s.data_dir), &hw, false).map_err(|e| e.to_string())?;
    hw_view(&hw, id).ok_or_else(|| "no such destination".into())
}

/// Règle une sortie NDI, SDI ou ST 2110 sur le flux d'une appli (vide : rendue), sans l'enregistrer.
fn apply_hw_destination(hw: &mut crate::hardware::HardwareConfig, id: &str, flow: &str, alpha: &str) -> Result<(), String> {
    let alpha = if flow.is_empty() { "" } else { alpha };
    if let Some(n) = id.strip_prefix("ndi:") {
        let o = hw.ndi_outputs.iter_mut().find(|o| o.id == n && o.app.is_none()).ok_or("no such NDI destination")?;
        o.source = flow.to_string();
        o.key = alpha.to_string();
        // Lancée par l'appli, arrêtée avec elle.
        o.enabled = !flow.is_empty();
    } else if let Some(rest) = id.strip_prefix("sdi:") {
        let (card, n) = rest.rsplit_once('/').ok_or("no such SDI output")?;
        let n: usize = n.parse().map_err(|_| "no such SDI output")?;
        let c = hw.cards.iter_mut().find(|c| c.id == card).ok_or("no such SDI output")?;
        // La key part sur le connecteur suivant, s'il est une sortie.
        let pair = sdi_pair(c, n);
        let k = c.connectors.get_mut(n.saturating_sub(1)).filter(|k| k.function == crate::hardware::Function::Output).ok_or("no such SDI output")?;
        k.source = flow.to_string();
        k.key = if pair { alpha.to_string() } else { String::new() };
    } else if let Some(g) = id.strip_prefix("2110:") {
        // Comme un flux du serveur choisi pour lui (`/api/hardware/flows/{id}/feed`) : toutes ses
        // essences, l'image et ses sons (`<flux>/audio`). Pas de key en ST 2110.
        if !st2110_senders(hw).any(|f| f.group_key() == g) {
            return Err("no such ST 2110 flow".into());
        }
        let sent = |f: &crate::hardware::Flow| f.direction == crate::hardware::Direction::Output && f.group_key() == g;
        if hw.flows.iter().any(|f| sent(f) && flow == format!("2110/{}", f.id)) {
            return Err("a flow cannot send itself".into());
        }
        for f in hw.flows.iter_mut().filter(|f| sent(f)) {
            f.feed = flow.to_string();
        }
    } else {
        return Err("no such destination".into());
    }
    Ok(())
}

/// Le connecteur `n` (1…) d'une carte a-t-il une sortie après lui pour sa key ?
fn sdi_pair(c: &crate::hardware::Card, n: usize) -> bool {
    c.connectors.get(n).is_some_and(|k| k.function == crate::hardware::Function::Output)
}

/// Une sortie NDI, SDI ou ST 2110, comme les applis la voient (`alpha` : elle envoie aussi une key).
fn hw_view(hw: &crate::hardware::HardwareConfig, id: &str) -> Option<Value> {
    if let Some(g) = id.strip_prefix("2110:") {
        let f = st2110_senders(hw).find(|f| f.group_key() == g)?;
        let on = hw.flows.iter().any(|x| x.direction == crate::hardware::Direction::Output && x.group_key() == g && x.enabled);
        return Some(
            json!({ "id": id, "name": f.name, "kind": "2110", "enabled": on && !f.feed.is_empty(), "source": f.feed, "url": st2110_url(f), "audioOnly": f.essence == crate::hardware::Essence::Audio, "hasKey": false, "alpha": false, "key": "" }),
        );
    }
    if let Some(n) = id.strip_prefix("ndi:") {
        let o = hw.ndi_outputs.iter().find(|o| o.id == n && o.app.is_none())?;
        return Some(
            json!({ "id": id, "name": o.name, "kind": "ndi", "enabled": o.enabled && !o.source.is_empty(), "source": o.source, "url": format!("NDI · {}", o.name), "hasKey": false, "alpha": true, "key": o.key }),
        );
    }
    let (card, n) = id.strip_prefix("sdi:")?.rsplit_once('/')?;
    let n: usize = n.parse().ok()?;
    let c = hw.cards.iter().find(|c| c.id == card)?;
    let k = c.connectors.get(n.checked_sub(1)?).filter(|k| k.function == crate::hardware::Function::Output)?;
    let pair = sdi_pair(c, n);
    let url = if pair { format!("SDI {n} + {}", n + 1) } else { format!("SDI {n}") };
    Some(
        json!({ "id": id, "name": format!("{} · SDI {n}", c.name), "kind": "sdi", "enabled": !k.source.is_empty(), "source": k.source, "url": url, "hasKey": false, "alpha": pair, "key": k.key }),
    )
}

/// L'état d'une sortie NDI, SDI ou ST 2110 prise par une appli.
fn hw_destination_view(s: &crate::state::AppState, id: &str) -> Option<Value> {
    hw_view(&crate::hardware::HardwareConfig::load(&s.data_dir), id)
}

fn dest_view(s: &Shared, o: &OutputCfg) -> Value {
    json!({
        "id": o.id,
        "name": o.name,
        "enabled": o.enabled,
        "source": o.source,
        "url": super::redacted(&o.url),
        "hasKey": !o.key.is_empty(),
        "alpha": false,
        "format": o.format,
        "videoKbps": o.video_kbps,
        "audioKbps": o.audio_kbps,
        "status": s.streams.output_status(&o.id),
        "kind": "stream",
    })
}

async fn dest_list(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath(app): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    dest_allowed(&s, peer, &headers, user.is_some_and(|u| u.admin), &app, None)?;
    let mut allowed = crate::appconf::get(&s.data_dir, &app).outputs;
    // Celles de ses accès, puis les libres (à aucune appli) : elle les prend en s'en servant.
    let free: Vec<String> = app_destinations(&s)
        .into_iter()
        .filter(|d| d["heldBy"].as_array().is_some_and(|h| h.is_empty()))
        .filter_map(|d| d["id"].as_str().map(str::to_string))
        .filter(|id| !allowed.contains(id))
        .collect();
    allowed.extend(free.iter().cloned());
    let cfg = StreamsConfig::load(&s.data_dir);
    let mut list: Vec<Value> = cfg.outputs.iter().filter(|o| o.app.is_none() && allowed.contains(&o.id)).map(|o| dest_view(&s, o)).collect();
    // Les sorties NDI, SDI et ST 2110.
    list.extend(allowed.iter().filter_map(|id| hw_destination_view(&s, id)));
    for d in &mut list {
        let free = d["id"].as_str().is_some_and(|id| free.iter().any(|f| f == id));
        d["free"] = json!(free);
    }
    Ok(Json(json!({ "destinations": list })))
}

#[derive(Deserialize)]
struct DestStart {
    source: String,
    /// La clé de ce live (donnée à chaque live) ; vide : celle réglée dans le Core.
    #[serde(default)]
    key: String,
    /// La key de l'image (alpha en luma, un flux `…/key`) : envoyée avec elle quand la destination
    /// la prend (NDI en alpha, SDI sur le connecteur suivant) ; ignorée sinon (ST 2110, flux réseau).
    #[serde(default)]
    alpha: String,
}

async fn dest_start(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath((app, id)): UrlPath<(String, String)>,
    Json(b): Json<DestStart>,
) -> ApiResult<Json<Value>> {
    dest_allowed(&s, peer, &headers, user.is_some_and(|u| u.admin), &app, Some(&id))?;
    let source = b.source.trim().to_string();
    if source.is_empty() || source.contains(char::is_whitespace) {
        return Err(bad("give a source of the server"));
    }
    let s2 = s.clone();
    blocking(move || {
        // Une sortie NDI, SDI ou ST 2110 : elle envoie le flux de l'appli.
        if crate::appconf::is_hw(&id) {
            let alpha = b.alpha.trim();
            if alpha.contains(char::is_whitespace) {
                return Err(bad("give a key flow of the server"));
            }
            let v = set_hw_destination(&s2, &id, &source, alpha).map_err(bad)?;
            crate::hardware::reconcile_inputs(&s2);
            tracing::info!("{app}: {source} sent to {id}");
            return Ok(Json(v));
        }
        let _w = super::write_lock();
        let mut cfg = StreamsConfig::load(&s2.data_dir);
        let o = cfg.outputs.iter_mut().find(|o| o.id == id && o.app.is_none()).ok_or_else(|| bad("no such destination"))?;
        o.source = source.clone();
        if !b.key.trim().is_empty() {
            o.key = b.key.trim().to_string();
            let mut keys = LIVE_KEYS.lock().unwrap_or_else(|e| e.into_inner());
            if !keys.contains(&id) {
                keys.push(id.clone());
            }
        }
        o.enabled = true;
        cfg.check().map_err(bad)?;
        crate::loadtest::plan::check_core(&s2, None, Some(&cfg), &[])?;
        cfg.save(&s2.data_dir).map_err(bad)?;
        super::reconcile(&s2);
        tracing::info!("{app}: {source} sent to the destination {id}");
        let o = cfg.outputs.iter().find(|x| x.id == id).cloned().unwrap_or_default();
        Ok(Json(dest_view(&s2, &o)))
    })
    .await?
}

async fn dest_stop(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath((app, id)): UrlPath<(String, String)>,
) -> ApiResult<Json<Value>> {
    dest_allowed(&s, peer, &headers, user.is_some_and(|u| u.admin), &app, Some(&id))?;
    let s2 = s.clone();
    blocking(move || {
        if crate::appconf::is_hw(&id) {
            let v = set_hw_destination(&s2, &id, "", "").map_err(bad)?;
            crate::hardware::reconcile_inputs(&s2);
            tracing::info!("{app}: {id} given back");
            return Ok(Json(v));
        }
        let _w = super::write_lock();
        let mut cfg = StreamsConfig::load(&s2.data_dir);
        let o = cfg.outputs.iter_mut().find(|o| o.id == id && o.app.is_none()).ok_or_else(|| bad("no such destination"))?;
        o.enabled = false;
        // Rendue : elle attend que l'appli la relance.
        o.source.clear();
        // Une clé donnée pour ce live seulement : oubliée.
        if LIVE_KEYS.lock().unwrap_or_else(|e| e.into_inner()).contains(&id) {
            o.key.clear();
            LIVE_KEYS.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| *x != id);
        }
        cfg.save(&s2.data_dir).map_err(bad)?;
        super::reconcile(&s2);
        tracing::info!("{app}: the destination {id} stopped");
        let o = cfg.outputs.iter().find(|x| x.id == id).cloned().unwrap_or_default();
        Ok(Json(dest_view(&s2, &o)))
    })
    .await?
}
