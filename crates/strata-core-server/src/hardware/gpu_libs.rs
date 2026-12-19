//! L'accélération GPU des plugins (Réglages › Matériel › GPU) : ONNX Runtime GPU et les
//! bibliothèques CUDA qu'il charge (runtime, cuBLAS, cuDNN, cuFFT, cuRAND, nvJitLink, NVRTC),
//! installés une fois pour tout le serveur dans `<données>/gpu-libs/<version d'ONNX Runtime>/`.
//!
//! Pris des wheels officielles de PyPI (des zip), aux versions fixées ici : leur adresse, leur taille
//! et leur empreinte SHA-256 sont lues dans l'API JSON de PyPI, chaque wheel est vérifiée avant
//! d'en extraire les seules `.so` utiles (CRC de chacune), puis effacée. Le tout est monté dans
//! `.partial/` et mis en place d'un coup ; une installation coupée ne laisse rien d'à moitié.
//! Le téléchargement tourne dans un fil à part (annulable), par le proxy HTTPS du système s'il y en
//! a un (`HTTPS_PROXY`, `ALL_PROXY`, sinon `/etc/environment`).
//!
//! Les plugins lancés par le Core les reçoivent (docs/APPLIS.md, « L'accélération GPU ») :
//! `STRATA_ONNXRUNTIME` (le chemin de `libonnxruntime.so`) et le dossier en tête de
//! `LD_LIBRARY_PATH`. Ceux qui tournaient pendant l'installation ou la suppression sont à relancer
//! (le bandeau « redémarrage nécessaire » le propose) : rien n'est relancé seul, un plugin peut être
//! à l'antenne.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};

use axum::{extract::State, Json};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    state::{AppState, Shared},
};

/// ONNX Runtime : la dernière version faite pour CUDA 12 (1.27 passe à CUDA 13, qui laisse les
/// cartes d'avant Turing). CUDA 12 marche avec tout pilote récent (525 ou plus).
pub const ORT: &str = "1.26.0";
pub const CUDA: &str = "12.9";
pub const CUDNN: &str = "9.29";

/// Ce qui est téléchargé (octets, les wheels x86_64 ci-dessous) : annoncé avant l'installation.
pub const DOWNLOAD: u64 = 1_982_581_069;

/// Une wheel de PyPI et les bibliothèques qu'on en garde (le début de leur nom de fichier).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub name: &'static str,
    pub version: &'static str,
    pub keep: &'static [&'static str],
}

/// Ce que le fournisseur CUDA d'ONNX Runtime charge : `libonnxruntime_providers_cuda.so` demande
/// cudart, cuBLAS/cuBLASLt, cuDNN, cuFFT et cuRAND ; cuFFT demande nvJitLink ; cuDNN compile
/// certains calculs avec NVRTC.
pub const WHEELS: [Wheel; 8] = [
    Wheel {
        name: "onnxruntime-gpu",
        version: ORT,
        keep: &["libonnxruntime.so.", "libonnxruntime_providers_cuda.so", "libonnxruntime_providers_shared.so", "libonnxruntime_providers_tensorrt.so"],
    },
    Wheel { name: "nvidia-cuda-runtime-cu12", version: "12.9.79", keep: &["libcudart.so.12"] },
    Wheel { name: "nvidia-cublas-cu12", version: "12.9.3.13", keep: &["libcublas.so.12", "libcublasLt.so.12"] },
    Wheel { name: "nvidia-cudnn-cu12", version: "9.29.0.40", keep: &["libcudnn"] },
    Wheel { name: "nvidia-cufft-cu12", version: "11.4.1.4", keep: &["libcufft.so.11"] },
    Wheel { name: "nvidia-curand-cu12", version: "10.3.10.19", keep: &["libcurand.so.10"] },
    Wheel { name: "nvidia-nvjitlink-cu12", version: "12.9.86", keep: &["libnvJitLink.so.12"] },
    Wheel { name: "nvidia-cuda-nvrtc-cu12", version: "12.9.86", keep: &["libnvrtc.so.12", "libnvrtc-builtins.so."] },
];

const PYPI: &str = "https://pypi.org/pypi";
/// La fiche d'une installation complète, écrite en dernier.
const MARK: &str = "strata-gpu-libs.json";
/// Les variables données aux plugins.
pub const VAR_ORT: &str = "STRATA_ONNXRUNTIME";
pub const VAR_PATH: &str = "LD_LIBRARY_PATH";

/// Les wheels n'existent que pour Linux x86_64 (ONNX Runtime GPU n'en a pas d'autre).
pub fn supported() -> bool {
    cfg!(target_os = "linux") && std::env::consts::ARCH == "x86_64"
}

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("gpu-libs")
}

