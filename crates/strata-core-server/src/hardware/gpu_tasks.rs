//! Le travail des GPU (Réglages › Matériel › GPU) : le rôle de chaque GPU (tout, encodage,
//! décodage, désactivé) et la répartition (équilibrée, première carte), gardés dans `gpus.json` ;
//! où le Core met chacun de ses encodages et décodages (`lease`), et qui travaille sur chaque GPU
//! (le Core, tâche par tâche, et les applis, processus par processus).
//!
//! Chaque tâche du Core (une sortie réseau qui encode, une entrée qui décode, un relais) prend un
//! GPU au départ de son ffmpeg et le rend à l'arrêt : équilibrée, celui qui travaille le moins (son
//! encodeur ou son décodeur mesuré, et les tâches que le Core y a déjà mises) ; première carte, la
//! première NVIDIA, sinon la première VA-API. Un GPU qui refuse : le processeur, compté. Une
//! carte pleine (son moteur à 95 %, ses sessions NVENC prises) n'est pas choisie.
//!
//! Les plugins demandent leur GPU de la même façon (`gpu_queue` : baux temps réel et file
//! d'attente des travaux qui ne le sont pas).
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::gpu::{self, Gpu, ProcUse};
use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    resources::Owner,
    state::Shared,
};

/// Le travail demandé à un GPU.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Work {
    Encode,
    Decode,
    /// Le rendu (3D, calcul) : le GPU lui-même, sur une carte au rôle « tout ».
    Render,
    /// Un modèle d'IA (Réglages › Système › IA) : le GPU et sa mémoire, sur une carte au rôle
    /// « tout » ou « IA ».
    Ai,
}

impl Work {
    /// Ce qu'il prend d'une carte : son encodeur, son décodeur, ou le GPU (rendu).
    pub fn of(self, u: &gpu::Usage) -> f32 {
        match self {
            Work::Encode => u.encoder,
            Work::Decode => u.decoder,
            Work::Render | Work::Ai => u.gpu,
        }
    }

    pub fn of_proc(self, u: &ProcUse) -> f32 {
        match self {
            Work::Encode => u.encoder,
            Work::Decode => u.decoder,
            Work::Render | Work::Ai => u.gpu,
        }
    }
}

pub const ROLES: [&str; 5] = ["all", "encode", "decode", "ai", "off"];
pub const MODES: [&str; 2] = ["balance", "first"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `balance` (le moins chargé) ou `first` (la première carte).
    pub mode: String,
    /// Le rôle de chaque GPU (par son pci) : `encode`, `decode`, `ai`, `off` ; absent : `all`.
    pub roles: BTreeMap<String, String>,
    /// La réserve temps réel (%, 0 à 80) de l'encodeur et du décodeur : les travaux de la file
    /// d'attente n'ont que le reste.
    pub reserve: u8,
    /// Les travaux de la file en cours en même temps sur une carte (1 à 8).
    pub per_card: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mode: "balance".into(), roles: BTreeMap::new(), reserve: 30, per_card: 2 }
    }
}

impl Settings {
    pub fn role(&self, pci: &str) -> &str {
        self.roles.get(pci).map_or("all", String::as_str)
    }

    pub fn allows(&self, pci: &str, work: Work) -> bool {
        match self.role(pci) {
            "off" => false,
            "encode" => work == Work::Encode,
            "decode" => work == Work::Decode,
            "ai" => work == Work::Ai,
            "all" => true,
            _ => false,
        }
    }

    fn check(&mut self) -> Result<(), String> {
        if !MODES.contains(&self.mode.as_str()) {
            return Err("mode: balance or first".into());
        }
        if let Some((_, r)) = self.roles.iter().find(|(_, r)| !ROLES.contains(&r.as_str())) {
            return Err(format!("{r} is not a role (all, encode, decode, ai, off)"));
        }
        if self.reserve > 80 {
            return Err("reserve: 0 to 80 %".into());
        }
        if !(1..=8).contains(&self.per_card) {
            return Err("perCard: 1 to 8".into());
        }
        self.roles.retain(|_, r| r != "all");
        Ok(())
    }
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("gpus.json")
}

/// Les réglages, lus au démarrage du Core puis tenus ici (chaque départ de tâche les consulte).
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

