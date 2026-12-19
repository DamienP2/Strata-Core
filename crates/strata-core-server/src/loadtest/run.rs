//! Les tests eux-mêmes : une étape par ressource (processeur, mémoire, disque, GPU, réseau, SDI)
//! puis les plugins. Mesuré quand l'outil existe (ffmpeg pour encoder et décoder, l'écriture et la
//! lecture du disque des données, une copie MXL, ce que prend le processus d'un plugin qui fait
//! tourner ses unités) ; ce qui ne peut pas tourner ici est simulé en mode simulé
//! (`STRATA_FAKE_TESTS`, `STRATA_FAKE_GPU`), sinon laissé « non mesuré ».
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::plan;
use crate::{logs::now_ms, state::Shared};

/// Les étapes, dans l'ordre (l'interface les nomme).
pub const STEPS: [&str; 7] = ["cpu", "memory", "disk", "gpu", "network", "sdi", "plugins"];

/// Ce que coûte une unité d'un élément, en valeurs brutes (les parts sont calculées à l'affichage,
/// d'après la machine).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Measure {
    /// Cœurs (1,0 = un cœur entier).
    pub cores: Option<f32>,
    /// Octets.
    pub memory: Option<f64>,
    /// % d'un encodeur, d'un décodeur GPU.
    pub encoder: Option<f32>,
    pub decoder: Option<f32>,
    /// b/s.
    pub net: Option<f64>,
    /// Sur les ports média (ST 2110).
    pub media: bool,
    /// Octets/s lus et écrits.
    pub disk: Option<f64>,
    /// `measured`, `partial` (une part mesurée, le reste non), `simulated`, `none`.
    pub how: String,
}

impl Measure {
    fn none() -> Measure {
        Measure { how: "none".into(), ..Default::default() }
    }
}

/// La machine, d'après le dernier test.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Machine {
    pub cores: u32,
    pub cpu: String,
    pub memory: u64,
    pub huge: u64,
    /// Octets/s copiés en mémoire.
    pub memory_bw: Option<f64>,
    /// Cœurs pris par un flux 1080p50 écrit et relu en MXL.
    pub mxl_cores: Option<f32>,
    pub gpus: Vec<String>,
    /// Les GPU qui encodent, qui décodent (leurs encodeurs, décodeurs).
    pub encoders: u32,
    pub decoders: u32,
    /// Octets/s écrits et lus sur le disque des données.
    pub disk_write: Option<f64>,
    pub disk_read: Option<f64>,
    pub disk_mount: String,
    /// Les cartes réseau comptées : (nom, Mb/s).
    pub nets: Vec<(String, u32)>,
    pub sdi: u32,
    pub sdi_models: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Results {
    pub at: i64,
    pub mode: String,
    pub secs: u64,
    pub costs: BTreeMap<String, Measure>,
    pub machine: Machine,
}

/// Un test passé (l'historique).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Past {
    pub at: i64,
    pub mode: String,
    pub secs: u64,
    /// `ok`, `gap` (un écart notable avec le précédent), `stopped`, `failed`.
    pub outcome: String,
    /// Le plus grand écart avec le précédent (%), et sa ressource.
    pub delta: Option<f32>,
    pub delta_on: Option<String>,
    pub error: Option<String>,
}

/// Le test en cours.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub mode: String,
    pub step: &'static str,
    pub index: usize,
    pub steps: usize,
    /// 0 à 100.
    pub progress: f32,
    pub started: i64,
}

static RUN: Mutex<Option<Running>> = Mutex::new(None);
static STOP: AtomicBool = AtomicBool::new(false);
/// Le plugin qui fait tourner des unités pour un test (pour l'arrêter) : (port, route).
static PLUGIN: Mutex<Option<(u16, String)>> = Mutex::new(None);

