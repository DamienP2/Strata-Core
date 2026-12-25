//! Les GPU prêtés aux plugins (docs/APPLIS.md, « Les GPU : baux et file d'attente »).
//!
//! Un plugin demande un GPU pour une tâche (`POST /api/hardware/gpus/leases`) :
//! - **temps réel** (un direct, un relais) : servi tout de suite, sur la carte choisie comme pour les
//!   tâches du Core (rôles, codecs, charge), ou le processeur ; jamais mis en pause ;
//! - **file d'attente** (extraction, export, transcodage, proxy) : démarré quand une carte a de la
//!   place — au plus `perCard` travaux à la fois sur une carte, et seulement dans ce que le temps
//!   réel et sa réserve laissent (`reserve` % de l'encodeur et du décodeur toujours gardés libres,
//!   pour qu'un direct qui arrive ait sa place tout de suite).
//!
//! Le plugin donne des nouvelles toutes les 2 s (`POST …/leases/{id}`, avec son avancement) ; la
//! réponse dit ce qu'il doit faire (`state` : `queued`, `running`, `paused`, `cancelled`) et sur
//! quelle carte. Sans nouvelles depuis 15 s, le bail est rendu. Un état plutôt qu'un ordre : un
//! message perdu ne change rien, le suivant dit la même chose.
//!
//! Quand le temps réel mord sur sa réserve, le Core met en pause le travail de la file le plus
//! récent de cette carte (puis un autre s'il le faut), et le reprend quand la place revient. Une carte qui vient
//! de changer attend `SETTLE` avant une autre décision (la charge mesurée suit avec retard).
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    gpu::{self, Gpu, ProcUse, ProcsByGpu},
    gpu_tasks::{self, choose, settings, Pick, Settings, Task, Work},
};
use crate::{
    api::{bad, require, ApiResult},
    auth::CurrentUser,
    guard,
    state::Shared,
};

/// Les nouvelles attendues d'un plugin, et le silence après lequel son bail est rendu.
pub const BEAT: Duration = Duration::from_secs(2);
pub const EXPIRE: Duration = Duration::from_secs(15);
/// Ce qu'un travail de la file est censé prendre de son moteur (%), tant qu'il n'est pas mesuré
/// (ses processus non donnés, ou une carte VA-API).
pub const JOB_LOAD: f32 = 20.0;
/// Après une mise en pause, un démarrage ou une reprise sur une carte : le temps que sa charge
/// mesurée le voie, avant une autre décision sur elle.
pub const SETTLE: Duration = Duration::from_secs(5);
/// La place à avoir en plus pour reprendre un travail mis en pause (pas de va-et-vient).
const MARGIN: f32 = 5.0;
/// Les baux d'un plugin, au plus.
const MAX_PER_APP: usize = 200;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Dans la file : attendre.
    Queued,
    /// Sur sa carte (ou le processeur, sans carte).
    Running,
    /// En pause (la place manque, ou à la main) : garder où il en est.
    Paused,
}

/// Un bail : une tâche d'un plugin sur un GPU.
#[derive(Clone, Debug)]
pub struct Lease {
    pub id: String,
    pub app: String,
    pub name: String,
    /// Ce qu'il fait, en clair (`MPEG-2 → H.264`).
    pub task: Option<String>,
    pub work: Work,
    pub codec: Option<String>,
    pub format: Option<String>,
    /// L'interface voulue (`nvenc`, `vaapi`), sinon n'importe laquelle.
    pub api: Option<String>,
    pub realtime: bool,
    /// Plus grand : plus tôt dans la file.
    pub priority: i32,
    pub status: Status,
    /// Mis en pause depuis la page : ne reprend que sur son ordre.
    pub held: bool,
    /// Sa carte ; en cours sans carte : le processeur.
    pub pick: Option<Pick>,
    /// Ses processus (mesurés sur une carte NVIDIA, et pas comptés deux fois).
    pub pids: Vec<u32>,
    pub progress: Option<f32>,
    /// × le temps réel.
    pub speed: Option<f32>,
    /// Secondes restantes.
    pub eta: Option<u64>,
    /// Depuis quand il tourne (le plus récent est mis en pause d'abord).
    pub since: Instant,
    pub beat: Instant,
}

impl Lease {
    /// Il travaille sur cette carte (en cours).
    pub fn on(&self, pci: &str) -> bool {
        self.status == Status::Running && self.pick.as_ref().is_some_and(|p| p.pci == pci)
    }

    fn job_on(&self, pci: &str) -> bool {
        !self.realtime && self.on(pci)
    }
}

static LEASES: Mutex<Vec<Lease>> = Mutex::new(Vec::new());
/// Les travaux annulés depuis la page : (plugin, id, quand) ; leur plugin l'apprend à ses
/// prochaines nouvelles.
static GONE: Mutex<Vec<(String, String, Instant)>> = Mutex::new(Vec::new());
/// Les cartes qui viennent de changer (voir `SETTLE`).
static SETTLING: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