pub fn init(data_dir: &Path) {
    let s = strata_core::files::read_json::<Settings>(&path(data_dir)).and_then(|mut s| s.check().ok().map(|_| s)).unwrap_or_default();
    *SETTINGS.lock().unwrap_or_else(|p| p.into_inner()) = Some(s);
}

pub fn settings() -> Settings {
    SETTINGS.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or_default()
}

// ---------- Les tâches du Core ----------

/// Une tâche du Core sur un GPU.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    #[serde(skip)]
    pub id: u64,
    pub pci: String,
    pub work: Work,
    /// `output` (sortie réseau), `input` (entrée réseau), `relay` (relais d'une source).
    pub kind: &'static str,
    pub name: String,
    pub codec: Option<String>,
    pub format: Option<String>,
    pub kbps: Option<u32>,
    /// Son ffmpeg.
    #[serde(skip)]
    pub pids: Vec<u32>,
    /// Son GPU ne prend plus ce travail (son rôle a changé) : la tâche repart ailleurs.
    #[serde(skip)]
    pub stale: bool,
}

static TASKS: Mutex<Vec<Task>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
static FALLBACKS: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

pub fn tasks() -> Vec<Task> {
    TASKS.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Les tâches du Core sur ce GPU pour ce travail.
pub fn count(pci: &str, work: Work) -> usize {
    TASKS.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|t| t.pci == pci && t.work == work).count()
}

/// Un GPU refusé (pilote, sessions épuisées, codec) : la tâche est passée au processeur.
pub fn fallback(pci: &str) {
    *FALLBACKS.lock().unwrap_or_else(|p| p.into_inner()).entry(pci.to_string()).or_default() += 1;
}

pub fn fallbacks(pci: &str) -> u64 {
    FALLBACKS.lock().unwrap_or_else(|p| p.into_inner()).get(pci).copied().unwrap_or(0)
}

/// Le GPU donné à une tâche, et comment le viser.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub pci: String,
    /// Son nom (`NVIDIA RTX A4000`).
    pub name: String,
    /// `nvenc` (NVENC/NVDEC) ou `vaapi`.
    pub api: &'static str,
    /// NVIDIA : son numéro (`-gpu`, `-hwaccel_device`).
    pub index: Option<u32>,
    /// VA-API : son nœud de rendu.
    pub node: Option<String>,
}

/// Une tâche inscrite sur un GPU, tant qu'elle tourne (rendue en la lâchant).
#[derive(Debug)]
pub struct Lease {
    id: u64,
    pub pick: Pick,
}

impl Lease {
    fn with(&self, f: impl FnOnce(&mut Task)) {
        if let Some(t) = TASKS.lock().unwrap_or_else(|p| p.into_inner()).iter_mut().find(|t| t.id == self.id) {
            f(t);
        }
    }

    /// Son ffmpeg (un seul à la fois).
    pub fn pid(&self, pid: u32) {
        self.with(|t| t.pids = vec![pid]);
    }

    /// Ce qu'elle encode ou décode, dès que c'est connu.
    pub fn detail(&self, codec: Option<&str>, format: Option<&str>, kbps: Option<u32>) {
        self.with(|t| {
            if let Some(c) = codec {
                t.codec = Some(c.to_string());
            }
            if let Some(f) = format {
                t.format = Some(f.to_string());
            }
            if kbps.is_some() {
                t.kbps = kbps;
            }
        });
    }

    /// Son GPU ne prend plus ce travail : à relancer (un autre GPU, ou le processeur).
    pub fn stale(&self) -> bool {
        TASKS.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|t| t.id == self.id && t.stale)
    }

    /// Le GPU a refusé : compté, la tâche passe au processeur.
    pub fn fallback(&self) {
        fallback(&self.pick.pci);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        TASKS.lock().unwrap_or_else(|p| p.into_inner()).retain(|t| t.id != self.id);
    }
}

/// Ce que pèse un GPU pour ce travail : son encodeur, son décodeur ou le GPU mesuré (%), et le
/// travail déjà mis dessus (`placed` : pci et travail ; ce qui démarre n'est pas encore mesuré).
fn load(g: &Gpu, work: Work, placed: &[(String, Work)]) -> f32 {
    let live = g.usage.as_ref().map_or(0.0, |u| work.of(u));
    let mine = placed.iter().filter(|(pci, _)| *pci == g.pci).map(|(_, w)| if *w == work { 10.0 } else { 3.0 }).sum::<f32>();
    live + mine
}