pub fn running() -> Option<Running> {
    RUN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

const RESULTS: &str = "results.json";
const HISTORY: &str = "history.json";
const KEEP: usize = 50;

pub fn load_results(data_dir: &Path) -> Option<Results> {
    strata_core::files::read_json(&plan::dir(data_dir).join(RESULTS))
}

pub fn history(data_dir: &Path) -> Vec<Past> {
    strata_core::files::read_json(&plan::dir(data_dir).join(HISTORY)).unwrap_or_default()
}

/// Le mode simulé : ce qui ne peut pas tourner ici (2110, SDI, NDI) a des chiffres simulés.
pub fn simulated() -> bool {
    std::env::var("STRATA_FAKE_TESTS").is_ok_and(|v| !v.trim().is_empty())
}

fn fake_gpu() -> bool {
    std::env::var("STRATA_FAKE_GPU").is_ok_and(|v| !v.trim().is_empty())
}

/// Lance un test (`quick` ou `full`) : refusé s'il y en a déjà un, si une sortie est à
/// l'antenne, ou si des entrées ou des plugins tournent sans `force`.
pub fn start(s: &Shared, mode: &str, force: bool) -> Result<(), (StatusCode, String)> {
    let full = match mode {
        "quick" => false,
        "full" => true,
        _ => return Err((StatusCode::BAD_REQUEST, "the test is quick or full".into())),
    };
    let n = plan::on_air(s);
    if n > 0 {
        return Err((StatusCode::CONFLICT, format!("{n} outputs are on air: the tests load the server")));
    }
    let busy = plan::running(s);
    if busy > 0 && !force {
        return Err((StatusCode::CONFLICT, format!("{busy} flows are running: the tests may disturb them")));
    }
    {
        let mut g = RUN.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_some() {
            return Err((StatusCode::CONFLICT, "a test is already running".into()));
        }
        *g = Some(Running { mode: mode.into(), step: STEPS[0], index: 0, steps: STEPS.len(), progress: 0.0, started: now_ms() });
    }
    STOP.store(false, Ordering::SeqCst);
    let s2 = s.clone();
    tracing::info!("essai {mode} lancé");
    let mode = mode.to_string();
    std::thread::Builder::new()
        .name("tests".into())
        .spawn(move || {
            let t0 = Instant::now();
            let mut ctx = Ctx { s: &s2, full, secs: if full { 12.0 } else { 4.0 }, work: plan::dir(&s2.data_dir).join("work"), res: Results::default() };
            let r = ctx.all();
            let _ = std::fs::remove_dir_all(&ctx.work);
            finish(&s2, &mode, t0.elapsed().as_secs(), ctx.res, r);
            *RUN.lock().unwrap_or_else(|e| e.into_inner()) = None;
            s2.revs.bump("tests");
        })
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    s.revs.bump("tests");
    Ok(())
}

/// Arrête le test en cours (proprement : ses programmes et les unités des plugins).
pub fn stop() {
    STOP.store(true, Ordering::SeqCst);
    if let Some((port, path)) = PLUGIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        let _ = plan_agent(3).delete(&format!("http://127.0.0.1:{port}{path}")).call();
    }
}

fn plan_agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(secs))).http_status_as_error(false).build().into()
}

/// Range le résultat : les coûts (ceux d'avant gardés pour ce qui n'a pas été mesuré cette
/// fois), l'historique avec l'écart notable.
fn finish(s: &Shared, mode: &str, secs: u64, mut res: Results, r: Result<(), String>) {
    let dir = plan::dir(&s.data_dir);
    let _ = std::fs::create_dir_all(&dir);
    let prev = load_results(&s.data_dir);
    let mut past = Past { at: now_ms(), mode: mode.into(), secs, ..Default::default() };
    match r {
        Ok(()) => {
            res.at = past.at;
            res.mode = mode.into();
            res.secs = secs;
            if let Some(p) = &prev {
                if let Some((d, on)) = biggest_gap(s, p, &res) {
                    past.delta = Some(d);
                    past.delta_on = Some(on);
                }
                for (k, m) in &p.costs {
                    res.costs.entry(k.clone()).or_insert_with(|| m.clone());
                }
            }
            past.outcome = if past.delta.is_some_and(|d| d.abs() >= GAP) { "gap" } else { "ok" }.into();
            if let Err(e) = strata_core::files::write_json(&dir.join(RESULTS), &res, false) {
                tracing::warn!("impossible d'enregistrer les résultats de l'essai : {e}");
            }
        }
        Err(e) if STOP.load(Ordering::SeqCst) => {
            past.outcome = "stopped".into();
            tracing::info!("essai arrêté : {e}");
        }
        Err(e) => {
            tracing::warn!("essai échoué : {e}");
            past.outcome = "failed".into();
            past.error = Some(e);
        }
    }
    let mut h = history(&s.data_dir);
    h.insert(0, past);
    h.truncate(KEEP);
    let _ = strata_core::files::write_json(&dir.join(HISTORY), &h, false);
}