fn leases() -> std::sync::MutexGuard<'static, Vec<Lease>> {
    LEASES.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn list() -> Vec<Lease> {
    leases().clone()
}

/// Pour les GPU simulés : sur cette carte, pour ce travail, les baux temps réel et les travaux de
/// la file en cours.
pub fn busy(pci: &str, work: Work) -> (usize, usize) {
    let l = leases();
    let on = |rt: bool| l.iter().filter(|x| x.realtime == rt && x.work == work && x.on(pci)).count();
    (on(true), on(false))
}

/// Ce que prend un travail de la file : mesuré par ses processus, sinon `JOB_LOAD` ; un travail qui
/// vient de démarrer n'est pas encore mesuré.
fn job_load(l: &Lease, procs: &ProcsByGpu, now: Instant) -> f32 {
    let Some(p) = &l.pick else { return 0.0 };
    let measured = procs.get(&p.pci).map(|m| {
        let mut u = ProcUse::default();
        l.pids.iter().filter_map(|pid| m.get(pid)).for_each(|x| u.add(x));
        (l.pids.iter().any(|pid| m.contains_key(pid)), l.work.of_proc(&u))
    });
    match measured {
        Some((true, v)) if now.duration_since(l.since) > SETTLE => v,
        Some((true, v)) => v.max(JOB_LOAD),
        _ => JOB_LOAD,
    }
}

fn live(g: &Gpu, work: Work) -> f32 {
    g.usage.as_ref().map_or(0.0, |u| work.of(u))
}

/// Ce que prennent les travaux de la file en cours sur cette carte, pour ce travail.
fn queued_load(g: &Gpu, work: Work, list: &[Lease], procs: &ProcsByGpu, now: Instant) -> f32 {
    list.iter().filter(|l| l.work == work && l.job_on(&g.pci)).map(|l| job_load(l, procs, now)).sum()
}

/// Les GPU vus par le temps réel : sans ce qu'y prennent les travaux de la file (ils lui laissent
/// la place), et le travail temps réel des plugins déjà placé.
pub fn realtime_view(mut gpus: Vec<Gpu>, procs: &ProcsByGpu) -> (Vec<Gpu>, Vec<(String, Work)>) {
    let list = leases();
    let now = Instant::now();
    view_without_jobs(&mut gpus, &list, procs, now);
    let placed = list.iter().filter(|l| l.realtime && l.status == Status::Running).filter_map(|l| Some((l.pick.as_ref()?.pci.clone(), l.work))).collect();
    (gpus, placed)
}

fn view_without_jobs(gpus: &mut [Gpu], list: &[Lease], procs: &ProcsByGpu, now: Instant) {
    for g in gpus.iter_mut() {
        let (enc, dec, ren) =
            (queued_load(g, Work::Encode, list, procs, now), queued_load(g, Work::Decode, list, procs, now), queued_load(g, Work::Render, list, procs, now));
        if let Some(u) = g.usage.as_mut() {
            u.encoder = (u.encoder - enc).max(0.0);
            u.decoder = (u.decoder - dec).max(0.0);
            u.gpu = (u.gpu - ren).max(0.0);
        }
    }
}

/// Une carte pour un bail temps réel (None : le processeur).
fn realtime_pick(gpus: &[Gpu], s: &Settings, l: &Lease, list: &[Lease], tasks: &[Task], procs: &ProcsByGpu, now: Instant) -> Option<Pick> {
    let mut view = gpus.to_vec();
    view_without_jobs(&mut view, list, procs, now);
    let mut placed = gpu_tasks::placed(tasks);
    placed
        .extend(list.iter().filter(|x| x.realtime && x.id != l.id && x.status == Status::Running).filter_map(|x| Some((x.pick.as_ref()?.pci.clone(), x.work))));
    choose(&view, s, l.work, l.codec.as_deref(), l.api.as_deref(), &placed)
}

/// Ce qui a changé, pour le journal.
#[derive(Debug, PartialEq)]
pub enum Change {
    Started(String),
    Paused(String),
    Resumed(String),
    Expired(String),
    Moved(String),
}

