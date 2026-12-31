//! L'IA du serveur (Réglages › Système › IA). Le Core **gère** les modèles, les plugins les **font
//! tourner** (dans leur propre processus : la vidéo temps réel ne passe pas par le Core).
//!
//! - **Modèles locaux** : chaque plugin déclare ses besoins dans sa fiche (`[[ai]]` : un id, un nom,
//!   les modèles du catalogue qu'il sait faire tourner, celui par défaut). Le Core tient le catalogue
//!   (`models`), télécharge les modèles dans `<données>/ai-models/` (lisible par les plugins), et garde
//!   pour chaque besoin le modèle choisi. Il le dit au plugin au lancement (`STRATA_AI_MODELS`, et
//!   `ai` de `GET /api/apps/<id>/runtime`) et à chaque changement (`POST <notify>` de sa fiche, sinon
//!   `POST /strata/changed`) : le plugin change de modèle sans redémarrer. Le plugin dit en retour ce
//!   qu'il a chargé (`POST /api/ai/loaded`) : la page GPU le montre dans « Utilisé par ».
//! - **Services** (`services`) : les fournisseurs de LLM, les connecteurs MCP, et ce que chaque plugin
//!   a le droit d'utiliser.
//!
//! Réglages et secrets (clés de licence, clés d'API, jetons) dans `<données>/ai.json`, lisible par
//! le seul compte du Core ; jamais renvoyés en clair au navigateur. Contrat : docs/APPLIS.md, « L'IA ».
pub mod models;
pub mod services;

use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use strata_core::manifest::AiNeed;

use crate::{
    api::{bad, blocking, require, ApiResult},
    apps::Installed,
    auth::CurrentUser,
    hardware::{gpu, gpu_libs, gpu_tasks, trt_libs},
    state::{AppState, Shared},
};
use models::Model;
use services::{Connector, Provider};

const MB: u64 = 1_048_576;
/// Une évaluation (sans clé de licence) vaut 90 jours.
pub const EVALUATION_DAYS: u64 = 90;
const DAY_MS: u64 = 86_400_000;
/// La variable donnée aux plugins : le dossier des modèles.
pub const VAR_MODELS: &str = "STRATA_AI_MODELS";

// ---------- Les réglages ----------

/// La clé de licence d'un modèle, ou son évaluation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Licence {
    /// Secrète : donnée au plugin seulement.
    pub key: String,
    /// L'évaluation choisie (ms depuis 1970), sans clé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluation: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Le modèle choisi, par plugin puis par besoin ; absent : celui par défaut de sa fiche.
    pub choices: BTreeMap<String, BTreeMap<String, String>>,
    /// Par modèle.
    pub licences: BTreeMap<String, Licence>,
    pub providers: Vec<Provider>,
    pub connectors: Vec<Connector>,
    /// Les services (fournisseurs, connecteurs) permis à chaque plugin.
    pub access: BTreeMap<String, Vec<String>>,
}

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("ai.json")
}

pub fn load(data_dir: &Path) -> Settings {
    strata_core::files::read_json(&path(data_dir)).unwrap_or_default()
}

/// Change les réglages (un à la fois), enregistrés lisibles du seul compte du Core.
fn edit<T>(data_dir: &Path, f: impl FnOnce(&mut Settings) -> Result<T, String>) -> Result<T, String> {
    static EDIT: Mutex<()> = Mutex::new(());
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut set = load(data_dir);
    let out = f(&mut set)?;
    strata_core::files::write_json(&path(data_dir), &set, true).map_err(|e| format!("cannot save the AI settings: {e}"))?;
    Ok(out)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

// ---------- Les besoins et les choix ----------

/// Les plugins installés qui déclarent des besoins, et ces besoins.
pub fn needs(s: &AppState) -> Vec<(Installed, Vec<AiNeed>)> {
    s.apps.list().into_iter().filter(|a| !a.manifest.ai.is_empty()).map(|a| (a.clone(), a.manifest.ai.clone())).collect()
}

/// Le modèle choisi pour un besoin : le choix enregistré s'il est encore l'un de ses modèles, sinon
/// celui par défaut de sa fiche.
pub fn active(set: &Settings, app: &str, n: &AiNeed) -> Option<String> {
    set.choices.get(app).and_then(|c| c.get(&n.id)).filter(|m| n.models.contains(m)).cloned().or_else(|| n.default_model().map(str::to_string))
}

/// Le moteur est-il installé (`onnxruntime`, `tensorrt`).
pub fn runtime_ok(data_dir: &Path, rt: &str) -> bool {
    match rt {
        "onnxruntime" => gpu_libs::installed(data_dir).is_some(),
        "tensorrt" => trt_libs::installed(data_dir).is_some(),
        _ => false,
    }
}

/// Les jours d'évaluation restants (None : pas d'évaluation).
fn evaluation_left(l: &Licence, now: u64) -> Option<u64> {
    l.evaluation.map(|at| (at + EVALUATION_DAYS * DAY_MS).saturating_sub(now).div_ceil(DAY_MS))
}

/// Sa licence permet de l'utiliser : pas de clé demandée, une clé donnée, ou une évaluation en cours.
pub fn licensed(set: &Settings, m: &Model, now: u64) -> bool {
    if !m.key {
        return true;
    }
    set.licences.get(&m.id).is_some_and(|l| !l.key.is_empty() || evaluation_left(l, now).is_some_and(|d| d > 0))
}

/// Pourquoi ce modèle ne peut pas servir maintenant (None : prêt).
pub fn not_ready(data_dir: &Path, set: &Settings, m: &Model) -> Option<&'static str> {
    if !models::present(data_dir, m) {
        Some(if m.provided { "the model's files are not in its folder" } else { "the model is not downloaded" })
    } else if !runtime_ok(data_dir, &m.runtime) {
        Some(if m.runtime == "tensorrt" { "TensorRT is not installed" } else { "ONNX Runtime is not installed" })
    } else if !licensed(set, m, now_ms()) {
        Some("the model needs a licence key")
    } else {
        None
    }
}

