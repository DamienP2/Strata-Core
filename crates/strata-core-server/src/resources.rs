//! Les ressources du serveur (Réglages › Vue d'ensemble) : processeurs, mémoire, disques, réseau,
//! ce que consomment le Core, chaque appli et le reste du système (processus par processus), et
//! les 10 dernières minutes. Relevé toutes les 2 s par un fil à part ; ce que chaque processus
//! prend des GPU, par un autre (nvidia-smi met une seconde à mesurer).
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    net::SocketAddr,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, State},
    http::HeaderMap,
    routing::get,
    Json, Router,
};
use serde::Serialize;
use serde_json::{json, Value};
use sysinfo::{Disks, Networks, Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::{
    api::{require, ApiResult},
    auth::CurrentUser,
    hardware::gpu::ProcUse,
    logs::now_ms,
    state::{AppState, Shared},
};

/// Points gardés : 10 minutes toutes les 2 s.
const HISTORY: usize = 300;
const EVERY: Duration = Duration::from_secs(2);
/// Les processus du système montrés (les plus gourmands).
const SYSTEM_PROCS: usize = 8;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub t: i64,
    /// % de tous les processeurs.
    pub cpu: f32,
    /// % de la mémoire.
    pub mem: f32,
    /// % du premier GPU (aucun : None).
    pub gpu: Option<f32>,
    /// Octets/s lus et écrits sur les disques.
    pub read: f64,
    pub write: f64,
    /// bit/s, les cartes réseau comptées (voir `NetSum`).
    pub rx: f64,
    pub tx: f64,
    /// bit/s [reçus, envoyés] de chaque carte physique.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub nets: BTreeMap<String, [f64; 2]>,
    /// Cœurs pris par le Core et chaque appli.
    pub apps: BTreeMap<String, f32>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub mount: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
    /// Celui des données du Core.
    pub data: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Net {
    pub name: String,
    /// bit/s.
    pub rx: f64,
    pub tx: f64,
    /// Une carte physique (ni pont, ni tunnel…).
    pub card: bool,
    /// Le débit de son lien monté, Mb/s (None : non monté, ou inconnu).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
}

/// Le réseau de la machine : les cartes physiques (pas les virtuelles : ponts, tunnels…).
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetSum {
    /// bit/s.
    pub rx: f64,
    pub tx: f64,
    /// La somme des débits des liens montés (b/s ; 0 : inconnue).
    pub cap: f64,
    /// Le débit de chaque lien monté (Mb/s), du plus rapide au plus lent.
    pub cards: Vec<u32>,
}

/// Un processus, ou plusieurs du même nom (sans tâche) : ce qu'ils prennent.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Proc {
    /// Sa tâche (`STRATA_TASK`) ou le nom de son programme.
    pub name: String,
    /// Nommé par sa tâche.
    pub task: bool,
    pub count: usize,
    pub cores: f32,
    pub memory: u64,
    /// Octets/s lus et écrits sur disque.
    pub read: f64,
    pub write: f64,
    /// Ce qu'il prend des GPU NVIDIA (rien de mesuré : None).
    pub gpu: Option<ProcUse>,
}

/// Ce que prend un programme (le Core, une appli et ses enfants, ou le reste du système).
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Use {
    /// `core`, l'id de l'appli, ou `system`.
    pub id: String,
    /// Cœurs (1,5 = un cœur et demi).
    pub cores: f32,
    /// Octets.
    pub memory: u64,
    pub processes: usize,
    /// Octets/s lus et écrits sur disque.
    pub read: f64,
    pub write: f64,
    pub gpu: Option<ProcUse>,
    /// Le détail, du plus gourmand au moins gourmand.
    pub procs: Vec<Proc>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    pub cpu: f32,
    pub per_core: Vec<f32>,
    pub load: [f64; 3],
    pub mem_used: u64,
    pub mem_total: u64,
    pub mem_available: u64,
    /// Le cache de fichiers (récupérable).
    pub mem_cache: u64,
    /// Les hugepages réservées (ST 2110) : prises, qu'un processus s'en serve ou non.
    pub mem_huge: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disks: Vec<Disk>,
    /// Octets/s lus et écrits sur les disques physiques.
    pub read: f64,
    pub write: f64,
    pub nets: Vec<Net>,
    pub net: NetSum,
    pub uses: Vec<Use>,
    /// Le reste : ce qui n'est ni le Core ni une appli.
    pub system: Use,
}