/// Le travail de la file et des baux, à un instant : les baux sans nouvelles rendus, le temps réel
/// d'une carte qui ne le prend plus déplacé, les travaux mis en pause si le temps réel manque de
/// place, puis repris ou démarrés là où il y en a.
pub fn plan(
    gpus: &[Gpu],
    s: &Settings,
    tasks: &[Task],
    procs: &ProcsByGpu,
    list: &mut Vec<Lease>,
    settling: &mut HashMap<String, Instant>,
    now: Instant,
) -> Vec<Change> {
    let mut out = Vec::new();
    list.retain(|l| {
        let alive = now.duration_since(l.beat) < EXPIRE;
        if !alive {
            out.push(Change::Expired(l.id.clone()));
        }
        alive
    });
    settling.retain(|_, at| now.duration_since(*at) < SETTLE);
    let fits = |l: &Lease| l.pick.as_ref().is_none_or(|p| gpus.iter().any(|g| g.pci == p.pci) && s.allows(&p.pci, l.work));
    // Le temps réel sur une carte qui ne le prend plus (son rôle, partie) : une autre, ou le processeur.
    for i in 0..list.len() {
        if list[i].realtime && !fits(&list[i]) {
            let pick = realtime_pick(gpus, s, &list[i], list, tasks, procs, now);
            list[i].pick = pick;
            out.push(Change::Moved(list[i].id.clone()));
        }
    }
    // Un travail en pause sur une carte qui ne le prend plus : de retour dans la file (le suivant
    // en cours finit là où il est).
    for l in list.iter_mut().filter(|l| !l.realtime && l.status == Status::Paused && l.pick.is_some()) {
        if !fits(l) {
            l.status = Status::Queued;
            l.pick = None;
            l.held = false;
        }
    }
    // Ce que le temps réel prend de chaque carte, mesuré avant tout changement : ce qui reste
    // au-delà de la réserve (gardée libre pour le temps réel qui arrive) est pour la file.
    let works = [Work::Encode, Work::Decode, Work::Render, Work::Ai];
    let mut budget: HashMap<(String, Work), f32> = HashMap::new();
    let mut used: HashMap<(String, Work), f32> = HashMap::new();
    for g in gpus {
        for w in works {
            let q = queued_load(g, w, list, procs, now);
            let rt = (live(g, w) - q).max(0.0);
            budget.insert((g.pci.clone(), w), 100.0 - s.reserve as f32 - rt);
            used.insert((g.pci.clone(), w), q);
        }
    }
    let quiet: Vec<&Gpu> = gpus.iter().filter(|g| !settling.contains_key(&g.pci)).collect();
    // La place manque : le plus récent d'abord.
    for g in quiet {
        for w in works {
            let key = (g.pci.clone(), w);
            while used[&key] > budget[&key] + 0.01 {
                let Some(i) = (0..list.len()).filter(|&i| list[i].work == w && list[i].job_on(&g.pci)).max_by_key(|&i| list[i].since) else { break };
                let load = job_load(&list[i], procs, now);
                list[i].status = Status::Paused;
                *used.get_mut(&key).unwrap() -= load;
                settling.insert(g.pci.clone(), now);
                out.push(Change::Paused(list[i].id.clone()));
            }
        }
    }
    let running = |list: &[Lease], pci: &str| list.iter().filter(|l| l.job_on(pci)).count();
    // Les travaux mis en pause faute de place reprennent d'abord, dans l'ordre de la file.
    for i in 0..list.len() {
        let l = &list[i];
        if l.realtime || l.status != Status::Paused || l.held {
            continue;
        }
        let Some(pci) = l.pick.as_ref().map(|p| p.pci.clone()) else { continue };
        let key = (pci.clone(), l.work);
        let (Some(b), Some(u)) = (budget.get(&key), used.get(&key)) else { continue };
        let load = JOB_LOAD;
        if settling.get(&pci).is_some_and(|at| *at != now) || running(list, &pci) >= s.per_card as usize || u + load > b - MARGIN {
            continue;
        }
        *used.get_mut(&key).unwrap() += load;
        list[i].status = Status::Running;
        list[i].since = now;
        settling.insert(pci, now);
        out.push(Change::Resumed(list[i].id.clone()));
    }
    // Puis la file, dans l'ordre : une carte qui a de la place, choisie comme pour le Core.
    for i in 0..list.len() {
        let l = &list[i];
        if l.realtime || l.status != Status::Queued {
            continue;
        }
        let (codec, api) = (l.codec.as_deref(), l.api.as_deref());
        if !gpus.iter().any(|g| gpu_tasks::capable(g, s, l.work, codec, api)) {
            // Aucune carte ne sait le faire : le processeur, tout de suite.
            list[i].status = Status::Running;
            list[i].pick = None;
            list[i].since = now;
            out.push(Change::Started(list[i].id.clone()));
            continue;
        }
        let room: Vec<Gpu> = gpus
            .iter()
            .filter(|g| {
                let key = (g.pci.clone(), l.work);
                settling.get(&g.pci).is_none_or(|at| *at == now)
                    && running(list, &g.pci) < s.per_card as usize
                    && budget.get(&key).zip(used.get(&key)).is_some_and(|(b, u)| u + JOB_LOAD <= *b)
            })
            .cloned()
            .collect();
        let mut placed = gpu_tasks::placed(tasks);
        placed.extend(list.iter().filter(|x| x.status == Status::Running).filter_map(|x| Some((x.pick.as_ref()?.pci.clone(), x.work))));
        let Some(pick) = choose(&room, s, l.work, codec, api, &placed) else { continue };
        *used.get_mut(&(pick.pci.clone(), l.work)).unwrap() += JOB_LOAD;
        settling.insert(pick.pci.clone(), now);
        list[i].status = Status::Running;
        list[i].pick = Some(pick);
        list[i].since = now;
        out.push(Change::Started(list[i].id.clone()));
    }
    out
}