/// La carte des modèles (`gpu_tasks::ai_card`) : où le plugin doit les charger.
fn card() -> Option<gpu::Gpu> {
    let gpus = gpu::detect();
    gpu_tasks::ai_card(&gpus, &gpu_tasks::settings()).cloned()
}

/// Ce que le plugin reçoit pour un besoin et un modèle (le choisi, ou un autre pour l'essayer).
pub fn payload(data_dir: &Path, set: &Settings, n: &AiNeed, model: Option<&str>, g: Option<&gpu::Gpu>) -> Value {
    let m = model.and_then(models::find);
    let Some(m) = m else {
        return json!({ "need": n.id, "model": model, "ready": false, "why": "this model is not in the Core's catalogue" });
    };
    let why = not_ready(data_dir, set, m);
    let files: serde_json::Map<String, Value> = models::files(data_dir, m).into_iter().map(|(name, p)| (name, json!(p))).collect();
    let lic = set.licences.get(&m.id);
    json!({
        "need": n.id,
        "model": m.id,
        "name": m.name,
        "runtime": m.runtime,
        "ready": why.is_none(),
        "why": why,
        "dir": models::dir(data_dir, &m.id),
        "files": files,
        "gpuMb": m.gpu_mb,
        "gpu": g.map(|g| json!({ "pci": g.pci, "index": g.index, "name": g.name })),
        "key": lic.filter(|_| m.key).map(|l| l.key.clone()).filter(|k| !k.is_empty()),
        "evaluation": m.key && lic.is_some_and(|l| l.key.is_empty() && evaluation_left(l, now_ms()).is_some_and(|d| d > 0)),
    })
}

/// `ai` du runtime d'une appli : chacun de ses besoins, avec le modèle choisi.
pub fn runtime(data_dir: &Path, m: &strata_core::manifest::AppManifest) -> Value {
    if m.ai.is_empty() {
        return json!({});
    }
    let set = load(data_dir);
    let g = card();
    let map: serde_json::Map<String, Value> =
        m.ai.iter().map(|n| (n.id.clone(), payload(data_dir, &set, n, active(&set, &m.id, n).as_deref(), g.as_ref()))).collect();
    Value::Object(map)
}

/// Ce que le Core donne au lancement de chaque appli.
pub fn launch_env(data_dir: &Path) -> Vec<(String, String)> {
    vec![(VAR_MODELS.into(), models::root(data_dir).display().to_string())]
}

// ---------- Le dire au plugin ----------

/// `POST http://127.0.0.1:<port><path>` (5 s au plus) ; le code de la réponse.
pub fn tell(port: u16, path: &str, body: &Value, timeout: Duration) -> Result<(u16, Value), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).build().into();
    let mut r = agent
        .post(&format!("http://127.0.0.1:{port}{path}"))
        .header("content-type", "application/json")
        .send(body.to_string().as_bytes())
        .map_err(|_| "the app does not answer".to_string())?;
    let code = r.status().as_u16();
    let v = r.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    Ok((code, v))
}

/// L'appli tourne (lancée par le Core), ou elle est lancée à part (le Core ne sait pas : il essaie).
fn reachable(s: &AppState, a: &Installed) -> bool {
    a.active && (a.manifest.run.is_none() || s.supervisor.running().contains(&a.manifest.id))
}