/// Une installation en place.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub onnxruntime: String,
    pub cuda: String,
    pub cudnn: String,
    /// Octets sur le disque.
    pub bytes: u64,
    /// Les wheels prises (nom, version, empreinte).
    #[serde(default)]
    pub wheels: Vec<Taken>,
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Taken {
    pub name: String,
    pub version: String,
    pub sha256: String,
}

/// L'installation en place (la version fixée ici d'abord, sinon une plus ancienne encore là).
pub fn installed(data_dir: &Path) -> Option<Installed> {
    let root = root(data_dir);
    let read = |dir: PathBuf| -> Option<Installed> {
        let mut i: Installed = serde_json::from_slice(&std::fs::read(dir.join(MARK)).ok()?).ok()?;
        dir.join("libonnxruntime.so").exists().then(|| {
            i.dir = dir;
            i
        })
    };
    if let Some(i) = read(root.join(ORT)) {
        return Some(i);
    }
    let mut dirs: Vec<PathBuf> =
        std::fs::read_dir(&root).ok()?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
    dirs.sort();
    dirs.into_iter().rev().find_map(read)
}

/// Ce que reçoit un plugin lancé par le Core (rien sans installation) : ONNX Runtime, TensorRT
/// (`trt_libs`), et leurs dossiers en tête de `LD_LIBRARY_PATH`.
pub fn env(data_dir: &Path) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    let mut dirs = Vec::new();
    if let Some(i) = installed(data_dir) {
        vars.push((VAR_ORT.to_string(), i.dir.join("libonnxruntime.so").display().to_string()));
        dirs.push(i.dir.display().to_string());
    }
    if let Some(t) = super::trt_libs::installed(data_dir) {
        vars.push((super::trt_libs::VAR.to_string(), t.dir.join(super::trt_libs::LIB).display().to_string()));
        dirs.push(t.dir.display().to_string());
    }
    if dirs.is_empty() {
        return vars;
    }
    if let Ok(p) = std::env::var(VAR_PATH) {
        if !p.is_empty() {
            dirs.push(p);
        }
    }
    vars.push((VAR_PATH.into(), dirs.join(":")));
    vars
}

/// Installée avant que le fournisseur TensorRT d'ONNX Runtime soit gardé : à mettre à jour.
pub fn outdated(i: &Installed) -> bool {
    !i.dir.join("libonnxruntime_providers_tensorrt.so").exists()
}

// ---------- L'installation en cours ----------

/// Où en est l'installation (une à la fois).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub running: bool,
    /// Octets reçus, sur `total`.
    pub done: u64,
    pub total: u64,
    /// La dernière a échoué : pourquoi.
    pub error: Option<String>,
}

static JOB: Mutex<Job> = Mutex::new(Job { running: false, done: 0, total: 0, error: None });
static CANCEL: AtomicBool = AtomicBool::new(false);
pub const CANCELLED: &str = "cancelled";

fn job() -> std::sync::MutexGuard<'static, Job> {
    JOB.lock().unwrap_or_else(|p| p.into_inner())
}

/// Lance l'installation dans un fil à part.
pub fn start(s: &Shared) -> Result<(), String> {
    if !supported() {
        return Err("GPU acceleration is only available on Linux x86_64".into());
    }
    {
        let mut j = job();
        if j.running {
            return Err("GPU acceleration is already being installed".into());
        }
        *j = Job { running: true, done: 0, total: DOWNLOAD, error: None };
    }
    CANCEL.store(false, Ordering::SeqCst);
    let weak = std::sync::Arc::downgrade(s);
    let root = root(&s.data_dir);
    let spawned = std::thread::Builder::new().name("gpu-libs".into()).spawn(move || {
        let r = install(&Http(agent()), &WHEELS, &root, &CANCEL, |done, total| {
            let mut j = job();
            j.done = done;
            j.total = total;
        });
        match &r {
            Ok(i) => tracing::info!("accélération GPU installée : ONNX Runtime {}, CUDA {}, cuDNN {} ({} octets)", i.onnxruntime, i.cuda, i.cudnn, i.bytes),
            Err(e) if e == CANCELLED => tracing::info!("accélération GPU : installation annulée"),
            Err(e) => tracing::warn!("accélération GPU non installée : {e}"),
        }
        if let Some(s) = weak.upgrade() {
            if r.is_ok() {
                mark_stale(&s);
                crate::ai::notify_runtime(&s, "onnxruntime");
            }
            s.revs.bump("ai");
        }
        let mut j = job();
        j.running = false;
        j.error = r.err().filter(|e| e != CANCELLED);
    });
    if let Err(e) = spawned {
        let mut j = job();
        j.running = false;
        j.error = Some(format!("cannot start the download: {e}"));
    }
    Ok(())
}

pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