/// Une carte pleine pour ce travail : son moteur à 95 %, ou ses sessions NVENC toutes prises.
fn full(g: &Gpu, work: Work) -> bool {
    let Some(u) = &g.usage else { return false };
    work.of(u) >= 95.0 || (work == Work::Encode && matches!((g.nvenc_limit, u.sessions), (Some(l), Some(n)) if l > 0 && n >= l))
}

/// Ce GPU sait faire ce travail, et son rôle le permet (qu'il ait de la place ou non).
pub fn capable(g: &Gpu, s: &Settings, work: Work, codec: Option<&str>, api: Option<&str>) -> bool {
    let list = match work {
        Work::Encode => &g.encode,
        Work::Decode => &g.decode,
        Work::Render | Work::Ai => return g.ready && g.api.is_some() && api.is_none_or(|a| g.api == Some(a)) && s.allows(&g.pci, work),
    };
    g.ready
        && g.api.is_some()
        && api.is_none_or(|a| g.api == Some(a))
        && s.allows(&g.pci, work)
        && !list.is_empty()
        && codec.is_none_or(|c| list.iter().any(|x| x == c))
}

/// Les tâches du Core, comme travail placé.
pub fn placed(tasks: &[Task]) -> Vec<(String, Work)> {
    tasks.iter().map(|t| (t.pci.clone(), t.work)).collect()
}

/// Le GPU pour ce travail : prêt, son rôle le permet, il sait ce codec (`None` : n'importe lequel)
/// par cette interface (`None` : n'importe laquelle), il n'est pas plein ; selon la répartition.
pub fn choose(gpus: &[Gpu], s: &Settings, work: Work, codec: Option<&str>, api: Option<&str>, placed: &[(String, Work)]) -> Option<Pick> {
    let ok = |g: &&Gpu| capable(g, s, work, codec, api) && !full(g, work);
    // NVIDIA d'abord à charge égale (comme avant : la première NVIDIA, sinon la première VA-API).
    let rank = |g: &Gpu| (g.api != Some("nvenc"), g.pci.clone());
    let g = if s.mode == "first" {
        gpus.iter().filter(ok).min_by_key(|g| rank(g))
    } else {
        gpus.iter().filter(ok).min_by(|a, b| load(a, work, placed).total_cmp(&load(b, work, placed)).then_with(|| rank(a).cmp(&rank(b))))
    }?;
    let api = g.api?;
    Some(Pick {
        pci: g.pci.clone(),
        name: g.name.clone(),
        api,
        index: if api == "nvenc" { g.index } else { None },
        node: if api == "vaapi" { Some(g.render_node.clone().unwrap_or_else(|| "/dev/dri/renderD128".into())) } else { None },
    })
}

/// Un GPU pour une tâche du Core (`kind`, `name` : ce qu'elle est, pour la page), inscrite dessus
/// tant que le `Lease` est tenu. None : aucun GPU ne le fait (le processeur).
/// Temps réel : les travaux de la file d'attente sur une carte lui laissent la place (mis en pause).
pub fn lease(work: Work, codec: Option<&str>, api: Option<&str>, kind: &'static str, name: &str) -> Option<Lease> {
    // Lus avant le verrou des tâches (les GPU simulés les comptent).
    let gpus = gpu::detect();
    let procs = gpu::processes();
    let s = settings();
    let mut tasks = TASKS.lock().unwrap_or_else(|p| p.into_inner());
    let (gpus, mut placed) = super::gpu_queue::realtime_view(gpus, &procs);
    placed.extend(self::placed(&tasks));
    let pick = choose(&gpus, &s, work, codec, api, &placed)?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    tasks.push(Task {
        id,
        pci: pick.pci.clone(),
        work,
        kind,
        name: name.to_string(),
        codec: codec.map(str::to_string),
        format: None,
        kbps: None,
        pids: Vec::new(),
        stale: false,
    });
    drop(tasks);
    super::gpu_queue::tick();
    Some(Lease { id, pick })
}