/// Dit à l'appli le modèle choisi pour ces besoins (sans attendre) : `POST <notify>` avec son objet,
/// ou `POST /strata/changed` (une fois) pour ceux qui n'ont pas de `notify`.
pub fn notify(s: &AppState, app: &str, need_ids: &[String]) {
    let Some(a) = s.apps.get(app) else { return };
    if !reachable(s, &a) {
        return;
    }
    let set = load(&s.data_dir);
    let g = card();
    let mut calls: Vec<(String, Value)> = Vec::new();
    let mut changed = false;
    for n in a.manifest.ai.iter().filter(|n| need_ids.contains(&n.id)) {
        match &n.notify {
            Some(p) => calls.push((p.clone(), payload(&s.data_dir, &set, n, active(&set, app, n).as_deref(), g.as_ref()))),
            None => changed = true,
        }
    }
    if changed {
        calls.push(("/strata/changed".into(), json!({})));
    }
    if calls.is_empty() {
        return;
    }
    let port = a.manifest.port;
    let id = app.to_string();
    std::thread::spawn(move || {
        for (p, body) in calls {
            match tell(port, &p, &body, Duration::from_secs(5)) {
                Ok((c, _)) if (200..300).contains(&c) => {}
                Ok((c, _)) => tracing::warn!("{id} : {p} a répondu HTTP {c}"),
                Err(e) => tracing::warn!("{id} : {p} : {e}"),
            }
        }
    });
}

/// Les besoins dont le modèle choisi est `pred` : dits à leur plugin.
fn notify_where(s: &AppState, pred: impl Fn(&Model) -> bool) {
    let set = load(&s.data_dir);
    for (a, list) in needs(s) {
        let ids: Vec<String> =
            list.iter().filter(|n| active(&set, &a.manifest.id, n).and_then(|m| models::find(&m)).is_some_and(&pred)).map(|n| n.id.clone()).collect();
        if !ids.is_empty() {
            notify(s, &a.manifest.id, &ids);
        }
    }
}

/// Un modèle téléchargé, effacé, sa licence changée.
pub fn notify_model(s: &AppState, id: &str) {
    notify_where(s, |m| m.id == id);
}

/// Un moteur installé ou supprimé.
pub fn notify_runtime(s: &AppState, rt: &str) {
    notify_where(s, |m| m.runtime == rt);
}

/// Le rôle des cartes a changé : la carte des modèles peut changer.
pub fn notify_all(s: &AppState) {
    notify_where(s, |_| true);
}

// ---------- Ce que les plugins ont chargé ----------

#[derive(Clone, Debug)]
struct Loaded {
    app: String,
    need: String,
    model: String,
    /// La carte où il l'a chargé (None : celle des modèles).
    pci: Option<String>,
    /// Ce qu'il prend (octets), s'il le sait.
    memory: Option<u64>,
    /// Le processus de l'appli au moment du compte rendu (lancée par le Core).
    pid: Option<u32>,
}

static LOADED: Mutex<Vec<Loaded>> = Mutex::new(Vec::new());

/// Ce qui est chargé maintenant : ce que les plugins ont dit, tant que le même processus tourne
/// (relancé ou arrêté : oublié).
fn loaded(s: &AppState) -> Vec<Loaded> {
    let mut l = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    l.retain(|x| match s.apps.get(&x.app) {
        Some(a) if a.manifest.run.is_some() => a.active && s.supervisor.running().contains(&x.app) && s.supervisor.status(&x.app).pid == x.pid,
        Some(a) => a.active,
        None => false,
    });
    l.clone()
}

/// Les modèles chargés sur cette carte, dans « Utilisé par » (`ai_pci` : la carte des modèles) ;
/// leur mémoire est retirée de la ligne des processus du même plugin (elle y est déjà comptée).
pub fn gpu_rows(s: &AppState, g: &gpu::Gpu, ai_pci: Option<&str>, who: &mut Vec<gpu_tasks::Consumer>) {
    for l in loaded(s) {
        if l.pci.as_deref().or(ai_pci) != Some(g.pci.as_str()) {
            continue;
        }
        let Some(m) = models::find(&l.model) else { continue };
        let need = s.apps.get(&l.app).and_then(|a| a.manifest.ai.iter().find(|n| n.id == l.need).map(|n| n.name.clone())).unwrap_or(l.need.clone());
        let bytes = l.memory.unwrap_or(m.gpu_mb * MB);
        if let Some(c) =
            who.iter_mut().filter(|c| c.app == l.app && !c.work.contains(&gpu_tasks::Work::Ai)).filter_map(|c| c.usage.as_mut()).max_by_key(|u| u.memory)
        {
            c.memory = c.memory.saturating_sub(bytes);
        }
        who.push(gpu_tasks::Consumer {
            app: l.app.clone(),
            name: format!("{need} · {}", m.name),
            work: vec![gpu_tasks::Work::Ai],
            memory: Some(bytes),
            ..Default::default()
        });
    }
}