/// Efface l'installation (les plugins en marche gardent ce qu'ils ont chargé jusqu'à leur relance).
pub fn remove(s: &AppState) -> Result<(), String> {
    if job().running {
        return Err("GPU acceleration is being installed".into());
    }
    let root = root(&s.data_dir);
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("cannot remove {}: {e}", root.display()))?;
    }
    job().error = None;
    mark_stale(s);
    crate::ai::notify_runtime(s, "onnxruntime");
    Ok(())
}

/// Les plugins en marche lancés avec d'autres bibliothèques que celles en place (ONNX Runtime,
/// TensorRT) : à relancer.
pub fn mark_stale(s: &AppState) {
    let now = env(&s.data_dir);
    let want = |k: &str| now.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
    let stale: Vec<String> =
        s.supervisor.running().into_iter().filter(|id| [VAR_ORT, super::trt_libs::VAR].iter().any(|k| s.supervisor.launched_var(id, k) != want(k))).collect();
    s.revs.need_app_restart(stale);
}

/// L'installation d'ONNX Runtime en cours (pour la page IA).
pub fn job_now() -> Job {
    job().clone()
}

/// Ce que la page GPU montre : ONNX Runtime (et CUDA), puis TensorRT.
pub fn view(data_dir: &Path) -> Value {
    let i = installed(data_dir);
    json!({
        "available": supported(),
        "outdated": i.as_ref().is_some_and(outdated),
        "installed": i,
        "job": job().clone(),
        "download": DOWNLOAD,
        "versions": { "onnxruntime": ORT, "cuda": CUDA, "cudnn": CUDNN },
        "tensorrt": super::trt_libs::view(data_dir),
    })
}

#[derive(Deserialize)]
pub struct Action {
    action: String,
    /// `onnxruntime` (par défaut) ou `tensorrt`.
    #[serde(default)]
    runtime: Option<String>,
}

/// `install`, `cancel`, `remove` (administrateurs), d'ONNX Runtime ou de TensorRT.
pub async fn act(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Action>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let action = b.action.clone();
    let trt = match b.runtime.as_deref() {
        None | Some("onnxruntime") => false,
        Some("tensorrt") => true,
        Some(o) => return Err(bad(format!("unknown runtime: {o}"))),
    };
    blocking(move || match (action.as_str(), trt) {
        ("install", false) => start(&s2),
        ("install", true) => super::trt_libs::start(&s2),
        ("cancel", false) => {
            cancel();
            Ok(())
        }
        ("cancel", true) => {
            super::trt_libs::cancel();
            Ok(())
        }
        ("remove", false) => remove(&s2),
        ("remove", true) => super::trt_libs::remove(&s2),
        (other, _) => Err(format!("unknown action: {other}")),
    })
    .await?
    .map_err(bad)?;
    let action = match b.action.as_str() {
        "install" => "installation de",
        "cancel" => "annulation de",
        _ => "retrait de",
    };
    tracing::info!("accélération GPU : {} {} par {}", action, if trt { "TensorRT" } else { "ONNX Runtime" }, me.username);
    s.revs.bump("ai");
    Ok(Json(view(&s.data_dir)))
}

// ---------- Le téléchargement ----------

/// D'où viennent les fiches et les wheels (PyPI ; une source en mémoire dans les tests).
pub trait Fetch {
    fn get(&self, url: &str) -> Result<Box<dyn Read>, String>;
}

/// Par HTTPS (le proxy du système compris).
pub struct Http(ureq::Agent);

impl Http {
    pub fn new() -> Self {
        Http(agent())
    }
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Fetch for Http {
    fn get(&self, url: &str) -> Result<Box<dyn Read>, String> {
        let host = url.split('/').nth(2).unwrap_or(url);
        let r = self.0.get(url).call().map_err(|e| format!("cannot reach {host}: {e}"))?;
        if r.status() != 200 {
            return Err(format!("{host} answered HTTP {}", r.status().as_u16()));
        }
        Ok(Box::new(r.into_body().into_reader()))
    }
}

/// Un client qui passe par le proxy du système, et n'attend pas un serveur muet (une minute sans
/// rien recevoir : coupé), sans limite de durée pour les grosses wheels.
pub fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let proxy = ureq::Proxy::try_from_env().or_else(|| {
        let text = std::fs::read_to_string("/etc/environment").ok()?;
        ureq::Proxy::new(&proxy_in(&text)?).ok()
    });
    ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(proxy)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .max_redirects(5)
        .http_status_as_error(false)
        .user_agent(format!("strata-core/{}", strata_core::VERSION))
        .build()
        .into()
}