struct Inner {
    sys: System,
    disks: Disks,
    nets: Networks,
    at: Instant,
    /// Octets lus et écrits sur les disques au relevé d'avant.
    io: Option<(u64, u64)>,
    /// La tâche de chaque processus suivi (avec son heure de départ : un pid peut resservir).
    tasks: HashMap<Pid, (u64, Option<String>)>,
    now: Now,
    history: VecDeque<Point>,
}

/// Les relevés.
pub struct Resources {
    inner: Mutex<Option<Inner>>,
}

impl Default for Resources {
    fn default() -> Self {
        Resources { inner: Mutex::new(None) }
    }
}

const SKIP_FS: [&str; 8] = ["tmpfs", "devtmpfs", "squashfs", "overlay", "efivarfs", "ramfs", "nsfs", "fuse.snapfuse"];

/// Octets lus et écrits depuis le démarrage, d'après `/proc/diskstats` : les disques entiers
/// seulement (`is_disk`), pas leurs partitions ni les volumes posés dessus (comptés deux fois).
pub fn parse_diskstats(text: &str, is_disk: impl Fn(&str) -> bool) -> (u64, u64) {
    let mut r = (0, 0);
    for l in text.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 10 || !is_disk(f[2]) {
            continue;
        }
        let n = |i: usize| f[i].parse::<u64>().unwrap_or(0) * 512;
        r.0 += n(5);
        r.1 += n(9);
    }
    r
}

/// Le cache de fichiers, en octets (`Buffers` + `Cached` + `SReclaimable` de `/proc/meminfo`).
pub fn parse_cache(meminfo: &str) -> u64 {
    meminfo
        .lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| matches!(*k, "Buffers" | "Cached" | "SReclaimable"))
        .filter_map(|(_, v)| v.split_whitespace().next()?.parse::<u64>().ok())
        .sum::<u64>()
        * 1024
}

/// La mémoire réservée en hugepages (`Hugetlb`, toutes tailles de page).
pub fn parse_huge(meminfo: &str) -> u64 {
    meminfo.lines().filter_map(|l| l.strip_prefix("Hugetlb:")).filter_map(|v| v.split_whitespace().next()?.parse::<u64>().ok()).sum::<u64>() * 1024
}

/// Un disque physique (il a un appareil derrière lui) : pas une boucle, un volume LVM, un RAID logiciel.
fn physical_disk(name: &str) -> bool {
    std::path::Path::new("/sys/block").join(name).join("device").exists()
}

/// La tâche donnée par le programme qui l'a lancé (`STRATA_TASK`, voir docs/APPLIS.md).
fn task_of(pid: Pid) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    raw.split(|b| *b == 0).find_map(|kv| kv.strip_prefix(b"STRATA_TASK=")).map(|v| String::from_utf8_lossy(v).trim().to_string()).filter(|v| !v.is_empty())
}

/// Le nom d'un programme : son exécutable, sinon son nom court (un fil du noyau : sans son numéro).
fn program(p: &Process) -> String {
    let exe = p.exe().and_then(|e| e.file_name()).map(|n| n.to_string_lossy().trim_end_matches(" (deleted)").to_string());
    exe.filter(|n| !n.is_empty()).unwrap_or_else(|| p.name().to_string_lossy().split('/').next().unwrap_or_default().to_string())
}

fn add_gpu(a: &mut Option<ProcUse>, b: Option<&ProcUse>) {
    if let Some(b) = b {
        a.get_or_insert_with(ProcUse::default).add(b);
    }
}

/// Ce que chaque processus prend des GPU (tous additionnés), relevé par le fil `gpu-procs`.
fn gpu_procs() -> HashMap<u32, ProcUse> {
    crate::hardware::gpu::sum(crate::hardware::gpu::processes().into_values())
}

/// À qui est un processus suivi : le Core ou une appli, sa tâche (`STRATA_TASK`), son programme.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Owner {
    /// `core` ou l'id de l'appli.
    pub app: String,
    pub task: Option<String>,
    pub program: String,
}