/// Revoit les baux et la file maintenant (à chaque relevé des GPU, chaque demande d'un plugin, chaque
/// ordre de la page).
pub fn tick() {
    // Lus avant les verrous (les GPU simulés comptent les baux).
    let gpus = gpu::detect();
    let s = settings();
    let procs = gpu::processes();
    let tasks = gpu_tasks::tasks();
    let mut list = leases();
    let mut settling = SETTLING.lock().unwrap_or_else(|p| p.into_inner());
    let changes = plan(&gpus, &s, &tasks, &procs, &mut list, settling.get_or_insert_with(HashMap::new), Instant::now());
    for c in changes {
        let (what, id) = match &c {
            Change::Started(id) => ("lancée", id),
            Change::Paused(id) => ("en pause (le temps réel a besoin de la place)", id),
            Change::Resumed(id) => ("reprise", id),
            Change::Expired(id) => ("rendue : pas de nouvelles de son plugin", id),
            Change::Moved(id) => ("déplacée : sa carte ne prend plus ce travail", id),
        };
        tracing::info!("réservation GPU {id} {what}");
    }
    GONE.lock().unwrap_or_else(|p| p.into_inner()).retain(|(_, _, at)| at.elapsed() < Duration::from_secs(600));
}

// ---------- Ce qu'en voient le plugin et la page ----------

fn pick_json(p: &Pick) -> Value {
    json!({"pci": p.pci, "name": p.name, "api": p.api, "index": p.index, "node": p.node})
}

/// Ce que le plugin reçoit : quoi faire (`state`), sur quelle carte (`gpu`, null : le processeur).
fn answer(l: &Lease, list: &[Lease]) -> Value {
    let position =
        (l.status == Status::Queued).then(|| list.iter().filter(|x| !x.realtime && x.status == Status::Queued).position(|x| x.id == l.id).map(|p| p + 1));
    json!({
        "id": l.id,
        "state": l.status,
        "realtime": l.realtime,
        "gpu": if l.status == Status::Queued { Value::Null } else { l.pick.as_ref().map_or(Value::Null, pick_json) },
        "position": position.flatten(),
        "beat": BEAT.as_secs(),
        "expires": EXPIRE.as_secs(),
    })
}

/// La file pour la page : les travaux qui ne sont pas temps réel, dans l'ordre.
pub fn page(list: &[Lease], names: &HashMap<String, (String, String)>) -> Vec<Value> {
    list.iter()
        .filter(|l| !l.realtime)
        .map(|l| {
            let (app_name, icon) = names.get(&l.app).cloned().unwrap_or_else(|| (l.app.clone(), String::new()));
            json!({
                "id": l.id,
                "app": l.app,
                "appName": app_name,
                "appIcon": (!icon.is_empty()).then_some(icon),
                "name": l.name,
                "task": l.task,
                "work": l.work,
                "codec": l.codec,
                "format": l.format,
                "priority": l.priority,
                "state": l.status,
                "held": l.held,
                "gpu": l.pick.as_ref().map(|p| &p.pci),
                "card": l.pick.as_ref().map(|p| &p.name),
                "progress": l.progress,
                "speed": l.speed,
                "eta": l.eta,
            })
        })
        .collect()
}

// ---------- L'API des plugins ----------