/// Le proxy HTTPS d'un fichier `/etc/environment` (`https_proxy=…`, sinon `all_proxy=…`).
pub fn proxy_in(text: &str) -> Option<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        let l = l.strip_prefix("export ").unwrap_or(l);
        let Some((k, v)) = l.split_once('=') else { continue };
        let rank = match k.trim() {
            "https_proxy" | "HTTPS_PROXY" => 0,
            "all_proxy" | "ALL_PROXY" => 1,
            _ => continue,
        };
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if !v.is_empty() {
            found.push((rank, v.to_string()));
        }
    }
    found.sort_by_key(|(r, _)| *r);
    found.into_iter().next().map(|(_, v)| v)
}

/// Une wheel trouvée sur PyPI.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub wheel: Wheel,
    pub filename: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// La wheel Linux x86_64 d'une fiche PyPI (`/pypi/<nom>/<version>/json`).
pub fn pick(w: Wheel, meta: &Value) -> Result<Resolved, String> {
    let mut files: Vec<&Value> = meta["urls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["packagetype"] == "bdist_wheel" && f["yanked"] != true)
        .filter(|f| f["filename"].as_str().is_some_and(|n| n.contains("manylinux") && n.ends_with("_x86_64.whl") && !n.contains("t-manylinux")))
        .collect();
    files.sort_by_key(|f| f["filename"].as_str().unwrap_or_default().to_string());
    let f = files.first().ok_or_else(|| format!("PyPI has no Linux x86_64 file of {} {}", w.name, w.version))?;
    let sha256 = f["digests"]["sha256"].as_str().unwrap_or_default().to_lowercase();
    let url = f["url"].as_str().unwrap_or_default().to_string();
    if sha256.len() != 64 || !url.starts_with("https://") {
        return Err(format!("PyPI gives no address or fingerprint for {} {}", w.name, w.version));
    }
    Ok(Resolved { wheel: w, filename: f["filename"].as_str().unwrap_or_default().into(), url, size: f["size"].as_u64().unwrap_or(0), sha256 })
}

pub fn stopped(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

/// Copie `from` vers `to` en calculant l'empreinte ; refuse une taille ou une empreinte autres
/// que celles annoncées. `progress(octets de plus)`.
pub fn save(from: impl Read, to: &Path, r: &Resolved, cancel: &AtomicBool, progress: impl FnMut(u64)) -> Result<(), String> {
    save_checked(from, to, &r.filename, r.size, &r.sha256, cancel, progress)
}

/// Copie `from` vers `to` : `size` octets (0 : inconnu) d'empreinte SHA-256 `sha256`, sinon refusé.
pub fn save_checked(
    mut from: impl Read,
    to: &Path,
    name: &str,
    size: u64,
    sha256: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    let mut out = File::create(to).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        stopped(cancel)?;
        let n = from.read(&mut buf).map_err(|e| format!("the download was cut: {e}"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if size > 0 && done > size {
            return Err(format!("{} is bigger than announced", name));
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        progress(n as u64);
    }
    if size > 0 && done != size {
        return Err(format!("the download was cut: {} of {} bytes", done, size));
    }
    if crate::install::hex(hash.finish().as_ref()) != sha256.to_lowercase() {
        return Err(format!("{} does not match its fingerprint", name));
    }
    out.sync_all().map_err(|e| format!("cannot write {}: {e}", to.display()))
}

/// Installe `wheels` dans `root/<ORT>/` ; `progress(reçu, total)`.
pub fn install(src: &dyn Fetch, wheels: &[Wheel], root: &Path, cancel: &AtomicBool, mut progress: impl FnMut(u64, u64)) -> Result<Installed, String> {
    let mut list = Vec::new();
    for w in wheels {
        stopped(cancel)?;
        let mut text = Vec::new();
        src.get(&format!("{PYPI}/{}/{}/json", w.name, w.version))?.take(16 << 20).read_to_end(&mut text).map_err(|e| format!("cannot read PyPI: {e}"))?;
        let meta: Value = serde_json::from_slice(&text).map_err(|_| format!("PyPI sent no file list for {} {}", w.name, w.version))?;
        list.push(pick(*w, &meta)?);
    }
    let total: u64 = list.iter().map(|r| r.size).sum();
    std::fs::create_dir_all(root).map_err(|e| format!("cannot create {}: {e}", root.display()))?;
    // Les wheels et ce qui en est extrait, au plus fort : environ deux fois le téléchargement.
    if let Some((_, free)) = crate::disks::space(root) {
        let need = total.saturating_mul(2);
        if free < need {
            return Err(format!("not enough disk space: {} needed, {} free", gb(need), gb(free)));
        }
    }
    let partial = root.join(".partial");
    let downloads = root.join(".download");
    let _ = std::fs::remove_dir_all(&partial);
    let _ = std::fs::remove_dir_all(&downloads);
    let r = (|| {
        std::fs::create_dir_all(&partial).map_err(|e| format!("cannot create {}: {e}", partial.display()))?;
        std::fs::create_dir_all(&downloads).map_err(|e| format!("cannot create {}: {e}", downloads.display()))?;
        let mut done = 0u64;
        progress(0, total);
        for r in &list {
            let file = downloads.join(&r.filename);
            save(src.get(&r.url)?, &file, r, cancel, |n| {
                done += n;
                progress(done, total);
            })?;
            let got = unzip(&file, r.wheel.keep, &partial, cancel)?;
            let _ = std::fs::remove_file(&file);
            if let Some(k) = r.wheel.keep.iter().find(|k| !got.iter().any(|g| g.starts_with(*k))) {
                return Err(format!("{} has no {k}", r.filename));
            }
        }
        finish(&partial, root, &list)
    })();
    let _ = std::fs::remove_dir_all(&downloads);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    r
}

pub fn gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / 1e9)
}

/// Met en place ce qui a été extrait : les liens de `libonnxruntime.so`, la fiche, puis le dossier
/// à sa place (les versions plus anciennes partent).
fn finish(partial: &Path, root: &Path, list: &[Resolved]) -> Result<Installed, String> {
    let names: Vec<String> = std::fs::read_dir(partial).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let ort = names.iter().find(|n| n.starts_with("libonnxruntime.so.")).ok_or("ONNX Runtime is missing from its wheel")?;
    for link in ["libonnxruntime.so", "libonnxruntime.so.1"] {
        if ort != link {
            std::os::unix::fs::symlink(ort, partial.join(link)).map_err(|e| format!("cannot link {link}: {e}"))?;
        }
    }
    let bytes = names.iter().filter_map(|n| std::fs::symlink_metadata(partial.join(n)).ok()).map(|m| m.len()).sum();
    let info = Installed {
        onnxruntime: ORT.into(),
        cuda: CUDA.into(),
        cudnn: CUDNN.into(),
        bytes,
        wheels: list.iter().map(|r| Taken { name: r.wheel.name.into(), version: r.wheel.version.into(), sha256: r.sha256.clone() }).collect(),
        dir: root.join(ORT),
    };
    strata_core::files::write_json(&partial.join(MARK), &info, false).map_err(|e| format!("cannot write {MARK}: {e}"))?;
    let _ = std::fs::remove_dir_all(&info.dir);
    std::fs::rename(partial, &info.dir).map_err(|e| format!("cannot move {}: {e}", partial.display()))?;
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n != ORT && !n.starts_with('.') {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    Ok(info)
}

// ---------- Le zip ----------

/// Un fichier d'un zip (son répertoire central).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    method: u16,
    crc: u32,
    csize: u64,
    usize: u64,
    offset: u64,
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[i..i + 8]);
    u64::from_le_bytes(a)
}

/// Le répertoire central d'un zip (zip64 compris).
pub fn entries(f: &mut File) -> Result<Vec<Entry>, String> {
    const NOT: &str = "not a zip archive";
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let tail_len = len.min(65_557 + 20);
    let mut tail = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(len - tail_len)).and_then(|_| f.read_exact(&mut tail)).map_err(|e| e.to_string())?;
    let i = tail.windows(4).rposition(|w| w == b"PK\x05\x06").filter(|i| i + 22 <= tail.len()).ok_or(NOT)?;
    let (mut size, mut off) = (u32_at(&tail, i + 12) as u64, u32_at(&tail, i + 16) as u64);
    if size == 0xFFFF_FFFF || off == 0xFFFF_FFFF || u16_at(&tail, i + 10) == 0xFFFF {
        if i < 20 || &tail[i - 20..i - 16] != b"PK\x06\x07" {
            return Err(NOT.into());
        }
        let mut z = [0u8; 56];
        f.seek(SeekFrom::Start(u64_at(&tail, i - 12))).and_then(|_| f.read_exact(&mut z)).map_err(|e| e.to_string())?;
        if &z[..4] != b"PK\x06\x06" {
            return Err(NOT.into());
        }
        size = u64_at(&z, 40);
        off = u64_at(&z, 48);
    }
    if size > 64 << 20 || off.saturating_add(size) > len {
        return Err(NOT.into());
    }
    let mut cd = vec![0u8; size as usize];
    f.seek(SeekFrom::Start(off)).and_then(|_| f.read_exact(&mut cd)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut p = 0;
    while p + 46 <= cd.len() && &cd[p..p + 4] == b"PK\x01\x02" {
        let (nl, el, cl) = (u16_at(&cd, p + 28) as usize, u16_at(&cd, p + 30) as usize, u16_at(&cd, p + 32) as usize);
        if p + 46 + nl + el > cd.len() {
            return Err(NOT.into());
        }
        let mut e = Entry {
            name: String::from_utf8_lossy(&cd[p + 46..p + 46 + nl]).into_owned(),
            method: u16_at(&cd, p + 10),
            crc: u32_at(&cd, p + 16),
            csize: u32_at(&cd, p + 20) as u64,
            usize: u32_at(&cd, p + 24) as u64,
            offset: u32_at(&cd, p + 42) as u64,
        };
        // Les tailles et la position en 64 bits (zip64), dans cet ordre, pour celles à 0xFFFFFFFF.
        let extra = &cd[p + 46 + nl..p + 46 + nl + el];
        let mut x = 0;
        while x + 4 <= extra.len() {
            let (id, n) = (u16_at(extra, x), u16_at(extra, x + 2) as usize);
            let data = &extra[(x + 4).min(extra.len())..(x + 4 + n).min(extra.len())];
            if id == 1 {
                let mut k = 0;
                for v in [&mut e.usize, &mut e.csize, &mut e.offset] {
                    if *v == 0xFFFF_FFFF && k + 8 <= data.len() {
                        *v = u64_at(data, k);
                        k += 8;
                    }
                }
            }
            x += 4 + n;
        }
        out.push(e);
        p += 46 + nl + el + cl;
    }
    Ok(out)
}

/// Le nom d'un fichier gardé : une bibliothèque dont le nom commence par l'un de `keep` (pas les
/// variantes `.alt.` de NVRTC).
fn kept<'a>(name: &'a str, keep: &[&str]) -> Option<&'a str> {
    let base = name.rsplit('/').next()?;
    let ok = !base.contains(".alt.") && base.contains(".so") && !base.contains("..") && !base.contains('\\') && keep.iter().any(|k| base.starts_with(k));
    ok.then_some(base)
}