/// Un écart d'au moins cette part avec le test d'avant est notable.
const GAP: f32 = 25.0;

/// Le plus grand écart (en % de la valeur d'avant) entre deux tests, sur les parts d'au moins 1 %
/// d'une ressource.
fn biggest_gap(s: &Shared, before: &Results, now: &Results) -> Option<(f32, String)> {
    let caps = super::Caps::of(s, Some(now));
    let mut best: Option<(f32, String)> = None;
    for (k, m) in &now.costs {
        let Some(old) = before.costs.get(k) else { continue };
        let (a, b) = (caps.shares(old), caps.shares(m));
        for (r, v) in &b {
            let Some(o) = a.get(r) else { continue };
            if *o < 1.0 && *v < 1.0 {
                continue;
            }
            let d = (v - o) / o.max(0.1) * 100.0;
            if best.as_ref().is_none_or(|(x, _)| d.abs() > x.abs()) {
                best = Some(((d * 10.0).round() / 10.0, r.clone()));
            }
        }
    }
    best
}

struct Ctx<'a> {
    s: &'a Shared,
    full: bool,
    /// La durée d'une mesure.
    secs: f64,
    work: PathBuf,
    res: Results,
}

fn halt() -> Result<(), String> {
    if STOP.load(Ordering::SeqCst) {
        Err("stopped".into())
    } else {
        Ok(())
    }
}

/// Attend, en s'arrêtant aussitôt si on arrête le test.
fn wait(secs: f64) -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
    while Instant::now() < end {
        halt()?;
        std::thread::sleep(Duration::from_millis(100).min(end.saturating_duration_since(Instant::now())));
    }
    halt()
}

fn set_step(i: usize, frac: f32) {
    if let Some(r) = RUN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        r.index = i;
        r.step = STEPS[i];
        r.progress = ((i as f32 + frac.clamp(0.0, 1.0)) / STEPS.len() as f32 * 100.0 * 10.0).round() / 10.0;
    }
}

fn hz() -> f64 {
    // SAFETY : sysconf n'a pas d'effet de bord.
    unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64
}

/// Le temps processeur d'un processus (tops : utilisateur + système), et sa mémoire (octets).
fn proc_ticks(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &text[text.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
}

fn proc_rss(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok()).map(|k| k * 1024)
}

/// Le temps processeur du fil qui appelle (secondes).
fn thread_cpu() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY : écrit seulement dans `ts`.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// Ce qu'un programme a pris pendant la mesure.
#[derive(Default, Debug)]
struct Took {
    cores: f32,
    memory: u64,
    /// Octets/s sortis sur sa sortie standard.
    out: f64,
    /// Images par seconde traitées (d'après `-progress`).
    fps: Option<f64>,
    encoder: Option<f32>,
    decoder: Option<f32>,
}

/// Lance ffmpeg, le laisse chauffer une seconde puis le mesure `secs`, et l'arrête.
fn ffmpeg(args: &[&str], secs: f64) -> Result<Took, String> {
    let mut cmd = Command::new(crate::streams::ffmpeg::program());
    cmd.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "error", "-progress", "pipe:2", "-stats_period", "0.5"]).args(args);
    cmd.env("CUDA_DEVICE_ORDER", "PCI_BUS_ID").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // SAFETY : seulement prctl, sûr entre fork et exec.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut cmd, || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("ffmpeg: {e}"))?;
    let out_bytes = Arc::new(AtomicU64::new(0));
    let frames = Arc::new(AtomicU64::new(0));
    if let Some(mut o) = child.stdout.take() {
        let n = out_bytes.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 1 << 16];
            while let Ok(k) = o.read(&mut buf) {
                if k == 0 {
                    break;
                }
                n.fetch_add(k as u64, Ordering::Relaxed);
            }
        });
    }
    let errors = Arc::new(Mutex::new(String::new()));
    if let Some(e) = child.stderr.take() {
        let (f, errs) = (frames.clone(), errors.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(e).lines().map_while(Result::ok) {
                if let Some(v) = line.strip_prefix("frame=") {
                    f.store(v.trim().parse().unwrap_or(0), Ordering::Relaxed);
                } else if !line.contains('=') {
                    let mut g = errs.lock().unwrap_or_else(|e| e.into_inner());
                    *g = line;
                }
            }
        });
    }
    let r = measure_child(&mut child, secs, &out_bytes, &frames);
    let _ = child.kill();
    let _ = child.wait();
    match r {
        Ok(t) if t.cores > 0.0 || t.fps.is_some() => Ok(t),
        Ok(_) => Err(format!("ffmpeg: {}", errors.lock().unwrap_or_else(|e| e.into_inner()))),
        Err(e) => Err(e),
    }
}