// ---------- La page ----------

/// Un modèle tel que la page le montre (sans secret).
fn model_view(data_dir: &Path, set: &Settings, id: &str, now: u64) -> Value {
    let Some(m) = models::find(id) else {
        return json!({ "id": id, "name": id, "state": "unavailable", "missing": true, "files": [] });
    };
    let job = models::job(id);
    let state = if job.as_ref().is_some_and(|j| j.running) {
        "dl"
    } else if models::present(data_dir, m) {
        "ready"
    } else if m.provided {
        "provide"
    } else if m.downloadable() {
        "get"
    } else {
        "unavailable"
    };
    let mut v = json!(m);
    v["bytes"] = json!(m.bytes());
    v["state"] = json!(state);
    v["dir"] = json!(models::dir(data_dir, &m.id));
    if m.provided {
        let files: Vec<Value> =
            models::files(data_dir, m).into_iter().map(|(n, p)| json!({ "name": n, "bytes": std::fs::metadata(p).map_or(0, |x| x.len()) })).collect();
        v["bytes"] = json!(files.iter().map(|f| f["bytes"].as_u64().unwrap_or(0)).sum::<u64>());
        v["files"] = json!(files);
    }
    if let Some(j) = job {
        v["progress"] = json!(j.running.then_some(if j.total > 0 { j.done as f64 * 100.0 / j.total as f64 } else { 0.0 }));
        v["error"] = json!(j.error);
    }
    if m.key {
        let l = set.licences.get(&m.id).cloned().unwrap_or_default();
        v["licenceKey"] =
            json!({ "key": !l.key.is_empty(), "hint": services::hint(&l.key), "evaluation": evaluation_left(&l, now), "ok": licensed(set, m, now) });
    }
    v
}