/// La carte des modèles d'IA : une NVIDIA prête dont le rôle permet l'IA (celles au rôle « IA »
/// d'abord) ; première carte : la première, équilibrée : celle qui a le plus de mémoire libre.
pub fn ai_card<'a>(gpus: &'a [Gpu], s: &Settings) -> Option<&'a Gpu> {
    let free = |g: &Gpu| g.memory_mb.unwrap_or(0).saturating_sub(g.usage.as_ref().map_or(0, |u| u.memory_used_mb));
    let ok: Vec<&Gpu> = gpus.iter().filter(|g| g.vendor == "nvidia" && g.ready && g.memory_mb.is_some() && s.allows(&g.pci, Work::Ai)).collect();
    let pool: Vec<&Gpu> = if ok.iter().any(|g| s.role(&g.pci) == "ai") { ok.into_iter().filter(|g| s.role(&g.pci) == "ai").collect() } else { ok };
    if s.mode == "first" {
        pool.into_iter().min_by(|a, b| a.pci.cmp(&b.pci))
    } else {
        pool.into_iter().max_by(|a, b| free(a).cmp(&free(b)).then_with(|| b.pci.cmp(&a.pci)))
    }
}

/// Un GPU peut faire ce travail (l'estimation du coût d'une source).
pub fn can(work: Work) -> bool {
    choose(&gpu::detect(), &settings(), work, None, None, &[]).is_some()
}

/// Les rôles ont changé : les tâches sur un GPU qui ne prend plus leur travail repartent.
fn revise(s: &Settings) {
    for t in TASKS.lock().unwrap_or_else(|p| p.into_inner()).iter_mut() {
        if !s.allows(&t.pci, t.work) {
            t.stale = true;
        }
    }
}

// ---------- Qui travaille sur chaque GPU ----------

/// Un travail sur un GPU : une tâche du Core, ou les processus d'une appli (ou du système).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Consumer {
    /// `core`, l'id de l'appli, ou `system`.
    pub app: String,
    pub app_name: Option<String>,
    /// L'icône de l'appli (celle de sa fiche).
    pub app_icon: Option<String>,
    /// Une tâche du Core : `output`, `input`, `relay`.
    pub kind: Option<&'static str>,
    /// Son nom (une tâche du Core : son flux ; un processus : sa tâche, sinon son programme).
    pub name: String,
    pub work: Vec<Work>,
    pub codec: Option<String>,
    pub format: Option<String>,
    pub kbps: Option<u32>,
    /// Ce qu'il prend (rien de mesuré : None).
    #[serde(rename = "use")]
    pub usage: Option<ProcUse>,
    /// Sa mémoire (octets) quand rien n'est mesuré : un modèle d'IA, dit par son plugin ou estimé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<u64>,
}

/// Les processus qui ont ce nœud de rendu ouvert (VA-API : rien ne mesure ce que chacun prend).
fn opened(pids: impl Iterator<Item = u32>, node: &str) -> Vec<u32> {
    pids.filter(|pid| {
        std::fs::read_dir(format!("/proc/{pid}/fd"))
            .map(|r| r.flatten().any(|e| std::fs::read_link(e.path()).is_ok_and(|l| l.as_os_str() == node)))
            .unwrap_or(false)
    })
    .collect()
}