fn measure_child(child: &mut Child, secs: f64, out: &AtomicU64, frames: &AtomicU64) -> Result<Took, String> {
    let pid = child.id();
    wait(1.0)?;
    if child.try_wait().ok().flatten().is_some() {
        return Ok(Took::default());
    }
    let (t0, b0, f0, at) = (proc_ticks(pid).unwrap_or(0), out.load(Ordering::Relaxed), frames.load(Ordering::Relaxed), Instant::now());
    let mut memory = 0u64;
    let (mut enc, mut dec, mut gpu_seen) = (0.0f32, 0.0f32, 0u32);
    let end = at + Duration::from_secs_f64(secs);
    while Instant::now() < end {
        wait(0.25)?;
        memory = memory.max(proc_rss(pid).unwrap_or(0));
        for procs in crate::hardware::gpu::processes().values() {
            if let Some(u) = procs.get(&pid) {
                enc = enc.max(u.encoder);
                dec = dec.max(u.decoder);
                gpu_seen += 1;
            }
        }
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
    }
    let dt = at.elapsed().as_secs_f64().max(0.1);
    let t1 = proc_ticks(pid).unwrap_or(t0);
    let f1 = frames.load(Ordering::Relaxed);
    Ok(Took {
        cores: ((t1.saturating_sub(t0)) as f64 / hz() / dt) as f32,
        memory,
        out: (out.load(Ordering::Relaxed).saturating_sub(b0)) as f64 / dt,
        fps: (f1 > f0).then(|| (f1 - f0) as f64 / dt),
        encoder: (gpu_seen > 0).then_some(enc),
        decoder: (gpu_seen > 0).then_some(dec),
    })
}

fn round(v: f32, d: f32) -> f32 {
    (v * d).round() / d
}