/// Les processus du Core et des applis au dernier relevé (la page GPU dit qui y travaille).
static OWNERS: Mutex<Option<HashMap<u32, Owner>>> = Mutex::new(None);

pub fn owners() -> HashMap<u32, Owner> {
    OWNERS.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or_default()
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

impl Resources {
    /// Un relevé (bloquant) ; les applis : (id, pid de leur processus principal).
    pub fn sample(&self, apps: &[(String, u32)], data_dir: &std::path::Path) {
        let mut g = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let first = g.is_none();
        let inner = g.get_or_insert_with(|| Inner {
            sys: System::new(),
            disks: Disks::new_with_refreshed_list(),
            nets: Networks::new_with_refreshed_list(),
            at: Instant::now(),
            io: None,
            tasks: HashMap::new(),
            now: Now::default(),
            history: VecDeque::new(),
        });
        let dt = inner.at.elapsed().as_secs_f64().max(0.001);
        inner.at = Instant::now();
        let sys = &mut inner.sys;
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory().with_disk_usage().with_exe(UpdateKind::OnlyIfNotSet).without_tasks(),
        );
        inner.disks.refresh(true);
        inner.nets.refresh(true);
        let gpus = gpu_procs();

        // Ce que prend chaque programme : un processus et ses descendants. Les fils d'exécution
        // ne sont pas des processus (sysinfo les listerait sinon, chacun avec la mémoire de tout
        // le programme : 58 « processus » et 13 Go pour une appli qui en prend 220 Mo).
        let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for (pid, p) in sys.processes() {
            if p.thread_kind().is_some() {
                continue;
            }
            if let Some(parent) = p.parent() {
                children.entry(parent).or_default().push(*pid);
            }
        }
        // `skip` : les processus dont la descendance est comptée ailleurs (les applis, sous le Core).
        let tree = |root: Pid, skip: &[Pid]| -> Vec<Pid> {
            let mut out = Vec::new();
            let mut todo = vec![root];
            while let Some(pid) = todo.pop() {
                if sys.process(pid).is_some() {
                    out.push(pid);
                }
                todo.extend(children.get(&pid).into_iter().flatten().copied().filter(|c| !skip.contains(c)));
            }
            out
        };
        // Le Core : lui et ce qu'il lance pour lui-même (les ffmpeg qui reçoivent, encodent et
        // envoient), sans les applis.
        let app_pids: Vec<Pid> = apps.iter().map(|(_, pid)| Pid::from_u32(*pid)).collect();
        let mut trees = vec![("core".to_string(), tree(Pid::from_u32(std::process::id()), &app_pids))];
        for (id, pid) in apps {
            trees.push((id.clone(), tree(Pid::from_u32(*pid), &[])));
        }
        // La tâche de chaque processus suivi : lue une fois par processus.
        let followed: HashSet<Pid> = trees.iter().flat_map(|(_, t)| t.iter().copied()).collect();
        inner.tasks.retain(|pid, _| followed.contains(pid));
        for pid in &followed {
            let start = sys.process(*pid).map_or(0, Process::start_time);
            if inner.tasks.get(pid).is_none_or(|(s, _)| *s != start) {
                inner.tasks.insert(*pid, (start, task_of(*pid)));
            }
        }
        let tasks = &inner.tasks;
        let owners: HashMap<u32, Owner> = trees
            .iter()
            .flat_map(|(id, pids)| {
                pids.iter().filter_map(|pid| {
                    let p = sys.process(*pid)?;
                    Some((pid.as_u32(), Owner { app: id.clone(), task: tasks.get(pid).and_then(|(_, t)| t.clone()), program: program(p) }))
                })
            })
            .collect();
        *OWNERS.lock().unwrap_or_else(|p| p.into_inner()) = Some(owners);
        // Des processus, regroupés (même tâche, ou même programme sans tâche) et additionnés.
        let summarize = |id: String, pids: &mut dyn Iterator<Item = Pid>| -> Use {
            let mut u = Use { id, ..Use::default() };
            let mut groups: HashMap<(bool, String), Proc> = HashMap::new();
            for pid in pids {
                let Some(p) = sys.process(pid) else { continue };
                let task = tasks.get(&pid).and_then(|(_, t)| t.clone());
                let io = p.disk_usage();
                let (cores, read, write) = (p.cpu_usage() / 100.0, io.read_bytes as f64 / dt, io.written_bytes as f64 / dt);
                let gpu = gpus.get(&pid.as_u32());
                let g = groups.entry((task.is_some(), task.unwrap_or_else(|| program(p)))).or_default();
                for (cores_, memory, read_, write_, gpu_) in
                    [(&mut g.cores, &mut g.memory, &mut g.read, &mut g.write, &mut g.gpu), (&mut u.cores, &mut u.memory, &mut u.read, &mut u.write, &mut u.gpu)]
                {
                    *cores_ += cores;
                    *memory += p.memory();
                    *read_ += read;
                    *write_ += write;
                    add_gpu(gpu_, gpu);
                }
                g.count += 1;
                u.processes += 1;
            }
            u.procs = groups
                .into_iter()
                .map(|((task, name), mut p)| {
                    p.name = name;
                    p.task = task;
                    p.cores = round2(p.cores);
                    p.read = p.read.round();
                    p.write = p.write.round();
                    p
                })
                .collect();
            u.procs.sort_by(|a, b| b.cores.total_cmp(&a.cores).then(b.memory.cmp(&a.memory)).then(a.name.cmp(&b.name)));
            u.cores = round2(u.cores);
            u.read = u.read.round();
            u.write = u.write.round();
            u
        };
        let uses: Vec<Use> = trees.iter().map(|(id, pids)| summarize(id.clone(), &mut pids.iter().copied())).collect();

        // Les disques : leur place, et ce qui y est lu et écrit.
        let data = data_dir.canonicalize().unwrap_or_else(|_| data_dir.to_path_buf());
        let mut disks: Vec<Disk> = Vec::new();
        for d in inner.disks.list() {
            let fs = d.file_system().to_string_lossy().into_owned();
            let mount = d.mount_point().to_string_lossy().into_owned();
            if SKIP_FS.contains(&fs.as_str())
                || mount.starts_with("/snap")
                || mount.starts_with("/boot/efi")
                || disks.iter().any(|x| x.mount == mount)
                || d.total_space() == 0
            {
                continue;
            }
            disks.push(Disk { mount, fs, total: d.total_space(), free: d.available_space(), data: false });
        }
        // Le disque des données : le point de montage le plus long qui les contient.
        if let Some(i) = disks.iter().enumerate().filter(|(_, d)| data.starts_with(&d.mount)).max_by_key(|(_, d)| d.mount.len()).map(|(i, _)| i) {
            disks[i].data = true;
        }
        disks.sort_by(|a, b| b.data.cmp(&a.data).then(a.mount.cmp(&b.mount)));
        let io = parse_diskstats(&std::fs::read_to_string("/proc/diskstats").unwrap_or_default(), physical_disk);
        let (read, write) = inner.io.map_or((0.0, 0.0), |(r, w)| ((io.0.saturating_sub(r) as f64 / dt).round(), (io.1.saturating_sub(w) as f64 / dt).round()));
        inner.io = Some(io);

        // Le réseau : les cartes physiques, et le débit de leurs liens montés.
        let nics = crate::hardware::net::nics();
        let virt = |name: &str| nics.iter().any(|c| c.name == name && c.kind == Some("virtual"));
        let mut nets: Vec<Net> = inner
            .nets
            .iter()
            .filter(|(n, _)| *n != "lo" && !n.starts_with("veth") && !n.starts_with("docker"))
            .map(|(n, d)| Net {
                name: n.clone(),
                rx: (d.received() as f64 * 8.0 / dt).round(),
                tx: (d.transmitted() as f64 * 8.0 / dt).round(),
                card: !virt(n),
                speed: nics.iter().find(|c| &c.name == n && c.up != Some(false)).and_then(|c| c.speed),
            })
            .collect();
        nets.sort_by(|a, b| a.name.cmp(&b.name));
        let mut cards: Vec<u32> = nics.iter().filter(|c| c.kind != Some("virtual")).filter_map(|c| c.speed).collect();
        cards.sort_unstable_by(|a, b| b.cmp(a));
        // (Une somme vide de f64 vaut -0 : les sommes partent de 0.)
        let net = NetSum {
            rx: nets.iter().filter(|n| n.card).map(|n| n.rx).fold(0.0, |a, b| a + b),
            tx: nets.iter().filter(|n| n.card).map(|n| n.tx).fold(0.0, |a, b| a + b),
            cap: cards.iter().map(|s| *s as f64 * 1e6).fold(0.0, |a, b| a + b),
            cards,
        };

        // Le reste du système : ce que la machine prend, moins le Core et les applis (le disque :
        // ce que ses processus lisent et écrivent) ; le détail : ses processus les plus gourmands.
        let cpu = sys.global_cpu_usage();
        let mem_used = sys.total_memory().saturating_sub(sys.available_memory());
        let mut system = summarize(
            "system".into(),
            &mut sys.processes().iter().filter(|(pid, p)| p.thread_kind().is_none() && !followed.contains(pid)).map(|(pid, _)| *pid),
        );
        system.procs.truncate(SYSTEM_PROCS);
        system.cores = round2((cpu / 100.0 * sys.cpus().len() as f32 - uses.iter().map(|u| u.cores).sum::<f32>()).max(0.0));
        system.memory = mem_used.saturating_sub(uses.iter().map(|u| u.memory).sum());

        let gpu = if first { None } else { crate::hardware::gpu::detect().iter().find_map(|g| g.usage.as_ref().map(|u| u.gpu)) };
        let load = System::load_average();
        let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let now = Now {
            cpu: (cpu * 10.0).round() / 10.0,
            per_core: sys.cpus().iter().map(|c| c.cpu_usage().round()).collect(),
            load: [load.one, load.five, load.fifteen],
            mem_used,
            mem_total: sys.total_memory(),
            mem_available: sys.available_memory(),
            mem_cache: parse_cache(&meminfo),
            mem_huge: parse_huge(&meminfo),
            swap_used: sys.used_swap(),
            swap_total: sys.total_swap(),
            disks,
            read,
            write,
            nets,
            net,
            uses,
            system,
        };
        // Le premier relevé n'a pas encore de durée pour les processeurs, les disques et le réseau.
        if !first {
            let p = Point {
                t: now_ms(),
                cpu: now.cpu,
                mem: if now.mem_total > 0 { (now.mem_used as f64 / now.mem_total as f64 * 1000.0).round() as f32 / 10.0 } else { 0.0 },
                gpu,
                read: now.read,
                write: now.write,
                rx: now.net.rx,
                tx: now.net.tx,
                nets: now.nets.iter().filter(|n| n.card).map(|n| (n.name.clone(), [n.rx, n.tx])).collect(),
                apps: now.uses.iter().map(|u| (u.id.clone(), u.cores)).collect(),
            };
            if inner.history.len() == HISTORY {
                inner.history.pop_front();
            }
            inner.history.push_back(p);
        }
        inner.now = now;
    }

    pub fn now(&self) -> Option<Now> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|i| i.now.clone())
    }

    pub fn history(&self) -> Vec<Point> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|i| i.history.iter().cloned().collect()).unwrap_or_default()
    }
}