/// Qui travaille sur ce GPU : les tâches du Core (leur ffmpeg mesuré), les baux des plugins (leurs
/// processus mesurés, s'ils les ont donnés), puis les autres processus mesurés (`procs`, NVIDIA) ou
/// qui ont son nœud ouvert (`opened`, VA-API), regroupés par appli et tâche.
pub fn consumers(
    g: &Gpu,
    tasks: &[Task],
    leases: &[super::gpu_queue::Lease],
    procs: Option<&HashMap<u32, ProcUse>>,
    opened: &[u32],
    owners: &HashMap<u32, Owner>,
) -> Vec<Consumer> {
    let mut out: Vec<Consumer> = Vec::new();
    let mut mine: Vec<u32> = Vec::new();
    let order = |k: &str| ["output", "input", "relay"].iter().position(|x| *x == k).unwrap_or(3);
    let mut list: Vec<&Task> = tasks.iter().filter(|t| t.pci == g.pci).collect();
    list.sort_by(|a, b| order(a.kind).cmp(&order(b.kind)).then(a.name.cmp(&b.name)));
    for t in list {
        mine.extend(&t.pids);
        out.push(Consumer {
            app: "core".into(),
            kind: Some(t.kind),
            name: t.name.clone(),
            work: vec![t.work],
            codec: t.codec.clone(),
            format: t.format.clone(),
            kbps: t.kbps,
            usage: procs.map(|m| {
                let mut u = ProcUse::default();
                t.pids.iter().filter_map(|p| m.get(p)).for_each(|x| u.add(x));
                u
            }),
            ..Consumer::default()
        });
    }
    for l in leases.iter().filter(|l| l.on(&g.pci)) {
        mine.extend(&l.pids);
        out.push(Consumer {
            app: l.app.clone(),
            name: l.name.clone(),
            work: vec![l.work],
            codec: l.codec.clone(),
            format: l.format.clone(),
            usage: procs.filter(|_| !l.pids.is_empty()).map(|m| {
                let mut u = ProcUse::default();
                l.pids.iter().filter_map(|p| m.get(p)).for_each(|x| u.add(x));
                u
            }),
            ..Consumer::default()
        });
    }
    let mut others: BTreeMap<(String, String), Consumer> = BTreeMap::new();
    let mut pids: Vec<(u32, Option<ProcUse>)> = procs.map(|m| m.iter().map(|(p, u)| (*p, Some(*u))).collect()).unwrap_or_default();
    pids.extend(opened.iter().filter(|p| !pids.iter().any(|(q, _)| q == *p)).map(|p| (*p, None)).collect::<Vec<_>>());
    for (pid, u) in pids {
        if mine.contains(&pid) {
            continue;
        }
        let (app, name) = match owners.get(&pid) {
            Some(o) => (o.app.clone(), o.task.clone().unwrap_or_else(|| o.program.clone())),
            None => {
                ("system".to_string(), std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|s| s.trim().to_string()).unwrap_or_else(|_| pid.to_string()))
            }
        };
        let c = others.entry((app.clone(), name.clone())).or_insert_with(|| Consumer { app, name, ..Consumer::default() });
        if let Some(u) = u {
            c.usage.get_or_insert_with(ProcUse::default).add(&u);
        }
    }
    for mut c in others.into_values() {
        if let Some(u) = &c.usage {
            if u.encoder > 0.0 {
                c.work.push(Work::Encode);
            }
            if u.decoder > 0.0 {
                c.work.push(Work::Decode);
            }
        }
        out.push(c);
    }
    out
}

/// Des travaux simulés (`STRATA_FAKE_GPU`) : des applis sur le premier GPU NVIDIA et le premier
/// Intel, pour voir la page.
fn fake_consumers(g: &Gpu, first_of_vendor: bool) -> Vec<Consumer> {
    if !first_of_vendor {
        return Vec::new();
    }
    let mb = |m: u64| m * 1_048_576;
    let c = |app: &str, name: &str, work: Vec<Work>, codec: &str, format: Option<&str>, u: Option<ProcUse>| Consumer {
        app: app.into(),
        app_name: Some(match app {
            "livecut" => "LiveCut".into(),
            "restream" => "Restream".into(),
            _ => "Multiviewer".into(),
        }),
        app_icon: Some(match app {
            "livecut" => "scissors".into(),
            "restream" => "radio".into(),
            _ => "layout-grid".into(),
        }),
        name: name.into(),
        work,
        codec: Some(codec.into()),
        format: format.map(str::to_string),
        usage: u,
        ..Consumer::default()
    };
    let core = |kind: &'static str, name: &str, work: Work, codec: &str, format: &str, kbps: Option<u32>, u: Option<ProcUse>| Consumer {
        app: "core".into(),
        kind: Some(kind),
        name: name.into(),
        work: vec![work],
        codec: Some(codec.into()),
        format: Some(format.into()),
        kbps,
        usage: u,
        ..Consumer::default()
    };
    match g.vendor {
        "nvidia" => vec![
            core("output", "YouTube", Work::Encode, "h264", "1080p50", Some(8000), Some(ProcUse { gpu: 3.0, encoder: 21.0, decoder: 0.0, memory: mb(410) })),
            core("output", "Régie B", Work::Encode, "h264", "1080p50", Some(12000), Some(ProcUse { gpu: 4.0, encoder: 24.0, decoder: 0.0, memory: mb(430) })),
            core("input", "Correspondant SRT", Work::Decode, "h264", "1080p25", None, Some(ProcUse { gpu: 1.0, encoder: 0.0, decoder: 9.0, memory: mb(220) })),
            c(
                "livecut",
                "Montage 1",
                vec![Work::Encode, Work::Decode],
                "h264",
                None,
                Some(ProcUse { gpu: 6.0, encoder: 13.0, decoder: 13.0, memory: mb(1250) }),
            ),
            c("restream", "Twitch", vec![Work::Decode], "h264", Some("720p60"), Some(ProcUse { gpu: 2.0, encoder: 0.0, decoder: 4.0, memory: mb(380) })),
        ],
        "intel" => vec![core("input", "Duplex RTMP", Work::Decode, "h264", "720p50", None, None)],
        _ => Vec::new(),
    }
}