impl Ctx<'_> {
    fn all(&mut self) -> Result<(), String> {
        for (i, step) in STEPS.iter().enumerate() {
            halt()?;
            set_step(i, 0.0);
            self.s.revs.bump("tests");
            match *step {
                "cpu" => self.cpu()?,
                "memory" => self.memory(i)?,
                "disk" => self.disk(i)?,
                "gpu" => self.gpu(i)?,
                "network" => self.network()?,
                "sdi" => self.sdi()?,
                _ => self.plugins(i)?,
            }
        }
        set_step(STEPS.len() - 1, 1.0);
        Ok(())
    }

    fn cpu(&mut self) -> Result<(), String> {
        let mut sys = sysinfo::System::new();
        sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        sys.refresh_memory();
        let m = &mut self.res.machine;
        m.cores = sys.cpus().len() as u32;
        m.cpu = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
        m.memory = sys.total_memory();
        m.huge = crate::resources::parse_huge(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default());
        wait(0.5)
    }

    /// La copie en mémoire (octets/s), puis un flux 1080p50 écrit et relu en MXL.
    fn memory(&mut self, i: usize) -> Result<(), String> {
        let size = if self.full { 256 << 20 } else { 128 << 20 };
        let src = vec![1u8; size];
        let mut dst = vec![0u8; size];
        let t = Instant::now();
        let rounds = 6;
        for _ in 0..rounds {
            dst.copy_from_slice(std::hint::black_box(&src));
            std::hint::black_box(&mut dst);
        }
        self.res.machine.memory_bw = Some((size * rounds) as f64 / t.elapsed().as_secs_f64().max(1e-6));
        drop((src, dst));
        set_step(i, 0.2);
        if let Some(mxl) = crate::hardware::mxl_of(self.s) {
            match mxl_copy(&mxl, self.secs) {
                Ok(c) => self.res.machine.mxl_cores = Some(round(c, 1000.0)),
                Err(e) if e == "stopped" => return Err(e),
                Err(e) => tracing::info!("essai : copie MXL non mesurée : {e}"),
            }
        }
        Ok(())
    }

    /// L'écriture puis la lecture d'un fichier sur le disque des données.
    fn disk(&mut self, i: usize) -> Result<(), String> {
        std::fs::create_dir_all(&self.work).map_err(|e| e.to_string())?;
        let path = self.work.join("disk.bin");
        let size: usize = if self.full { 1 << 30 } else { 256 << 20 };
        let block = vec![0x5au8; 4 << 20];
        let t = Instant::now();
        {
            let mut f = std::fs::File::create(&path).map_err(|e| e.to_string())?;
            let mut done = 0;
            while done < size {
                halt().inspect_err(|_| {
                    let _ = std::fs::remove_file(&path);
                })?;
                f.write_all(&block).map_err(|e| e.to_string())?;
                done += block.len();
                set_step(i, done as f32 / size as f32 * 0.5);
            }
            f.sync_all().map_err(|e| e.to_string())?;
            use std::os::fd::AsRawFd;
            // SAFETY : un conseil au noyau sur ce fichier (oublier son cache), sans effet sur la mémoire du Core.
            unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
        }
        self.res.machine.disk_write = Some(size as f64 / t.elapsed().as_secs_f64().max(1e-6));
        let t = Instant::now();
        let mut f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 4 << 20];
        let mut done = 0;
        while let Ok(k) = f.read(&mut buf) {
            if k == 0 {
                break;
            }
            done += k;
            halt()?;
            set_step(i, 0.5 + done as f32 / size as f32 * 0.5);
        }
        self.res.machine.disk_read = Some(done as f64 / t.elapsed().as_secs_f64().max(1e-6));
        let _ = std::fs::remove_file(&path);
        let data = self.s.data_dir.canonicalize().unwrap_or_else(|_| self.s.data_dir.clone());
        self.res.machine.disk_mount =
            self.s.resources.now().and_then(|n| n.disks.into_iter().find(|d| d.data).map(|d| d.mount)).unwrap_or_else(|| data.to_string_lossy().into_owned());
        Ok(())
    }

    /// Encoder (une destination IP) et décoder (un flux réseau reçu) du H.264 1080p50 : sur le
    /// GPU NVIDIA s'il y en a un, sinon sur les processeurs.
    fn gpu(&mut self, i: usize) -> Result<(), String> {
        let gpus = crate::hardware::gpu::detect();
        let m = &mut self.res.machine;
        m.gpus = gpus.iter().map(|g| g.name.clone()).collect();
        m.encoders = gpus.iter().filter(|g| !g.encode.is_empty()).count() as u32;
        m.decoders = gpus.iter().filter(|g| !g.decode.is_empty()).count() as u32;
        let nvidia = gpus.iter().any(|g| g.vendor == "nvidia" && g.ready) && !fake_gpu();
        let sim_gpu = (fake_gpu() || simulated()) && !nvidia && m.encoders > 0;
        if crate::streams::ffmpeg::version().is_err() {
            self.res.costs.insert("core/stream-out".into(), Measure::none());
            self.res.costs.insert("core/stream-in".into(), Measure::none());
            return Ok(());
        }
        std::fs::create_dir_all(&self.work).map_err(|e| e.to_string())?;
        let clip = self.work.join("clip.ts");
        let clip_s = clip.to_string_lossy().into_owned();
        let src = "testsrc2=size=1920x1080:rate=50";
        // Le clip décodé ensuite : 5 s de H.264 1080p50 à 8 Mb/s.
        let made = Command::new(crate::streams::ffmpeg::program())
            .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-f", "lavfi", "-i", src, "-t", "5"])
            .args([
                "-c:v", "libx264", "-preset", "veryfast", "-b:v", "8M", "-maxrate", "8M", "-bufsize", "8M", "-g", "50", "-pix_fmt", "yuv420p", "-f", "mpegts",
                &clip_s,
            ])
            .stdin(Stdio::null())
            .status()
            .map_err(|e| format!("ffmpeg: {e}"))?;
        halt()?;
        set_step(i, 0.2);
        // Ce que coûte l'image de test seule (retirée de l'encodage).
        let gen = ffmpeg(&["-re", "-f", "lavfi", "-i", src, "-f", "null", "-"], self.secs)?;
        set_step(i, 0.45);
        let enc_args: Vec<&str> = if nvidia {
            vec!["-c:v", "h264_nvenc", "-preset", "p4", "-tune", "ll", "-rc", "cbr", "-b:v", "8M"]
        } else {
            vec![
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "high",
                "-b:v",
                "8M",
                "-maxrate",
                "8M",
                "-bufsize",
                "4M",
                "-g",
                "50",
                "-pix_fmt",
                "yuv420p",
            ]
        };
        let mut args = vec!["-re", "-f", "lavfi", "-i", src];
        args.extend(enc_args);
        args.extend(["-f", "mpegts", "pipe:1"]);
        let enc = ffmpeg(&args, self.secs)?;
        // Les processeurs ne suivent pas : le coût est ramené à 50 images par seconde.
        let pace = |t: &Took| t.fps.map(|f| (50.0 / f.max(1.0)).clamp(1.0, 20.0)).unwrap_or(1.0) as f32;
        let mut out = Measure {
            cores: Some(round(((enc.cores - gen.cores) * pace(&enc)).max(0.01), 1000.0)),
            memory: Some(enc.memory.saturating_sub(gen.memory) as f64),
            net: Some((enc.out * 8.0).max(1.0)),
            encoder: enc.encoder,
            how: "measured".into(),
            ..Default::default()
        };
        set_step(i, 0.75);
        let mut dec_args = vec!["-re", "-stream_loop", "-1"];
        if nvidia {
            dec_args.extend(["-hwaccel", "cuda"]);
        }
        dec_args.extend(["-i", &clip_s, "-map", "0:v", "-f", "null", "-"]);
        let dec = if made.success() { Some(ffmpeg(&dec_args, self.secs)?) } else { None };
        let bitrate = std::fs::metadata(&clip).map(|m| m.len() as f64 * 8.0 / 5.0).ok();
        let mut inp = match dec {
            Some(d) => Measure {
                // Reçu, décodé, et écrit en MXL (la copie mesurée à l'étape Mémoire).
                cores: Some(round(d.cores * pace(&d) + self.res.machine.mxl_cores.unwrap_or(0.0), 1000.0)),
                memory: Some(d.memory as f64),
                net: bitrate,
                decoder: d.decoder,
                how: "measured".into(),
                ..Default::default()
            },
            None => Measure::none(),
        };
        if sim_gpu {
            // Le GPU simulé : encodé et décodé par lui (les processeurs gardent leur part mesurée).
            out.encoder = Some(7.1);
            inp.decoder = Some(4.2);
            out.how = "simulated".into();
            inp.how = "simulated".into();
        }
        self.res.costs.insert("core/stream-out".into(), out);
        self.res.costs.insert("core/stream-in".into(), inp);
        Ok(())
    }

    /// Les cartes réseau comptées ; le ST 2110 et NDI.
    fn network(&mut self) -> Result<(), String> {
        let hw = crate::hardware::HardwareConfig::load(&self.s.data_dir);
        let nics = crate::hardware::net::nics();
        let media: Vec<&str> = [hw.network.media1.as_str(), hw.network.media2.as_str()].into_iter().filter(|n| !n.is_empty()).collect();
        self.res.machine.nets = if media.is_empty() {
            nics.iter().filter(|c| c.kind != Some("virtual") && c.speed.is_some()).map(|c| (c.name.clone(), c.speed.unwrap_or(0))).collect()
        } else {
            media.iter().map(|n| (n.to_string(), nics.iter().find(|c| c.name == *n).and_then(|c| c.speed).unwrap_or(0))).collect()
        };
        // Une vidéo 1080p50 4:2:2 10 bits (ST 2110-20) et ses en-têtes RTP, UDP, IP, Ethernet.
        let video = 1920.0 * 1080.0 * 20.0 * 50.0 * 1.056;
        let sim = simulated();
        for (id, cores, memory) in [("core/st2110-rx", 0.28, 320e6), ("core/st2110-tx", 0.36, 340e6)] {
            let m = if sim {
                Measure { cores: Some(cores), memory: Some(memory), net: Some(video), media: true, how: "simulated".into(), ..Default::default() }
            } else {
                // Le débit est celui de la norme ; les processeurs ne se mesurent qu'avec une carte
                // et MTL, et rien à l'antenne.
                Measure { net: Some(video), media: true, how: "partial".into(), ..Default::default() }
            };
            self.res.costs.insert(id.into(), m);
        }
        let ndi = if sim {
            Measure { cores: Some(0.45), memory: Some(180e6), net: Some(130e6), how: "simulated".into(), ..Default::default() }
        } else {
            Measure::none()
        };
        self.res.costs.insert("core/ndi".into(), ndi);
        wait(0.3)
    }

    fn sdi(&mut self) -> Result<(), String> {
        let (cards, _, _) = crate::hardware::decklink::detect();
        self.res.machine.sdi = cards.iter().map(|c| c.connectors).sum();
        self.res.machine.sdi_models = cards.iter().map(|c| c.model_name.clone()).collect();
        let m = if simulated() { Measure { cores: Some(0.16), memory: Some(140e6), how: "simulated".into(), ..Default::default() } } else { Measure::none() };
        self.res.costs.insert("core/sdi".into(), m);
        wait(0.3)
    }

    /// Chaque plugin fait tourner ses unités ; le Core mesure ce que prend son processus.
    fn plugins(&mut self, i: usize) -> Result<(), String> {
        let apps = plan::test_apps(self.s);
        let units: Vec<(crate::apps::Installed, String)> =
            apps.iter().flat_map(|a| a.manifest.tests.iter().flat_map(|t| t.units.iter()).map(move |u| (a.clone(), u.id.clone()))).collect();
        let total = units.len().max(1) as f32;
        let mut base: BTreeMap<String, Sample> = BTreeMap::new();
        for (k, (a, unit)) in units.iter().enumerate() {
            halt()?;
            set_step(i, k as f32 / total);
            let id = format!("app/{}/{}", a.manifest.id, unit);
            if a.manifest.run.is_none() {
                // Lancé à part du Core : son processus n'est pas suivi.
                self.res.costs.insert(id, Measure::none());
                continue;
            }
            if !base.contains_key(&a.manifest.id) {
                base.insert(a.manifest.id.clone(), self.sample(&a.manifest.id, (self.secs / 2.0).max(3.0))?);
            }
            let m = self.plugin_unit(a, unit, &base[&a.manifest.id])?;
            self.res.costs.insert(id, m);
        }
        Ok(())
    }

    /// Ce que prend un plugin (moyenne sur `secs`, relevés des ressources toutes les 2 s) et le
    /// réseau de la machine.
    fn sample(&self, app: &str, secs: f64) -> Result<Sample, String> {
        let mut acc = Sample::default();
        let mut n = 0.0;
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            wait(1.0)?;
            let Some(now) = self.s.resources.now() else { continue };
            let Some(u) = now.uses.iter().find(|u| u.id == app) else { continue };
            acc.cores += u.cores as f64;
            acc.memory += u.memory as f64;
            acc.disk += u.read + u.write;
            acc.net += now.net.rx + now.net.tx;
            acc.encoder += u.gpu.as_ref().map_or(0.0, |g| g.encoder) as f64;
            acc.decoder += u.gpu.as_ref().map_or(0.0, |g| g.decoder) as f64;
            acc.gpu |= u.gpu.is_some();
            n += 1.0;
        }
        if n == 0.0 {
            return Err(format!("{app} is not followed"));
        }
        for v in [&mut acc.cores, &mut acc.memory, &mut acc.disk, &mut acc.net, &mut acc.encoder, &mut acc.decoder] {
            *v /= n;
        }
        Ok(acc)
    }

    fn plugin_unit(&self, a: &crate::apps::Installed, unit: &str, base: &Sample) -> Result<Measure, String> {
        let t = a.manifest.tests.clone().unwrap_or_default();
        let count: u32 = if self.full { 2 } else { 1 };
        let run_secs = self.secs + 4.0;
        let url = format!("http://127.0.0.1:{}{}", a.manifest.port, t.path);
        *PLUGIN.lock().unwrap_or_else(|e| e.into_inner()) = Some((a.manifest.port, t.path.clone()));
        let body = serde_json::json!({ "unit": unit, "count": count, "seconds": run_secs.ceil() as u64 });
        let (url2, wait_secs) = (url.clone(), run_secs as u64 + 30);
        let call = std::thread::spawn(move || -> Result<(), String> {
            let mut res = plan_agent(wait_secs)
                .post(&url2)
                .header("content-type", "application/json")
                .send(serde_json::to_vec(&body).unwrap_or_default().as_slice())
                .map_err(|e| format!("the plugin does not answer: {e}"))?;
            let status = res.status().as_u16();
            let v: serde_json::Value = res.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            if status >= 400 || v.get("ok").and_then(|o| o.as_bool()) == Some(false) {
                return Err(v["error"].as_str().unwrap_or("the plugin refused the test").to_string());
            }
            Ok(())
        });
        let r = wait(2.5).and_then(|_| self.sample(&a.manifest.id, self.secs));
        let answered = match r {
            Err(e) => {
                let _ = plan_agent(3).delete(&url).call();
                let _ = call.join();
                *PLUGIN.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Err(e);
            }
            Ok(load) => (call.join().unwrap_or_else(|_| Err("the test of the plugin failed".into())), load),
        };
        *PLUGIN.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let (done, load) = answered;
        if let Err(e) = done {
            tracing::info!("essai de {} · {unit} : {e}", a.manifest.id);
            return Ok(Measure::none());
        }
        let per = |now: f64, before: f64| ((now - before) / count as f64).max(0.0);
        Ok(Measure {
            cores: Some(round(per(load.cores, base.cores) as f32, 1000.0)),
            memory: Some(per(load.memory, base.memory)),
            disk: Some(per(load.disk, base.disk)),
            net: Some(per(load.net, base.net)),
            encoder: (load.gpu || base.gpu).then(|| per(load.encoder, base.encoder) as f32),
            decoder: (load.gpu || base.gpu).then(|| per(load.decoder, base.decoder) as f32),
            media: false,
            how: "measured".into(),
        })
    }
}