/// Les applis en marche : (id, pid).
fn running_apps(s: &AppState) -> Vec<(String, u32)> {
    s.supervisor.running().into_iter().filter_map(|id| s.supervisor.status(&id).pid.map(|p| (id, p))).collect()
}

/// Relève toutes les 2 s tant que le Core tourne.
pub fn start(s: &Shared) {
    let weak: Weak<AppState> = Arc::downgrade(s);
    std::thread::Builder::new()
        .name("resources".into())
        .spawn(move || loop {
            let Some(s) = weak.upgrade() else { return };
            s.resources.sample(&running_apps(&s), &s.data_dir);
            drop(s);
            std::thread::sleep(EVERY);
        })
        .ok();
    // Ce que chaque processus prend des GPU NVIDIA, toutes les 4 s (sans eux : rien n'est lancé).
    let weak: Weak<AppState> = Arc::downgrade(s);
    std::thread::Builder::new()
        .name("gpu-procs".into())
        .spawn(move || loop {
            if weak.strong_count() == 0 {
                return;
            }
            crate::hardware::gpu::watch_processes();
            std::thread::sleep(Duration::from_secs(4));
        })
        .ok();
    // La charge de chaque GPU, toutes les 2 s (ses 60 dernières secondes) ; sans GPU, revu toutes
    // les 30 s.
    let weak: Weak<AppState> = Arc::downgrade(s);
    std::thread::Builder::new()
        .name("gpu-usage".into())
        .spawn(move || loop {
            if weak.strong_count() == 0 {
                return;
            }
            let n = crate::hardware::gpu::sample();
            // Les baux des plugins et la file d'attente : revus à chaque relevé.
            crate::hardware::gpu_queue::tick();
            std::thread::sleep(if n == 0 { Duration::from_secs(30) } else { crate::hardware::gpu::EVERY });
        })
        .ok();
}