pub fn view(s: &AppState) -> Value {
    gpu::viewed();
    let d = &s.data_dir;
    let set = load(d);
    let now = now_ms();
    let g = card();
    let held = loaded(s);
    let rt = |installed: bool, job: gpu_libs::Job| json!({ "installed": installed, "progress": job.running.then_some(if job.total > 0 { job.done as f64 * 100.0 / job.total as f64 } else { 0.0 }) });
    let plugins: Vec<Value> = needs(s)
        .into_iter()
        .map(|(a, list)| {
            let app = a.manifest.id.clone();
            let needs: Vec<Value> = list
                .iter()
                .map(|n| {
                    let l = held.iter().find(|l| l.app == app && l.need == n.id);
                    json!({
                        "id": n.id,
                        "name": n.name,
                        "active": active(&set, &app, n),
                        "test": n.test.is_some(),
                        "loaded": l.map(|l| json!({ "model": l.model, "memoryMb": l.memory.map(|b| b / MB).or_else(|| models::find(&l.model).map(|m| m.gpu_mb)) })),
                        "models": n.models.iter().map(|id| model_view(d, &set, id, now)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({ "id": app, "name": a.manifest.name, "icon": a.manifest.icon, "active": a.active, "needs": needs })
        })
        .collect();
    json!({
        "gpu": g.map(|g| {
            let total = g.memory_mb.unwrap_or(0);
            let used = g.usage.as_ref().map(|u| u.memory_used_mb);
            json!({ "pci": g.pci, "name": g.name, "memoryMb": total, "freeMb": used.map(|u| total.saturating_sub(u)) })
        }),
        "runtimes": {
            "onnxruntime": rt(gpu_libs::installed(d).is_some(), gpu_libs::job_now()),
            "tensorrt": rt(trt_libs::installed(d).is_some(), trt_libs::job_now()),
        },
        "dir": models::root(d),
        "plugins": plugins,
    })
}

// ---------- L'API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/ai", routing::get(get_view))
        .route("/api/ai/models/{id}/download", routing::post(download))
        .route("/api/ai/models/{id}/cancel", routing::post(cancel))
        .route("/api/ai/models/{id}", routing::delete(delete))
        .route("/api/ai/models/{id}/licence", routing::put(put_licence))
        .route("/api/ai/choice", routing::put(put_choice))
        .route("/api/ai/test", routing::post(test))
        .route("/api/ai/services", routing::get(get_services))
        .route("/api/ai/providers", routing::post(add_provider))
        .route("/api/ai/providers/{id}", routing::patch(patch_provider).delete(remove_provider))
        .route("/api/ai/connectors", routing::post(add_connector))
        .route("/api/ai/connectors/{id}", routing::delete(remove_connector))
        .route("/api/ai/access", routing::put(put_access))
        .route("/api/ai/granted", routing::get(granted))
        .route("/api/ai/loaded", routing::post(report_loaded))
}

async fn get_view(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(blocking(move || view(&s)).await?))
}

fn model_of(id: &str) -> ApiResult<&'static Model> {
    models::find(id).ok_or((StatusCode::NOT_FOUND, "no such model".into()))
}

async fn download(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let m = model_of(&id)?;
    let weak = std::sync::Arc::downgrade(&s);
    models::start(&s.data_dir, m, Box::new(gpu_libs::Http::new()), move |ok| {
        if let Some(s) = weak.upgrade() {
            s.revs.bump("ai");
            if ok {
                notify_model(&s, &m.id);
            }
        }
    })
    .map_err(bad)?;
    tracing::info!("modèle d'IA {} : téléchargement lancé par {}", m.id, me.username);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

async fn cancel(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    models::cancel(&id);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

/// Le besoin qui a ce modèle choisi (on ne l'efface pas sous un plugin).
fn in_use(s: &AppState, set: &Settings, id: &str) -> Option<String> {
    needs(s)
        .into_iter()
        .find_map(|(a, list)| list.iter().find(|n| active(set, &a.manifest.id, n).as_deref() == Some(id)).map(|n| format!("{} › {}", a.manifest.name, n.name)))
}

async fn delete(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let m = model_of(&id)?;
    let s2 = s.clone();
    blocking(move || {
        if models::job(&m.id).is_some_and(|j| j.running) {
            return Err((StatusCode::CONFLICT, format!("{} is being downloaded", m.name)));
        }
        if let Some(n) = in_use(&s2, &load(&s2.data_dir), &m.id) {
            return Err((StatusCode::CONFLICT, format!("{} is in use: {n}", m.name)));
        }
        models::delete(&s2.data_dir, m).map_err(bad)?;
        models::forget(&m.id);
        Ok(())
    })
    .await??;
    tracing::info!("modèle d'IA {} supprimé par {}", id, me.username);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct LicenceBody {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    evaluation: bool,
}

async fn put_licence(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<LicenceBody>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let m = model_of(&id)?;
    if !m.key {
        return Err(bad("this model needs no licence key"));
    }
    let key = b.key.map(|k| k.trim().to_string());
    if key.as_ref().is_some_and(|k| k.len() < 8 || k.len() > 4096 || k.chars().any(char::is_control)) {
        return Err(bad("key: 8 to 4096 characters"));
    }
    let data_dir = s.data_dir.clone();
    blocking(move || {
        edit(&data_dir, |set| {
            let l = set.licences.entry(m.id.clone()).or_default();
            if let Some(k) = key {
                l.key = k;
            }
            if b.evaluation && l.evaluation.is_none() {
                l.evaluation = Some(now_ms());
            }
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("modèle d'IA {} : licence changée par {}", id, me.username);
    notify_model(&s, &id);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Choice {
    app: String,
    need: String,
    model: String,
}

fn need_of(s: &AppState, app: &str, need: &str) -> ApiResult<AiNeed> {
    let a = s.apps.get(app).ok_or((StatusCode::NOT_FOUND, "no such app".into()))?;
    a.manifest.ai.iter().find(|n| n.id == need).cloned().ok_or((StatusCode::NOT_FOUND, "no such need".into()))
}

/// Choisit le modèle d'un besoin (prêt : téléchargé, son moteur installé, sa licence) et le dit au plugin.
async fn put_choice(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Choice>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let n = need_of(&s, &b.app, &b.need)?;
    if !n.models.contains(&b.model) {
        return Err(bad(format!("{} does not run this model", b.app)));
    }
    let m = model_of(&b.model)?;
    let data_dir = s.data_dir.clone();
    let (app, need) = (b.app.clone(), b.need.clone());
    blocking(move || {
        edit(&data_dir, |set| {
            if let Some(why) = not_ready(&data_dir, set, m) {
                return Err(why.to_string());
            }
            set.choices.entry(app).or_default().insert(need, m.id.clone());
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("IA : {} › {} utilise {} ({})", b.app, b.need, b.model, me.username);
    notify(&s, &b.app, std::slice::from_ref(&b.need));
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

/// Demande au plugin d'essayer un modèle téléchargé (`test` de son besoin) ; sa réponse telle quelle.
async fn test(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Choice>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let n = need_of(&s, &b.app, &b.need)?;
    let p = n.test.clone().ok_or_else(|| bad("this app cannot try a model"))?;
    if !n.models.contains(&b.model) {
        return Err(bad(format!("{} does not run this model", b.app)));
    }
    let s2 = s.clone();
    let v = blocking(move || {
        let a = s2.apps.get(&b.app).ok_or((StatusCode::NOT_FOUND, "no such app".to_string()))?;
        if !reachable(&s2, &a) {
            return Err((StatusCode::CONFLICT, "the app is not running".to_string()));
        }
        let set = load(&s2.data_dir);
        let body = payload(&s2.data_dir, &set, &n, Some(&b.model), card().as_ref());
        let (code, v) = tell(a.manifest.port, &p, &body, Duration::from_secs(60)).map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
        if code >= 400 {
            return Err((StatusCode::BAD_GATEWAY, v["error"].as_str().unwrap_or("the app refused").to_string()));
        }
        Ok(json!({ "ms": v["ms"].as_f64(), "speed": v["speed"].as_f64(), "error": v["error"].as_str() }))
    })
    .await??;
    Ok(Json(v))
}

// ---------- Les services ----------

fn services_view(s: &Shared) -> Value {
    let set = load(&s.data_dir);
    let weak = std::sync::Arc::downgrade(s);
    services::refresh(set.providers.clone(), set.connectors.clone(), false, move || {
        if let Some(s) = weak.upgrade() {
            s.revs.bump("ai");
        }
    });
    let providers: Vec<Value> = set
        .providers
        .iter()
        .map(|p| {
            let mut v = p.public();
            v["health"] = json!(services::health(&p.id, &services::provider_sig(p)));
            v
        })
        .collect();
    let connectors: Vec<Value> = set
        .connectors
        .iter()
        .map(|c| {
            let mut v = c.public();
            v["health"] = json!(services::health(&c.id, &services::connector_sig(c)));
            v
        })
        .collect();
    let apps: Vec<Value> = s.apps.list().iter().map(|a| json!({ "id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon })).collect();
    json!({ "providers": providers, "connectors": connectors, "apps": apps, "access": set.access })
}

async fn get_services(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(blocking(move || services_view(&s)).await?))
}

fn text(v: &str, max: usize, what: &str) -> ApiResult<String> {
    let v = v.trim();
    if v.chars().count() > max || v.chars().any(char::is_control) {
        return Err(bad(format!("{what}: {max} characters at most")));
    }
    Ok(v.to_string())
}

fn url(v: &str) -> ApiResult<String> {
    let v = text(v, 512, "url")?;
    if !(v.starts_with("http://") || v.starts_with("https://")) || v.contains(' ') || v.len() < 10 {
        return Err(bad("url: http:// or https://"));
    }
    Ok(v)
}

/// Les plugins à qui ce service était permis : ils relisent ce qui leur est permis.
fn tell_granted(s: &Shared, set: &Settings, id: &str) {
    for (app, list) in &set.access {
        if list.iter().any(|x| x == id) {
            crate::appconf::notify(s, app);
        }
    }
}

#[derive(Deserialize)]
struct NewProvider {
    #[serde(default)]
    name: String,
    kind: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    url: String,
}

async fn add_provider(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<NewProvider>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let p = match b.kind.as_str() {
        "anthropic" => {
            let key = text(&b.key, 512, "key")?;
            if key.len() < 12 {
                return Err(bad("key: the API key"));
            }
            Provider { kind: b.kind.clone(), url: services::ANTHROPIC.into(), key, name: text(&b.name, 60, "name")?, ..Default::default() }
        }
        "openai" => {
            Provider { kind: b.kind.clone(), url: url(&b.url)?, key: text(&b.key, 512, "key")?, name: text(&b.name, 60, "name")?, ..Default::default() }
        }
        _ => return Err(bad("kind: anthropic or openai")),
    };
    let p = Provider {
        id: format!("p{}", &strata_core::new_id()[..8]),
        name: if p.name.is_empty() {
            if p.kind == "anthropic" {
                "Claude".into()
            } else {
                "LLM".into()
            }
        } else {
            p.name.clone()
        },
        on: true,
        ..p
    };
    let data_dir = s.data_dir.clone();
    let p2 = p.clone();
    blocking(move || {
        edit(&data_dir, |set| {
            set.providers.push(p2);
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("IA : fournisseur {} ajouté par {}", p.name, me.username);
    s.revs.bump("ai");
    Ok(Json(p.public()))
}

#[derive(Deserialize)]
struct PatchProvider {
    on: bool,
}

async fn patch_provider(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<PatchProvider>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let data_dir = s.data_dir.clone();
    let id2 = id.clone();
    let set = blocking(move || {
        edit(&data_dir, |set| {
            let p = set.providers.iter_mut().find(|p| p.id == id2).ok_or("no such provider")?;
            p.on = b.on;
            Ok(set.clone())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("IA : fournisseur {id} {} par {}", if b.on { "activé" } else { "désactivé" }, me.username);
    tell_granted(&s, &set, &id);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

/// Retire un service, et ce qu'il permettait.
async fn remove_service(s: Shared, who: String, id: String, connector: bool) -> ApiResult<Json<Value>> {
    let data_dir = s.data_dir.clone();
    let id2 = id.clone();
    let before = blocking(move || {
        edit(&data_dir, |set| {
            let before = set.clone();
            let n = set.providers.len() + set.connectors.len();
            if connector {
                set.connectors.retain(|c| c.id != id2);
            } else {
                set.providers.retain(|p| p.id != id2);
            }
            if set.providers.len() + set.connectors.len() == n {
                return Err("no such service".to_string());
            }
            for l in set.access.values_mut() {
                l.retain(|x| *x != id2);
            }
            Ok(before)
        })
    })
    .await?
    .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    services::forget(&id);
    tracing::info!("IA : service {id} retiré par {who}");
    tell_granted(&s, &before, &id);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

async fn remove_provider(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    remove_service(s, me.username, id, false).await
}

#[derive(Deserialize)]
struct NewConnector {
    name: String,
    url: String,
    #[serde(default)]
    token: String,
}

async fn add_connector(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<NewConnector>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let name = text(&b.name, 60, "name")?;
    if name.is_empty() {
        return Err(bad("name: its name"));
    }
    let c = Connector { id: format!("c{}", &strata_core::new_id()[..8]), name, url: url(&b.url)?, token: text(&b.token, 4096, "token")? };
    let data_dir = s.data_dir.clone();
    let c2 = c.clone();
    blocking(move || {
        edit(&data_dir, |set| {
            set.connectors.push(c2);
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("IA : connecteur MCP {} ajouté par {}", c.name, me.username);
    s.revs.bump("ai");
    Ok(Json(c.public()))
}

async fn remove_connector(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    remove_service(s, me.username, id, true).await
}

#[derive(Deserialize)]
struct Access {
    app: String,
    service: String,
    on: bool,
}

/// Permet ou retire un service à un plugin (appliqué aussitôt ; le plugin relit ce qui lui est permis).
async fn put_access(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Access>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if s.apps.get(&b.app).is_none() {
        return Err((StatusCode::NOT_FOUND, "no such app".into()));
    }
    let data_dir = s.data_dir.clone();
    let (app, service, on) = (b.app.clone(), b.service.clone(), b.on);
    blocking(move || {
        edit(&data_dir, |set| {
            if !set.providers.iter().any(|p| p.id == service) && !set.connectors.iter().any(|c| c.id == service) {
                return Err("no such service".to_string());
            }
            let l = set.access.entry(app.clone()).or_default();
            l.retain(|x| *x != service);
            if on {
                l.push(service);
                l.sort();
            }
            if l.is_empty() {
                set.access.remove(&app);
            }
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("IA : {} {} {} ({})", b.app, if b.on { "peut utiliser" } else { "ne peut plus utiliser" }, b.service, me.username);
    crate::appconf::notify(&s, &b.app);
    s.revs.bump("ai");
    Ok(Json(json!({ "ok": true })))
}

/// Les modèles d'un fournisseur (bloquant).
pub fn models_of(s: &AppState, id: &str) -> Result<Vec<String>, String> {
    let set = load(&s.data_dir);
    let p = set.providers.iter().find(|p| p.id == id && p.on).ok_or("no such provider")?;
    services::models(p)
}

/// Les services permis à ce plugin (et allumés), avec leur clé.
pub fn granted_to(set: &Settings, app: &str) -> Vec<Value> {
    let allowed = set.access.get(app).cloned().unwrap_or_default();
    let mut out: Vec<Value> = set.providers.iter().filter(|p| p.on && allowed.contains(&p.id)).map(Provider::granted).collect();
    out.extend(set.connectors.iter().filter(|c| allowed.contains(&c.id)).map(Connector::granted));
    out
}

/// Pour le plugin (depuis la machine, `X-Strata-App`) : les services qu'il a le droit d'utiliser.
async fn granted(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let app = crate::hardware::gpu_queue::caller(&s, peer, &headers)?;
    let set = load(&s.data_dir);
    Ok(Json(json!({ "services": granted_to(&set, &app) })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadedBody {
    need: String,
    /// None : plus rien de chargé pour ce besoin.
    model: Option<String>,
    #[serde(default)]
    gpu: Option<String>,
    /// Ce qu'il prend, s'il le sait (Mo).
    #[serde(default)]
    memory_mb: Option<u64>,
}

/// Le plugin dit ce qu'il a chargé pour un besoin (ou plus rien).
async fn report_loaded(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(b): Json<LoadedBody>,
) -> ApiResult<Json<Value>> {
    let app = crate::hardware::gpu_queue::caller(&s, peer, &headers)?;
    let n = need_of(&s, &app, &b.need)?;
    if let Some(m) = &b.model {
        if !n.models.contains(m) || models::find(m).is_none() {
            return Err(bad(format!("{m} is not one of the models of {}", b.need)));
        }
    }
    if b.gpu.as_ref().is_some_and(|g| g.len() > 32) || b.memory_mb.is_some_and(|m| m > 1 << 22) {
        return Err(bad("gpu: a PCI address; memoryMb: MB"));
    }
    let pid = s.supervisor.status(&app).pid;
    {
        let mut l = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        l.retain(|x| !(x.app == app && x.need == b.need));
        if let Some(m) = b.model {
            l.push(Loaded { app: app.clone(), need: b.need.clone(), model: m, pci: b.gpu, memory: b.memory_mb.map(|m| m * MB), pid });
        }
    }
    s.revs.bump("ai");
    s.revs.bump("hardware");
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn need() -> AiNeed {
        AiNeed { id: "people.matte".into(), name: "Découpe".into(), models: vec!["modnet-yolox".into(), "maxine-aigs".into()], ..Default::default() }
    }

    #[test]
    fn the_choice_falls_back_to_the_default() {
        let mut set = Settings::default();
        let n = need();
        assert_eq!(active(&set, "graphics", &n).as_deref(), Some("modnet-yolox"));
        set.choices.entry("graphics".into()).or_default().insert("people.matte".into(), "maxine-aigs".into());
        assert_eq!(active(&set, "graphics", &n).as_deref(), Some("maxine-aigs"));
        // Un choix qui n'est plus l'un de ses modèles : le défaut.
        set.choices.entry("graphics".into()).or_default().insert("people.matte".into(), "gone".into());
        assert_eq!(active(&set, "graphics", &n).as_deref(), Some("modnet-yolox"));
    }

    #[test]
    fn a_licence_key_or_a_running_evaluation() {
        let m = models::find("maxine-aigs").unwrap();
        let mut set = Settings::default();
        let now = now_ms();
        assert!(!licensed(&set, m, now));
        set.licences.insert(m.id.clone(), Licence { key: String::new(), evaluation: Some(now - 10 * DAY_MS) });
        assert!(licensed(&set, m, now));
        assert_eq!(evaluation_left(&set.licences[&m.id], now), Some(80));
        set.licences.insert(m.id.clone(), Licence { key: String::new(), evaluation: Some(now - 91 * DAY_MS) });
        assert!(!licensed(&set, m, now), "the evaluation is over");
        set.licences.insert(m.id.clone(), Licence { key: "nvapi-1234567890".into(), evaluation: None });
        assert!(licensed(&set, m, now));
        assert!(licensed(&Settings::default(), models::find("modnet-yolox").unwrap(), now));
    }

    #[test]
    fn a_plugin_gets_only_what_it_may_use() {
        let mut set = Settings::default();
        set.providers.push(Provider {
            id: "p1".into(),
            name: "Claude".into(),
            kind: "anthropic".into(),
            url: services::ANTHROPIC.into(),
            key: "sk-ant-api03-xxxxxxxx".into(),
            on: true,
        });
        set.providers.push(Provider {
            id: "p2".into(),
            name: "Local".into(),
            kind: "openai".into(),
            url: "http://10.0.0.4:11434".into(),
            on: false,
            ..Default::default()
        });
        set.connectors.push(Connector { id: "c1".into(), name: "Rédaction".into(), url: "https://mcp.example/mcp".into(), token: "tok".into() });
        set.access.insert("graphics".into(), vec!["p1".into(), "p2".into()]);
        set.access.insert("newsroom".into(), vec!["c1".into()]);
        let g = granted_to(&set, "graphics");
        // Le fournisseur coupé n'est pas donné ; ni le connecteur, non permis.
        assert_eq!(g.len(), 1);
        assert_eq!((g[0]["id"].as_str(), g[0]["key"].as_str()), (Some("p1"), Some("sk-ant-api03-xxxxxxxx")));
        let n = granted_to(&set, "newsroom");
        assert_eq!((n.len(), n[0]["kind"].as_str(), n[0]["token"].as_str()), (1, Some("mcp"), Some("tok")));
        assert!(granted_to(&set, "livecut").is_empty());
    }
}