/// Le plugin qui appelle : depuis la machine, nommé par `X-Strata-App`, installé et actif.
pub(crate) fn caller(s: &Shared, peer: SocketAddr, headers: &HeaderMap) -> ApiResult<String> {
    if !guard::this_machine(peer, headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let app = crate::sources::app_of(headers).ok_or_else(|| bad("X-Strata-App: the id of the app"))?;
    if !s.apps.get(&app).is_some_and(|a| a.active) {
        return Err(bad(format!("no active app: {app}")));
    }
    Ok(app)
}

fn text(v: Option<String>, max: usize, what: &str) -> ApiResult<Option<String>> {
    match v.map(|x| x.trim().to_string()).filter(|x| !x.is_empty()) {
        Some(x) if x.chars().count() > max || x.chars().any(char::is_control) => Err(bad(format!("{what}: {max} characters at most"))),
        x => Ok(x),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    name: String,
    #[serde(default)]
    task: Option<String>,
    work: Work,
    #[serde(default)]
    codec: Option<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    api: Option<String>,
    /// Faux : un travail de la file d'attente.
    #[serde(default = "yes")]
    realtime: bool,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    pids: Vec<u32>,
}

fn yes() -> bool {
    true
}

/// Un GPU pour une tâche : temps réel, servi tout de suite ; sinon, dans la file.
pub async fn ask(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(b): Json<Ask>) -> ApiResult<Json<Value>> {
    let app = caller(&s, peer, &headers)?;
    let name = text(Some(b.name), 120, "name")?.ok_or_else(|| bad("name: what it is"))?;
    let task = text(b.task, 120, "task")?;
    let codec = text(b.codec, 32, "codec")?.map(|c| c.to_lowercase());
    let format = text(b.format, 32, "format")?;
    let api = text(b.api, 16, "api")?;
    if api.as_deref().is_some_and(|a| a != "nvenc" && a != "vaapi") {
        return Err(bad("api: nvenc or vaapi"));
    }
    if b.pids.len() > 64 {
        return Err(bad("pids: 64 at most"));
    }
    let v = crate::api::blocking(move || {
        let gpus = gpu::detect();
        let st = settings();
        let procs = gpu::processes();
        let tasks = gpu_tasks::tasks();
        let now = Instant::now();
        let id = {
            let mut list = leases();
            if list.iter().filter(|l| l.app == app).count() >= MAX_PER_APP {
                return Err(bad(format!("{MAX_PER_APP} leases at most for an app")));
            }
            let mut l = Lease {
                id: strata_core::new_id(),
                app: app.clone(),
                name,
                task,
                work: b.work,
                codec,
                format,
                api,
                realtime: b.realtime,
                priority: b.priority.clamp(-100, 100),
                status: Status::Queued,
                held: false,
                pick: None,
                pids: b.pids,
                progress: None,
                speed: None,
                eta: None,
                since: now,
                beat: now,
            };
            if l.realtime {
                l.pick = realtime_pick(&gpus, &st, &l, &list, &tasks, &procs, now);
                l.status = Status::Running;
                tracing::info!("réservation GPU {} pour {} ({}) : {}", l.id, l.app, l.name, l.pick.as_ref().map_or("les processeurs", |p| p.name.as_str()));
            }
            let id = l.id.clone();
            // Dans la file : après ceux de même priorité ou plus.
            let at = list.iter().position(|x| !x.realtime && x.status == Status::Queued && x.priority < l.priority).unwrap_or(list.len());
            let at = if l.realtime { list.len() } else { at };
            list.insert(at, l);
            id
        };
        tick();
        let list = leases();
        let l = list.iter().find(|l| l.id == id).ok_or_else(|| bad("given back at once"))?;
        Ok::<_, (StatusCode, String)>(answer(l, &list))
    })
    .await??;
    Ok(Json(v))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Beat {
    progress: Option<f32>,
    speed: Option<f32>,
    eta: Option<u64>,
    pids: Option<Vec<u32>>,
}

fn gone(app: &str, id: &str) -> bool {
    GONE.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|(a, i, _)| a == app && i == id)
}

fn cancelled(id: &str) -> Value {
    json!({"id": id, "state": "cancelled", "gpu": null})
}

/// Des nouvelles du plugin (son avancement) ; la réponse dit quoi faire.
pub async fn beat(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let app = caller(&s, peer, &headers)?;
    let b: Beat = if body.iter().all(u8::is_ascii_whitespace) { Beat::default() } else { serde_json::from_slice(&body).map_err(bad)? };
    if b.pids.as_ref().is_some_and(|p| p.len() > 64) {
        return Err(bad("pids: 64 at most"));
    }
    let v = crate::api::blocking(move || {
        {
            let mut list = leases();
            let Some(l) = list.iter_mut().find(|l| l.id == id && l.app == app) else {
                drop(list);
                return if gone(&app, &id) { Ok(cancelled(&id)) } else { Err((StatusCode::NOT_FOUND, "no such lease (given back): ask again".to_string())) };
            };
            l.beat = Instant::now();
            if let Some(p) = b.progress {
                l.progress = Some(p.clamp(0.0, 100.0));
            }
            if b.speed.is_some() {
                l.speed = b.speed.filter(|v| v.is_finite() && *v >= 0.0);
            }
            if b.eta.is_some() {
                l.eta = b.eta;
            }
            if let Some(p) = b.pids {
                l.pids = p;
            }
        }
        tick();
        let list = leases();
        match list.iter().find(|l| l.id == id) {
            Some(l) => Ok(answer(l, &list)),
            None => Err((StatusCode::NOT_FOUND, "no such lease (given back): ask again".to_string())),
        }
    })
    .await??;
    Ok(Json(v))
}

/// Le bail rendu (la tâche finie, arrêtée ou en échec).
pub async fn give_back(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    let app = caller(&s, peer, &headers)?;
    let found = {
        let mut list = leases();
        let before = list.len();
        list.retain(|l| !(l.id == id && l.app == app));
        list.len() != before
    };
    if !found && !gone(&app, &id) {
        return Err((StatusCode::NOT_FOUND, "no such lease".into()));
    }
    GONE.lock().unwrap_or_else(|p| p.into_inner()).retain(|(a, i, _)| !(*a == app && *i == id));
    crate::api::blocking(tick).await?;
    Ok(Json(json!({"ok": true})))
}

/// Les baux du plugin (après un redémarrage du plugin, pour les reprendre).
pub async fn mine(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let app = caller(&s, peer, &headers)?;
    let list = leases();
    let v: Vec<Value> = list.iter().filter(|l| l.app == app).map(|l| answer(l, &list)).collect();
    Ok(Json(json!({ "leases": v })))
}

// ---------- Les ordres de la page ----------

#[derive(Deserialize)]
pub struct Order {
    /// `pause`, `resume`, `up`, `move` (avec `to`), `cancel`.
    action: String,
    /// `move` : sa place parmi ceux qui attendent (0 : le premier).
    #[serde(default)]
    to: Option<usize>,
}

/// Un ordre sur un travail de la file, appliqué aussitôt.
pub fn apply(list: &mut Vec<Lease>, id: &str, action: &str, to: Option<usize>) -> Result<Option<Lease>, String> {
    let i = list.iter().position(|l| l.id == id && !l.realtime).ok_or("no such job")?;
    match action {
        "pause" => {
            if list[i].status == Status::Queued {
                return Err("this job is waiting".into());
            }
            list[i].status = Status::Paused;
            list[i].held = true;
        }
        "resume" => list[i].held = false,
        "up" | "move" => {
            if list[i].status != Status::Queued {
                return Err("this job is not waiting".into());
            }
            let waiting: Vec<usize> = (0..list.len()).filter(|&k| !list[k].realtime && list[k].status == Status::Queued).collect();
            let here = waiting.iter().position(|&k| k == i).unwrap_or(0);
            let target = if action == "up" { here.saturating_sub(1) } else { to.ok_or("to: its place")?.min(waiting.len() - 1) };
            if target != here {
                let l = list.remove(i);
                // Les places sont relues sans lui.
                let waiting: Vec<usize> = (0..list.len()).filter(|&k| !list[k].realtime && list[k].status == Status::Queued).collect();
                let at = waiting.get(target).copied().unwrap_or_else(|| waiting.last().map_or(list.len(), |k| k + 1));
                list.insert(at, l);
            }
        }
        "cancel" => return Ok(Some(list.remove(i))),
        _ => return Err("action: pause, resume, up, move or cancel".into()),
    }
    Ok(None)
}

pub async fn order(CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(b): Json<Order>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let user = me.username.clone();
    crate::api::blocking(move || {
        let removed = {
            let mut list = leases();
            let pci = list.iter().find(|l| l.id == id).and_then(|l| l.pick.as_ref().map(|p| p.pci.clone()));
            let r = apply(&mut list, &id, &b.action, b.to).map_err(bad)?;
            if let (Some(pci), "pause" | "cancel") = (pci, b.action.as_str()) {
                SETTLING.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashMap::new).insert(pci, Instant::now());
            }
            r
        };
        if let Some(l) = removed {
            GONE.lock().unwrap_or_else(|p| p.into_inner()).push((l.app.clone(), l.id.clone(), Instant::now()));
        }
        tracing::info!("file GPU : {} {id} par {user}", b.action);
        tick();
        Ok::<_, (StatusCode, String)>(())
    })
    .await??;
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(pci: &str, api: &'static str, enc: f32) -> Gpu {
        Gpu {
            pci: pci.into(),
            name: format!("GPU {pci}"),
            index: (api == "nvenc").then_some(0),
            vendor: if api == "nvenc" { "nvidia" } else { "intel" },
            api: Some(api),
            encode: vec!["h264".into()],
            decode: vec!["h264".into()],
            ready: true,
            render_node: Some("/dev/dri/renderD128".into()),
            usage: Some(gpu::Usage { encoder: enc, ..Default::default() }),
            ..Gpu::default()
        }
    }

    fn job(id: &str, realtime: bool, now: Instant) -> Lease {
        Lease {
            id: id.into(),
            app: "extract".into(),
            name: id.into(),
            task: None,
            work: Work::Encode,
            codec: Some("h264".into()),
            format: None,
            api: None,
            realtime,
            priority: 0,
            status: Status::Queued,
            held: false,
            pick: None,
            pids: Vec::new(),
            progress: None,
            speed: None,
            eta: None,
            since: now,
            beat: now,
        }
    }

    /// Un tour du plan, les plugins ayant donné des nouvelles.
    fn go(
        gpus: &[Gpu],
        s: &Settings,
        tasks: &[Task],
        procs: &ProcsByGpu,
        list: &mut Vec<Lease>,
        settling: &mut HashMap<String, Instant>,
        now: Instant,
    ) -> Vec<Change> {
        list.iter_mut().for_each(|l| l.beat = now);
        plan(gpus, s, tasks, procs, list, settling, now)
    }

    fn states(list: &[Lease]) -> Vec<(String, Status, Option<String>)> {
        list.iter().map(|l| (l.id.clone(), l.status, l.pick.as_ref().map(|p| p.pci.clone()))).collect()
    }

    /// Ce que mesure la carte : le temps réel, plus `JOB_LOAD` par travail de la file en cours.
    fn measure(gpus: &mut [Gpu], rt: &[f32], list: &[Lease]) {
        for (g, r) in gpus.iter_mut().zip(rt) {
            let n = list.iter().filter(|l| l.job_on(&g.pci)).count() as f32;
            g.usage.as_mut().unwrap().encoder = r + JOB_LOAD * n;
        }
    }

    #[test]
    fn the_queue_starts_jobs_where_there_is_room_and_pauses_them_for_real_time() {
        let t0 = Instant::now();
        let s = Settings::default();
        let mut gpus = vec![card("a", "nvenc", 0.0), card("b", "vaapi", 0.0)];
        let mut list: Vec<Lease> = (1..=5).map(|i| job(&format!("j{i}"), false, t0)).collect();
        let mut settling = HashMap::new();
        let procs = ProcsByGpu::new();
        // Deux par carte au plus : quatre démarrent, le cinquième attend.
        let mut now = t0;
        for _ in 0..4 {
            measure(&mut gpus, &[10.0, 0.0], &list);
            go(&gpus, &s, &[], &procs, &mut list, &mut settling, now);
            now += SETTLE;
        }
        let st = states(&list);
        assert_eq!(st.iter().filter(|x| x.1 == Status::Running).count(), 4, "{st:?}");
        assert_eq!(st[4].1, Status::Queued);
        assert_eq!(st.iter().filter(|x| x.2.as_deref() == Some("a")).count(), 2);
        // Le temps réel monte sur « a » (50 %) : avec la réserve (30 %), il reste 20 % pour la file.
        // Le plus récent des deux est mis en pause.
        now += SETTLE;
        list.iter_mut().filter(|l| l.job_on("a")).enumerate().for_each(|(k, l)| l.since = t0 + Duration::from_secs(k as u64));
        let newest = list.iter().filter(|l| l.job_on("a")).max_by_key(|l| l.since).unwrap().id.clone();
        measure(&mut gpus, &[50.0, 0.0], &list);
        let c = go(&gpus, &s, &[], &procs, &mut list, &mut settling, now);
        assert_eq!(c, vec![Change::Paused(newest.clone())]);
        // Juste après, la carte se pose : rien d'autre.
        measure(&mut gpus, &[60.0, 0.0], &list);
        assert!(go(&gpus, &s, &[], &procs, &mut list, &mut settling, now + Duration::from_secs(1)).is_empty());
        // Le temps réel à 60 % : le deuxième aussi.
        now += SETTLE;
        let c = go(&gpus, &s, &[], &procs, &mut list, &mut settling, now);
        assert_eq!(c.len(), 1);
        assert!(!list.iter().any(|l| l.job_on("a")));
        // Il redescend (20 %) : ils reprennent, sur leur carte, avant que le cinquième ne démarre.
        now += SETTLE;
        measure(&mut gpus, &[20.0, 0.0], &list);
        let c = go(&gpus, &s, &[], &procs, &mut list, &mut settling, now);
        assert_eq!(c.iter().filter(|c| matches!(c, Change::Resumed(_))).count(), 2, "{c:?}");
        assert!(list.iter().find(|l| l.id == newest).unwrap().on("a"));
        assert_eq!(list[4].status, Status::Queued);
        // Le temps réel à 25 % : la place reste (25 + 30 + 40 < 100), rien ne bouge.
        now += SETTLE;
        measure(&mut gpus, &[25.0, 0.0], &list);
        assert!(go(&gpus, &s, &[], &procs, &mut list, &mut settling, now).is_empty());
    }

    #[test]
    fn hand_orders_reserve_and_cards() {
        let t0 = Instant::now();
        let mut s = Settings { per_card: 1, reserve: 50, ..Settings::default() };
        let gpus = vec![card("a", "nvenc", 0.0)];
        let mut list: Vec<Lease> = (1..=3).map(|i| job(&format!("j{i}"), false, t0)).collect();
        let mut settling = HashMap::new();
        let procs = ProcsByGpu::new();
        go(&gpus, &s, &[], &procs, &mut list, &mut settling, t0);
        assert_eq!(states(&list).iter().map(|x| x.1).collect::<Vec<_>>(), [Status::Running, Status::Queued, Status::Queued]);
        // Monter le troisième, puis le mettre en tête ; annuler, mettre en pause à la main.
        apply(&mut list, "j3", "up", None).unwrap();
        assert_eq!(list.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["j1", "j3", "j2"]);
        apply(&mut list, "j2", "move", Some(0)).unwrap();
        assert_eq!(list.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["j1", "j2", "j3"]);
        assert!(apply(&mut list, "j1", "up", None).is_err());
        apply(&mut list, "j1", "pause", None).unwrap();
        // Mis en pause à la main : la place se libère pour le suivant, lui ne reprend pas seul.
        let now = t0 + SETTLE * 2;
        go(&gpus, &s, &[], &procs, &mut list, &mut settling, now);
        assert_eq!((list[0].status, list[1].status), (Status::Paused, Status::Running));
        apply(&mut list, "j1", "resume", None).unwrap();
        go(&gpus, &s, &[], &procs, &mut list, &mut settling, now + SETTLE);
        assert_eq!(list[0].status, Status::Paused, "one at a time on this card");
        let gone = apply(&mut list, "j2", "cancel", None).unwrap().unwrap();
        assert_eq!(gone.id, "j2");
        go(&gpus, &s, &[], &procs, &mut list, &mut settling, now + SETTLE * 2);
        assert_eq!(list[0].status, Status::Running);
        // La réserve : à 10 % de temps réel avec 50 % gardés, 40 % pour la file (deux).
        s.per_card = 2;
        let mut g = gpus.clone();
        g[0].usage.as_mut().unwrap().encoder = 10.0 + JOB_LOAD;
        go(&g, &s, &[], &procs, &mut list, &mut settling, now + SETTLE * 3);
        assert_eq!(list[1].status, Status::Running, "{:?}", states(&list));
        // Une carte au rôle « décodage » ne prend plus d'encodage : le suivant attend (ou repart).
        s.roles.insert("a".into(), "decode".into());
        let mut more = vec![job("j9", false, t0)];
        go(&g, &s, &[], &procs, &mut more, &mut settling, now + SETTLE * 5);
        assert_eq!(more[0].status, Status::Running);
        assert!(more[0].pick.is_none(), "no card can: the processors");
    }

    #[test]
    fn real_time_is_served_at_once_and_silent_leases_expire() {
        let t0 = Instant::now();
        let s = Settings::default();
        let gpus = vec![card("a", "nvenc", 20.0), card("b", "vaapi", 50.0)];
        let mut list = vec![job("j1", false, t0)];
        let mut settling = HashMap::new();
        let procs = ProcsByGpu::new();
        plan(&gpus, &s, &[], &procs, &mut list, &mut settling, t0);
        assert_eq!(list[0].pick.as_ref().unwrap().pci, "a");
        // Le temps réel ne voit pas le travail de la file : « a » (20 − 20) plutôt que « b ».
        let rt = job("live", true, t0);
        let p = realtime_pick(&gpus, &s, &rt, &list, &[], &procs, t0).unwrap();
        assert_eq!((p.pci.as_str(), p.api, p.index), ("a", "nvenc", Some(0)));
        // Une carte pleine : l'autre ; toutes pleines : le processeur.
        let mut full = gpus.clone();
        full[0].usage.as_mut().unwrap().encoder = 100.0 + JOB_LOAD;
        assert_eq!(realtime_pick(&full, &s, &rt, &list, &[], &procs, t0).unwrap().pci, "b");
        full[1].usage.as_mut().unwrap().encoder = 99.0;
        assert!(realtime_pick(&full, &s, &rt, &list, &[], &procs, t0).is_none());
        // Un bail temps réel sur une carte désactivée : déplacé.
        let mut rt = rt;
        rt.status = Status::Running;
        rt.pick = Some(p);
        list.push(rt);
        let mut off = s.clone();
        off.roles.insert("a".into(), "off".into());
        let c = plan(&gpus, &off, &[], &procs, &mut list, &mut settling, t0 + SETTLE);
        assert!(c.contains(&Change::Moved("live".into())));
        assert_eq!(list[1].pick.as_ref().unwrap().pci, "b");
        // Sans nouvelles depuis 15 s : rendus.
        list[1].beat = t0 + SETTLE;
        let c = plan(&gpus, &s, &[], &procs, &mut list, &mut settling, t0 + EXPIRE + Duration::from_secs(1));
        assert_eq!(c.first(), Some(&Change::Expired("j1".into())));
        assert_eq!(list.len(), 1);
        let c = plan(&gpus, &s, &[], &procs, &mut list, &mut settling, t0 + SETTLE + EXPIRE);
        assert_eq!(c, vec![Change::Expired("live".into())]);
        assert!(list.is_empty());
    }
}