/// La machine, en quelques lignes (l'export pour le support).
pub fn system_text(s: &AppState) -> String {
    let mut sys = System::new();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let cfg = s.config.load();
    let apps: Vec<String> =
        s.apps.list().iter().map(|a| format!("{} {}{}", a.manifest.id, a.manifest.version, if a.active { " (active)" } else { "" })).collect();
    let (cards, dv, _) = crate::hardware::decklink::detect();
    format!(
        "Strata Core {}\nServer: {} ({})\nOS: {} {} · kernel {}\nCPU: {} × {}\nMemory: {} MB (available {} MB)\nCore up: {} s · machine up: {} s\nApps: {}\nDeckLink: {} · Desktop Video {}\nArchive made: {}\n",
        strata_core::VERSION,
        cfg.name,
        System::host_name().unwrap_or_default(),
        System::name().unwrap_or_default(),
        System::os_version().unwrap_or_default(),
        System::kernel_version().unwrap_or_default(),
        sys.cpus().len(),
        sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
        sys.total_memory() / 1_048_576,
        sys.available_memory() / 1_048_576,
        crate::health::uptime_secs(),
        System::uptime(),
        if apps.is_empty() { "none".into() } else { apps.join(", ") },
        if cards.is_empty() { "none".into() } else { cards.iter().map(|c| c.model_name.clone()).collect::<Vec<_>>().join(", ") },
        dv.unwrap_or_else(|| "—".into()),
        jiff::Timestamp::now(),
    )
}