/// Extrait de `zip` les bibliothèques de `keep` dans `dest` (à plat), CRC vérifié ; rend leurs noms.
pub fn unzip(zip: &Path, keep: &[&str], dest: &Path, cancel: &AtomicBool) -> Result<Vec<String>, String> {
    let mut f = File::open(zip).map_err(|e| format!("cannot read {}: {e}", zip.display()))?;
    let damaged = |n: &str| format!("{} is damaged ({n})", zip.file_name().unwrap_or_default().to_string_lossy());
    let mut got = Vec::new();
    for e in entries(&mut f).map_err(|e| format!("{}: {e}", zip.display()))? {
        let Some(base) = kept(&e.name, keep) else { continue };
        let mut head = [0u8; 30];
        f.seek(SeekFrom::Start(e.offset)).and_then(|_| f.read_exact(&mut head)).map_err(|_| damaged(base))?;
        if &head[..4] != b"PK\x03\x04" {
            return Err(damaged(base));
        }
        let data = e.offset + 30 + u16_at(&head, 26) as u64 + u16_at(&head, 28) as u64;
        f.seek(SeekFrom::Start(data)).map_err(|_| damaged(base))?;
        let raw = (&mut f).take(e.csize);
        let mut from: Box<dyn Read + '_> = match e.method {
            0 => Box::new(raw),
            8 => Box::new(flate2::read::DeflateDecoder::new(raw)),
            m => return Err(format!("{base}: compression {m} is not supported")),
        };
        let to = dest.join(base);
        let mut out = File::create(&to).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        let mut crc = flate2::Crc::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut n_all = 0u64;
        loop {
            stopped(cancel)?;
            let n = from.read(&mut buf).map_err(|_| damaged(base))?;
            if n == 0 {
                break;
            }
            n_all += n as u64;
            if n_all > e.usize {
                return Err(damaged(base));
            }
            crc.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        }
        if n_all != e.usize || crc.sum() != e.crc {
            return Err(damaged(base));
        }
        got.push(base.to_string());
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Un zip (deflate, ou stocké pour `stored`), comme ceux de PyPI.
    fn zip(files: &[(&str, &[u8])], stored: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in files {
            let packed = if stored {
                data.to_vec()
            } else {
                let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(data).unwrap();
                z.finish().unwrap()
            };
            let mut crc = flate2::Crc::new();
            crc.update(data);
            let method: u16 = if stored { 0 } else { 8 };
            let offset = out.len() as u32;
            let common = |v: &mut Vec<u8>| {
                v.extend(method.to_le_bytes());
                v.extend([0u8; 4]);
                v.extend(crc.sum().to_le_bytes());
                v.extend((packed.len() as u32).to_le_bytes());
                v.extend((data.len() as u32).to_le_bytes());
                v.extend((name.len() as u16).to_le_bytes());
                v.extend(0u16.to_le_bytes());
            };
            out.extend(b"PK\x03\x04\x14\x00\x00\x00");
            common(&mut out);
            out.extend(name.as_bytes());
            out.extend(&packed);
            cd.extend(b"PK\x01\x02\x14\x00\x14\x00\x00\x00");
            common(&mut cd);
            // Commentaire, disque, attributs interne et externe.
            cd.extend([0u8; 10]);
            cd.extend(offset.to_le_bytes());
            cd.extend(name.as_bytes());
        }
        let at = out.len() as u32;
        out.extend(&cd);
        out.extend(b"PK\x05\x06\x00\x00\x00\x00");
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((cd.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out
    }

    fn sha(b: &[u8]) -> String {
        crate::install::hex(ring::digest::digest(&ring::digest::SHA256, b).as_ref())
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("strata-gpu-libs-{tag}-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// PyPI en mémoire : les fiches JSON et les wheels.
    struct Fake(HashMap<String, Vec<u8>>);

    impl Fetch for Fake {
        fn get(&self, url: &str) -> Result<Box<dyn Read>, String> {
            self.0.get(url).map(|b| Box::new(std::io::Cursor::new(b.clone())) as Box<dyn Read>).ok_or_else(|| format!("pypi.org answered HTTP 404 ({url})"))
        }
    }

    /// Une wheel factice pour `w` : une bibliothèque par élément de `keep`, et des fichiers à laisser.
    fn wheel_for(w: &Wheel) -> Vec<u8> {
        let mut names: Vec<String> = w
            .keep
            .iter()
            .map(|k| match *k {
                "libcudnn" => "nvidia/cudnn/lib/libcudnn_ops.so.9".to_string(),
                k if k.ends_with('.') => format!("lib/{k}9"),
                k => format!("lib/{k}"),
            })
            .collect();
        names.push("lib/libnvrtc.alt.so.12".into());
        names.push("pkg/__init__.py".into());
        let bodies: Vec<(String, Vec<u8>)> = names.iter().map(|n| (n.clone(), format!("ELF {n} ").repeat(50).into_bytes())).collect();
        let refs: Vec<(&str, &[u8])> = bodies.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        zip(&refs, false)
    }

    fn pypi(wheels: &[Wheel], bad_hash: Option<&str>) -> Fake {
        let mut m = HashMap::new();
        for w in wheels {
            let file = wheel_for(w);
            let fname = format!("{}-{}-py3-none-manylinux_2_27_x86_64.whl", w.name.replace('-', "_"), w.version);
            let url = format!("https://files.example/{fname}");
            let digest = if bad_hash == Some(w.name) { "0".repeat(64) } else { sha(&file) };
            let meta = json!({"urls": [
                {"filename": fname.replace("x86_64", "aarch64"), "packagetype": "bdist_wheel", "url": "https://files.example/arm.whl", "size": 1, "digests": {"sha256": "1".repeat(64)}},
                {"filename": fname, "packagetype": "bdist_wheel", "url": url, "size": file.len(), "digests": {"sha256": digest}, "yanked": false},
            ]});
            m.insert(format!("{PYPI}/{}/{}/json", w.name, w.version), serde_json::to_vec(&meta).unwrap());
            m.insert(url, file);
        }
        Fake(m)
    }

    #[test]
    fn zips_are_read_and_checked() {
        let d = tmp("zip");
        for stored in [false, true] {
            let z = d.join(format!("a{stored}.whl"));
            std::fs::write(&z, zip(&[("x/lib/libcudart.so.12", b"hello cuda"), ("x/lib/libnvblas.so.12", b"no"), ("x/y.py", b"py")], stored)).unwrap();
            let out = d.join(format!("out{stored}"));
            std::fs::create_dir_all(&out).unwrap();
            let got = unzip(&z, &["libcudart.so.12"], &out, &AtomicBool::new(false)).unwrap();
            assert_eq!(got, ["libcudart.so.12"]);
            assert_eq!(std::fs::read(out.join("libcudart.so.12")).unwrap(), b"hello cuda");
            assert!(!out.join("libnvblas.so.12").exists());
        }
        // Un octet changé : le CRC le voit.
        let z = d.join("bad.whl");
        let mut b = zip(&[("libcurand.so.10", b"0123456789")], true);
        let at = b.windows(10).position(|w| w == b"0123456789").unwrap();
        b[at] = b'X';
        std::fs::write(&z, b).unwrap();
        assert!(unzip(&z, &["libcurand"], &d, &AtomicBool::new(false)).unwrap_err().contains("damaged"));
        std::fs::write(&z, b"not a zip at all").unwrap();
        assert!(unzip(&z, &["lib"], &d, &AtomicBool::new(false)).is_err());
        assert_eq!(kept("a/libnvrtc-builtins.alt.so.12.9", &["libnvrtc-builtins.so."]), None);
        assert_eq!(kept("a/libnvrtc-builtins.so.12.9", &["libnvrtc-builtins.so."]), Some("libnvrtc-builtins.so.12.9"));
        assert_eq!(kept("a/libcufftw.so.11", &["libcufft.so.11"]), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_wheel_for_this_machine_is_chosen() {
        let w = WHEELS[0];
        let meta = json!({"urls": [
            {"filename": "onnxruntime_gpu-1.26.0-cp312-cp312-win_amd64.whl", "packagetype": "bdist_wheel", "url": "https://x/w.whl", "size": 1, "digests": {"sha256": "a".repeat(64)}},
            {"filename": "onnxruntime_gpu-1.26.0-cp313-cp313t-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl", "packagetype": "bdist_wheel", "url": "https://x/t.whl", "size": 1, "digests": {"sha256": "b".repeat(64)}},
            {"filename": "onnxruntime_gpu-1.26.0-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl", "packagetype": "bdist_wheel", "url": "https://x/l.whl", "size": 276971796, "digests": {"sha256": "C".repeat(64)}},
        ]});
        let r = pick(w, &meta).unwrap();
        assert_eq!((r.url.as_str(), r.size, r.sha256.as_str()), ("https://x/l.whl", 276971796, "c".repeat(64).as_str()));
        assert!(pick(w, &json!({"urls": []})).is_err());
        assert!(pick(
            w,
            &json!({"urls": [{"filename": "a-manylinux_x86_64.whl", "packagetype": "bdist_wheel", "url": "http://x", "digests": {"sha256": "c".repeat(64)}}]})
        )
        .is_err());
    }

    #[test]
    fn install_puts_everything_in_place() {
        let d = tmp("install");
        let root = d.join("gpu-libs");
        std::fs::create_dir_all(root.join("1.20.0")).unwrap();
        let src = pypi(&WHEELS, None);
        let mut last = (0, 0);
        let i = install(&src, &WHEELS, &root, &AtomicBool::new(false), |a, b| last = (a, b)).unwrap();
        assert!(last.1 > 0 && last.0 == last.1);
        assert_eq!(i.dir, root.join(ORT));
        for f in [
            "libonnxruntime.so.9",
            "libonnxruntime_providers_cuda.so",
            "libcudart.so.12",
            "libcublasLt.so.12",
            "libcudnn_ops.so.9",
            "libnvrtc-builtins.so.9",
            MARK,
        ] {
            assert!(i.dir.join(f).exists(), "{f}");
        }
        assert!(!i.dir.join("libnvrtc.alt.so.12").exists() && !i.dir.join("__init__.py").exists());
        assert_eq!(std::fs::read_link(i.dir.join("libonnxruntime.so")).unwrap(), Path::new("libonnxruntime.so.9"));
        // Plus de version ancienne, ni de restes.
        let left: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, [ORT]);
        let seen = installed(&d).unwrap();
        assert_eq!((seen.onnxruntime.as_str(), seen.bytes, seen.wheels.len()), (ORT, i.bytes, WHEELS.len()));
        let env = env(&d);
        assert_eq!(env[0], (VAR_ORT.to_string(), root.join(ORT).join("libonnxruntime.so").display().to_string()));
        assert!(env[1].1.starts_with(&root.join(ORT).display().to_string()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_bad_fingerprint_or_a_cancel_leaves_nothing() {
        let d = tmp("bad");
        let root = d.join("gpu-libs");
        let e = install(&pypi(&WHEELS, Some("nvidia-cublas-cu12")), &WHEELS, &root, &AtomicBool::new(false), |_, _| {}).unwrap_err();
        assert!(e.contains("fingerprint"), "{e}");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(installed(&d).is_none() && env(&d).is_empty());
        assert_eq!(install(&pypi(&WHEELS, None), &WHEELS, &root, &AtomicBool::new(true), |_, _| {}).unwrap_err(), CANCELLED);
        // Sans ONNX Runtime : refusé.
        assert!(install(&pypi(&WHEELS[1..2], None), &WHEELS[1..2], &root, &AtomicBool::new(false), |_, _| {}).is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_system_proxy_is_read() {
        assert_eq!(
            proxy_in("PATH=\"/usr/bin\"\nall_proxy=socks5://a:1\nexport https_proxy=\"http://proxy.lan:3128\"\n").as_deref(),
            Some("http://proxy.lan:3128")
        );
        assert_eq!(proxy_in("ALL_PROXY='http://b:8080'\n").as_deref(), Some("http://b:8080"));
        assert_eq!(proxy_in("PATH=/bin\nhttps_proxy=\n"), None);
    }

    #[test]
    fn the_pinned_wheels_hold_together() {
        assert_eq!(WHEELS[0].version, ORT);
        assert!(WHEELS.iter().all(|w| w.name == "onnxruntime-gpu" || w.name.ends_with("-cu12")));
        assert!(WHEELS.iter().any(|w| w.name == "nvidia-cudnn-cu12" && w.version.starts_with(CUDNN)));
        assert!(WHEELS.iter().any(|w| w.name == "nvidia-cuda-runtime-cu12" && w.version.starts_with(CUDA)));
    }
}