/// La page GPU : chaque GPU, son rôle, ses 60 dernières secondes, qui y travaille ; la répartition.
pub fn view(s: &crate::state::AppState) -> Value {
    gpu::viewed();
    let gpus = gpu::detect();
    let settings = settings();
    let tasks = tasks();
    let leases = super::gpu_queue::list();
    let procs = gpu::processes();
    let owners = crate::resources::owners();
    let names: HashMap<String, (String, String)> =
        s.apps.list().into_iter().map(|a| (a.manifest.id.clone(), (a.manifest.name.clone(), a.manifest.icon.clone()))).collect();
    let fake = std::env::var("STRATA_FAKE_GPU").is_ok_and(|v| !v.trim().is_empty());
    let ai_pci = ai_card(&gpus, &settings).map(|g| g.pci.clone());
    let me = std::process::id();
    let none = HashMap::new();
    let list: Vec<Value> = gpus
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let measured = g.vendor == "nvidia" && g.usage.is_some();
            let open = match (&g.render_node, measured || fake) {
                (Some(node), false) => opened(owners.keys().copied().filter(|p| *p != me), node),
                _ => Vec::new(),
            };
            let mut who = consumers(g, &tasks, &leases, if measured { Some(procs.get(&g.pci).unwrap_or(&none)) } else { None }, &open, &owners);
            if fake && settings.role(&g.pci) != "off" {
                who.extend(fake_consumers(g, !gpus[..i].iter().any(|x| x.vendor == g.vendor)));
            }
            // Les modèles d'IA chargés par les plugins sur cette carte.
            crate::ai::gpu_rows(s, g, ai_pci.as_deref(), &mut who);
            for c in who.iter_mut().filter(|c| c.app != "core" && c.app != "system") {
                let (name, icon) = names.get(&c.app).cloned().unwrap_or_else(|| (c.app_name.clone().unwrap_or_else(|| c.app.clone()), String::new()));
                c.app_name = Some(name);
                if !icon.is_empty() {
                    c.app_icon = Some(icon);
                }
            }
            let mut v = json!(g);
            v["role"] = json!(settings.role(&g.pci));
            v["history"] = json!(gpu::history(&g.pci));
            v["consumers"] = json!(who);
            v["fallbacks"] = json!(fallbacks(&g.pci));
            v
        })
        .collect();
    let queue = super::gpu_queue::page(&leases, &names);
    json!({ "gpus": list, "mode": settings.mode, "reserve": settings.reserve, "perCard": settings.per_card, "queue": queue, "accel": super::gpu_libs::view(&s.data_dir) })
}

// ---------- L'API ----------

/// Les GPU, leur charge et qui y travaille (la page GPU les relit seuls).
pub async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(blocking(move || view(&s)).await?))
}