/// Les ressources maintenant, les 10 dernières minutes, et la machine.
async fn resources(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    crate::hardware::gpu::viewed();
    let s2 = s.clone();
    let v = crate::api::blocking(move || {
        if s2.resources.now().is_none() {
            // Pas encore de relevé (le fil démarre) : deux, à 300 ms d'écart.
            s2.resources.sample(&running_apps(&s2), &s2.data_dir);
            std::thread::sleep(Duration::from_millis(300));
            s2.resources.sample(&running_apps(&s2), &s2.data_dir);
        }
        let names: BTreeMap<String, String> = s2.apps.list().into_iter().map(|a| (a.manifest.id.clone(), a.manifest.name.clone())).collect();
        let mut sys = System::new();
        sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        json!({
            "now": s2.resources.now(),
            "history": s2.resources.history(),
            "names": names,
            "gpus": crate::hardware::gpu::detect().into_iter().filter(|g| g.usage.is_some()).collect::<Vec<_>>(),
            "machine": {
                "host": System::host_name(),
                "os": format!("{} {}", System::name().unwrap_or_default(), System::os_version().unwrap_or_default()),
                "kernel": System::kernel_version(),
                "cpu": sys.cpus().first().map(|c| c.brand().trim().to_string()),
                "cores": sys.cpus().len(),
                "uptimeSecs": System::uptime(),
                "coreUptimeSecs": crate::health::uptime_secs(),
            },
        })
    })
    .await?;
    Ok(Json(v))
}