#[derive(Default, Debug, Clone)]
struct Sample {
    cores: f64,
    memory: f64,
    disk: f64,
    net: f64,
    encoder: f64,
    decoder: f64,
    gpu: bool,
}

/// Un flux 1080p50 écrit en MXL (50 images par seconde) et relu : les cœurs pris par les deux fils.
fn mxl_copy(mxl: &Arc<strata_mxl::Mxl>, secs: f64) -> Result<f32, String> {
    let v = strata_mxl::Video { width: 1920, height: 1080, rate: (50, 1), interlaced: false };
    let id = strata_mxl::flow_id("strata-tests/copy");
    let stride = strata_mxl::v210_stride(v.width);
    let frame = vec![0x40u8; stride * v.height as usize];
    let mut w = mxl.video_writer(id, "Test", &v)?;
    let done = Arc::new(AtomicBool::new(false));
    let read_cpu = Arc::new(Mutex::new(0.0f64));
    let reader = {
        let (mxl, done, read_cpu) = (mxl.clone(), done.clone(), read_cpu.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let Ok(r) = mxl.video_reader(id) else { return };
            let mut out = Vec::new();
            let c0 = thread_cpu();
            while !done.load(Ordering::Relaxed) {
                let _ = r.latest_into(Duration::from_millis(100), &mut out);
                std::thread::sleep(Duration::from_millis(20));
            }
            *read_cpu.lock().unwrap_or_else(|e| e.into_inner()) = thread_cpu() - c0;
        })
    };
    let (c0, t0) = (thread_cpu(), Instant::now());
    let mut n = 0u64;
    let mut r = Ok(());
    while t0.elapsed().as_secs_f64() < secs {
        if let Err(e) = halt() {
            r = Err(e);
            break;
        }
        if let Err(e) = w.write_v210(&frame, stride) {
            r = Err(e);
            break;
        }
        n += 1;
        let next = t0 + Duration::from_secs_f64(n as f64 / 50.0);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let write = thread_cpu() - c0;
    let dt = t0.elapsed().as_secs_f64().max(0.1);
    done.store(true, Ordering::Relaxed);
    let _ = reader.join();
    drop(w);
    mxl.collect();
    r?;
    let read = *read_cpu.lock().unwrap_or_else(|e| e.into_inner());
    Ok(((write + read) / dt) as f32)
}