pub async fn get_settings(CurrentUser(me): CurrentUser) -> ApiResult<Json<Settings>> {
    require(me.admin)?;
    Ok(Json(settings()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    mode: Option<String>,
    reserve: Option<u8>,
    per_card: Option<u8>,
    /// Les rôles changés (les autres restent).
    #[serde(default)]
    roles: BTreeMap<String, String>,
}

/// Un rôle ou la répartition, appliqué aussitôt : seul ce qui est donné change. Les tâches du Core
/// sur un GPU qui ne prend plus leur travail repartent ailleurs.
pub async fn put_settings(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Patch>) -> ApiResult<Json<Settings>> {
    require(me.admin)?;
    let data_dir = s.data_dir.clone();
    let saved = blocking(move || {
        let mut g = SETTINGS.lock().unwrap_or_else(|p| p.into_inner());
        let mut next = g.clone().unwrap_or_default();
        if let Some(m) = b.mode {
            next.mode = m;
        }
        if let Some(r) = b.reserve {
            next.reserve = r;
        }
        if let Some(n) = b.per_card {
            next.per_card = n;
        }
        let roles_changed = !b.roles.is_empty();
        next.roles.extend(b.roles);
        next.check().map_err(bad)?;
        strata_core::files::write_json(&path(&data_dir), &next, false).map_err(|e| bad(format!("cannot save the GPU settings: {e}")))?;
        *g = Some(next.clone());
        drop(g);
        revise(&next);
        super::gpu_queue::tick();
        Ok::<_, (axum::http::StatusCode, String)>((next, roles_changed))
    })
    .await??;
    let (saved, roles_changed) = saved;
    // La carte des modèles d'IA peut changer : les plugins le savent.
    if roles_changed {
        crate::ai::notify_all(&s);
        s.revs.bump("ai");
    }
    tracing::info!("GPU : {} par {} ({:?}, réserve {} %, {} par carte)", saved.mode, me.username, saved.roles, saved.reserve, saved.per_card);
    Ok(Json(saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(pci: &str, api: &'static str, enc: f32, dec: f32) -> Gpu {
        Gpu {
            pci: pci.into(),
            index: (api == "nvenc").then_some(pci.len() as u32 % 2),
            vendor: if api == "nvenc" { "nvidia" } else { "intel" },
            api: Some(api),
            encode: vec!["h264".into()],
            decode: vec!["h264".into(), "hevc".into()],
            ready: true,
            render_node: Some(format!("/dev/dri/renderD{}", 128 + pci.len())),
            usage: Some(gpu::Usage { encoder: enc, decoder: dec, ..Default::default() }),
            ..Gpu::default()
        }
    }

    fn task(pci: &str, work: Work, pid: u32) -> Task {
        Task {
            id: pid as u64,
            pci: pci.into(),
            work,
            kind: "output",
            name: "Prog".into(),
            codec: None,
            format: None,
            kbps: None,
            pids: vec![pid],
            stale: false,
        }
    }

    #[test]
    fn the_least_loaded_or_the_first_card() {
        let gpus = vec![g("0000:00:02.0", "vaapi", 0.0, 0.0), g("0000:3b:00.0", "nvenc", 40.0, 5.0), g("0000:5e:00.0", "nvenc", 10.0, 50.0)];
        let mut s = Settings::default();
        let pick = |s: &Settings, w: Work, t: &[Task]| choose(&gpus, s, w, Some("h264"), None, &placed(t)).map(|p| p.pci);
        // Équilibrée : l'Intel ne fait rien.
        assert_eq!(pick(&s, Work::Encode, &[]).as_deref(), Some("0000:00:02.0"));
        // Avec deux tâches du Core dessus (20) : la NVIDIA la moins chargée (10).
        let t = [task("0000:00:02.0", Work::Encode, 1), task("0000:00:02.0", Work::Encode, 2)];
        assert_eq!(pick(&s, Work::Encode, &t).as_deref(), Some("0000:5e:00.0"));
        assert_eq!(pick(&s, Work::Decode, &t).as_deref(), Some("0000:3b:00.0"));
        // Première carte : la première NVIDIA, quelle que soit sa charge.
        s.mode = "first".into();
        assert_eq!(pick(&s, Work::Encode, &[]).as_deref(), Some("0000:3b:00.0"));
        // Ses rôles : désactivée, décodage seulement.
        s.roles.insert("0000:3b:00.0".into(), "off".into());
        s.roles.insert("0000:5e:00.0".into(), "decode".into());
        assert_eq!(pick(&s, Work::Encode, &[]).as_deref(), Some("0000:00:02.0"));
        assert_eq!(pick(&s, Work::Decode, &[]).as_deref(), Some("0000:5e:00.0"));
        // Un codec qu'aucun n'encode ; une interface imposée.
        assert!(choose(&gpus, &s, Work::Encode, Some("av1"), None, &[]).is_none());
        let p = choose(&gpus, &s, Work::Decode, Some("hevc"), Some("vaapi"), &[]).unwrap();
        assert_eq!((p.api, p.index, p.node.as_deref()), ("vaapi", None, Some("/dev/dri/renderD140")));
        let p = choose(&gpus, &s, Work::Decode, None, Some("nvenc"), &[]).unwrap();
        assert_eq!((p.api, p.index, p.node), ("nvenc", Some(0), None));
        let mut bad = Settings { mode: "x".into(), ..Settings::default() };
        assert!(bad.check().is_err());
        let mut ok = Settings { roles: [("a".to_string(), "all".to_string())].into(), ..Settings::default() };
        ok.check().unwrap();
        assert!(ok.roles.is_empty());
    }

    #[test]
    fn the_ai_card_follows_the_roles() {
        let mem = |pci: &str, total: u64, used: u64| Gpu {
            memory_mb: Some(total),
            usage: Some(gpu::Usage { memory_used_mb: used, ..Default::default() }),
            ..g(pci, "nvenc", 0.0, 0.0)
        };
        let gpus = vec![g("0000:00:02.0", "vaapi", 0.0, 0.0), mem("0000:3b:00.0", 8192, 6000), mem("0000:5e:00.0", 8192, 1000)];
        let mut s = Settings::default();
        // Équilibrée : la NVIDIA la plus libre (jamais l'Intel).
        assert_eq!(ai_card(&gpus, &s).map(|g| g.pci.as_str()), Some("0000:5e:00.0"));
        s.mode = "first".into();
        assert_eq!(ai_card(&gpus, &s).map(|g| g.pci.as_str()), Some("0000:3b:00.0"));
        // Une carte au rôle « IA » passe devant ; elle ne prend plus que l'IA.
        s.mode = "balance".into();
        s.roles.insert("0000:3b:00.0".into(), "ai".into());
        s.check().unwrap();
        assert_eq!(ai_card(&gpus, &s).map(|g| g.pci.as_str()), Some("0000:3b:00.0"));
        assert!(!s.allows("0000:3b:00.0", Work::Encode) && s.allows("0000:3b:00.0", Work::Ai));
        // Encodage seulement : pas d'IA.
        s.roles.insert("0000:3b:00.0".into(), "encode".into());
        s.roles.insert("0000:5e:00.0".into(), "off".into());
        assert!(ai_card(&gpus, &s).is_none());
    }

    #[test]
    fn leases_are_counted_moved_and_given_back() {
        std::env::set_var("STRATA_FAKE_GPU", "nvidia,intel");
        *SETTINGS.lock().unwrap() = Some(Settings::default());
        let a = lease(Work::Encode, Some("h264"), None, "output", "Prog").unwrap();
        let b = lease(Work::Encode, Some("h264"), None, "output", "Web").unwrap();
        // Équilibrée : la deuxième tâche va sur l'autre GPU (ou reste sur le premier, s'il travaille bien moins).
        assert!(count(&a.pick.pci, Work::Encode) >= 1);
        a.pid(4242);
        a.detail(Some("h264"), Some("1080p50"), Some(8000));
        let t = tasks().into_iter().find(|t| t.pids == [4242]).unwrap();
        assert_eq!((t.format.as_deref(), t.kbps), (Some("1080p50"), Some(8000)));
        // Son GPU désactivé : la tâche repart.
        let mut s = Settings::default();
        s.roles.insert(a.pick.pci.clone(), "off".into());
        revise(&s);
        assert!(a.stale());
        a.fallback();
        assert_eq!(fallbacks(&a.pick.pci), 1);
        let pci = a.pick.pci.clone();
        let before = count(&pci, Work::Encode);
        drop(a);
        assert_eq!(count(&pci, Work::Encode), before - 1);
        drop(b);
        // Qui y travaille : la tâche du Core (son ffmpeg mesuré), une appli, un processus inconnu.
        let gpu = g("0000:3b:00.0", "nvenc", 0.0, 0.0);
        let tasks = [task("0000:3b:00.0", Work::Encode, 10)];
        let procs: HashMap<u32, ProcUse> = [(10, ProcUse { encoder: 20.0, ..Default::default() }), (11, ProcUse { decoder: 5.0, ..Default::default() })].into();
        let owners: HashMap<u32, Owner> = [(11, Owner { app: "livecut".into(), task: Some("Montage 1".into()), program: "ffmpeg".into() })].into();
        let c = consumers(&gpu, &tasks, &[], Some(&procs), &[], &owners);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].app.as_str(), c[0].usage.unwrap().encoder), ("core", 20.0));
        assert_eq!((c[1].app.as_str(), c[1].name.as_str(), c[1].work.as_slice()), ("livecut", "Montage 1", &[Work::Decode][..]));
        std::env::remove_var("STRATA_FAKE_GPU");
    }
}