/// Les jauges de la barre du haut, à l'instant : processeurs et mémoire (%), le GPU le plus pris
/// (%, aucun GPU : null), le débit des ports média (b/s ; sans port média vu du noyau : toutes les
/// cartes physiques) et le nombre de problèmes en cours.
async fn gauges(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    crate::hardware::gpu::viewed();
    let s2 = s.clone();
    let v = crate::api::blocking(move || {
        let now = s2.resources.now();
        let gpu = crate::hardware::gpu::detect()
            .iter()
            .filter_map(|g| g.usage.as_ref().map(|u| u.gpu))
            .fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.max(x))));
        let cfg = crate::hardware::HardwareConfig::load(&s2.data_dir);
        let media: Vec<&str> = [cfg.network.media1.as_str(), cfg.network.media2.as_str()].into_iter().filter(|n| !n.is_empty()).collect();
        let nics = crate::hardware::net::nics();
        let (rx, tx, cap) = now.as_ref().map_or((0.0, 0.0, 0.0), |n| {
            let mine: Vec<&Net> = n.nets.iter().filter(|x| media.contains(&x.name.as_str())).collect();
            let list: Vec<&Net> =
                if mine.is_empty() { n.nets.iter().filter(|x| !nics.iter().any(|c| c.name == x.name && c.kind == Some("virtual"))).collect() } else { mine };
            // Le débit des liens comptés (b/s) : la jauge en est la part prise.
            let cap: f64 =
                list.iter().filter_map(|x| nics.iter().find(|c| c.name == x.name).and_then(|c| c.speed)).map(|mb| mb as f64 * 1e6).fold(0.0, |a, b| a + b);
            (list.iter().map(|x| x.rx).sum::<f64>(), list.iter().map(|x| x.tx).sum::<f64>(), cap)
        });
        json!({
            "cpu": now.as_ref().map(|n| n.cpu),
            "mem": now.as_ref().filter(|n| n.mem_total > 0).map(|n| (n.mem_used as f64 * 1000.0 / n.mem_total as f64).round() / 10.0),
            "gpu": gpu,
            "rx": rx,
            "tx": tx,
            "cap": cap,
            "media": !media.is_empty(),
            "problems": crate::alerts::current(&s2).len(),
        })
    })
    .await?;
    Ok(Json(v))
}

/// L'état de la machine en trois chiffres (%), pour les applis du serveur (depuis la machine) :
/// processeurs, mémoire, disque des données ; et le nombre de problèmes en cours.
async fn brief(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require(crate::guard::this_machine(peer, &headers))?;
    let now = s.resources.now();
    let part = |used: u64, total: u64| (total > 0).then(|| (used as f64 * 1000.0 / total as f64).round() / 10.0);
    let disk = now.as_ref().and_then(|n| n.disks.iter().find(|d| d.data)).and_then(|d| part(d.total.saturating_sub(d.free), d.total));
    Ok(Json(json!({
        "cpu": now.as_ref().map(|n| n.cpu),
        "mem": now.as_ref().and_then(|n| part(n.mem_used, n.mem_total)),
        "disk": disk,
        "problems": crate::alerts::current(&s).len(),
    })))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/health/brief", get(brief)).route("/api/health/resources", get(resources)).route("/api/health/gauges", get(gauges))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_the_machine_and_this_process() {
        let r = Resources::default();
        let dir = std::env::temp_dir();
        r.sample(&[], &dir);
        std::thread::sleep(Duration::from_millis(250));
        r.sample(&[("self".into(), std::process::id())], &dir);
        let now = r.now().unwrap();
        assert!(now.mem_total > 0 && !now.per_core.is_empty());
        assert_eq!(now.uses[0].id, "core");
        assert_eq!(now.uses[1].id, "self");
        assert!(now.uses[1].memory > 0);
        assert!(now.uses[1].procs.iter().map(|p| p.count).sum::<usize>() == now.uses[1].processes);
        assert_eq!(now.system.id, "system");
        assert!(now.system.procs.len() <= SYSTEM_PROCS);
        assert_eq!(r.history().len(), 1);
    }

    #[test]
    fn reads_proc_files() {
        let stats =
            "   8       0 sda 100 0 2000 0 50 0 4000 0 0 0 0\n   8       1 sda1 90 0 1800 0 40 0 3000 0 0 0 0\n 253       0 dm-0 9 0 99 0 9 0 99 0 0 0 0\n";
        assert_eq!(parse_diskstats(stats, |n| n == "sda"), (2000 * 512, 4000 * 512));
        let mem = "MemTotal:       16000000 kB\nBuffers:          100 kB\nCached:          2000 kB\nSwapCached:         5 kB\nSReclaimable:     300 kB\n";
        assert_eq!(parse_cache(mem), 2400 * 1024);
        assert_eq!(parse_huge(mem), 0);
        assert_eq!(parse_huge("HugePages_Total:    2048\nHugepagesize:       2048 kB\nHugetlb:         4194304 kB\n"), 4 << 30);
    }
}
