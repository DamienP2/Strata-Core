//! TensorRT pour les plugins (Réglages › Matériel › GPU, avec ONNX Runtime) : les bibliothèques de
//! TensorRT 10 (`libnvinfer`, son greffon, l'analyseur ONNX et les ressources de construction des
//! moteurs pour les cartes Turing et plus récentes), installées une fois pour tout le serveur dans
//! `<données>/tensorrt/<version>/`.
//!
//! Prises de la wheel officielle de NVIDIA (`tensorrt-cu12-libs`, sur pypi.nvidia.com : PyPI n'en a
//! que l'amorce), à la version, la taille et l'empreinte SHA-256 fixées ici ; seules les `.so` utiles
//! sont gardées (CRC de chacune), le tout monté dans `.partial/` puis mis en place d'un coup. Même
//! fil à part, même annulation et même proxy que `gpu_libs`.
//!
//! TensorRT 10 pour CUDA 12 : il prend cudart, cuBLAS et cuDNN installés avec ONNX Runtime ; le
//! fournisseur TensorRT d'ONNX Runtime 1.26 demande `libnvinfer.so.10` et `libnvonnxparser.so.10`.
//! Les plugins lancés par le Core reçoivent `STRATA_TENSORRT` (le chemin de `libnvinfer.so.10`) et
//! le dossier dans `LD_LIBRARY_PATH` (`gpu_libs::env`).
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

use super::gpu_libs::{self, Fetch, Job, CANCELLED};
use crate::state::{AppState, Shared};

pub const VERSION: &str = "10.16.1.11";
/// La wheel Linux x86_64 de pypi.nvidia.com, sa taille et son empreinte (lues dans l'index de
/// NVIDIA, le fragment `#sha256=` de son lien).
pub const URL: &str = "https://pypi.nvidia.com/tensorrt-cu12-libs/tensorrt_cu12_libs-10.16.1.11-py3-none-manylinux_2_28_x86_64.whl";
pub const SIZE: u64 = 4_304_294_549;
pub const SHA256: &str = "8e45036efeb964d323231544442a73619201136ccc84392560254cc8f0d516e4";
/// Ce qu'on en garde : le moteur, son greffon, l'analyseur ONNX, et les ressources de construction
/// (pas celles pour Windows).
pub const KEEP: &[&str] =
    &["libnvinfer.so.10", "libnvinfer_plugin.so.10", "libnvonnxparser.so.10", "libnvinfer_builder_resource_ptx", "libnvinfer_builder_resource_sm"];
/// La variable donnée aux plugins, et la bibliothèque qu'elle nomme.
pub const VAR: &str = "STRATA_TENSORRT";
pub const LIB: &str = "libnvinfer.so.10";
const MARK: &str = "strata-tensorrt.json";

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("tensorrt")
}

/// Une installation en place.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(skip)]
    pub dir: PathBuf,
}

pub fn installed(data_dir: &Path) -> Option<Installed> {
    let root = root(data_dir);
    let mut dirs: Vec<PathBuf> =
        std::fs::read_dir(&root).ok()?.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
    dirs.sort();
    dirs.into_iter().rev().find_map(|dir| {
        let mut i: Installed = serde_json::from_slice(&std::fs::read(dir.join(MARK)).ok()?).ok()?;
        dir.join(LIB).exists().then(|| {
            i.dir = dir;
            i
        })
    })
}

static JOB: Mutex<Job> = Mutex::new(Job { running: false, done: 0, total: 0, error: None });
static CANCEL: AtomicBool = AtomicBool::new(false);

fn job() -> std::sync::MutexGuard<'static, Job> {
    JOB.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn job_now() -> Job {
    job().clone()
}

pub fn view(data_dir: &Path) -> Value {
    json!({ "installed": installed(data_dir), "job": job().clone(), "download": SIZE, "version": VERSION })
}

/// Lance l'installation dans un fil à part.
pub fn start(s: &Shared) -> Result<(), String> {
    if !gpu_libs::supported() {
        return Err("TensorRT is only available on Linux x86_64".into());
    }
    {
        let mut j = job();
        if j.running {
            return Err("TensorRT is already being installed".into());
        }
        *j = Job { running: true, done: 0, total: SIZE, error: None };
    }
    CANCEL.store(false, Ordering::SeqCst);
    let weak = std::sync::Arc::downgrade(s);
    let root = root(&s.data_dir);
    let spawned = std::thread::Builder::new().name("tensorrt".into()).spawn(move || {
        let r = install(&gpu_libs::Http::new(), URL, SIZE, SHA256, VERSION, &root, &CANCEL, |done, total| {
            let mut j = job();
            j.done = done;
            j.total = total;
        });
        match &r {
            Ok(i) => tracing::info!("TensorRT {} installed ({} bytes)", i.version, i.bytes),
            Err(e) if e == CANCELLED => tracing::info!("TensorRT: installation cancelled"),
            Err(e) => tracing::warn!("TensorRT not installed: {e}"),
        }
        if let Some(s) = weak.upgrade() {
            if r.is_ok() {
                gpu_libs::mark_stale(&s);
                crate::ai::notify_runtime(&s, "tensorrt");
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

pub fn remove(s: &AppState) -> Result<(), String> {
    if job().running {
        return Err("TensorRT is being installed".into());
    }
    let root = root(&s.data_dir);
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| format!("cannot remove {}: {e}", root.display()))?;
    }
    job().error = None;
    gpu_libs::mark_stale(s);
    crate::ai::notify_runtime(s, "tensorrt");
    Ok(())
}

/// Télécharge la wheel `url` (`size` octets, empreinte `sha256`), en garde `KEEP` dans
/// `root/<version>/` ; `progress(reçu, total)`.
#[allow(clippy::too_many_arguments)]
pub fn install(
    src: &dyn Fetch,
    url: &str,
    size: u64,
    sha256: &str,
    version: &str,
    root: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<Installed, String> {
    gpu_libs::stopped(cancel)?;
    std::fs::create_dir_all(root).map_err(|e| format!("cannot create {}: {e}", root.display()))?;
    // La wheel et ce qui en est extrait, au plus fort.
    if let Some((_, free)) = crate::disks::space(root) {
        let need = size.saturating_mul(2);
        if free < need {
            return Err(format!("not enough disk space: {} needed, {} free", gpu_libs::gb(need), gpu_libs::gb(free)));
        }
    }
    let partial = root.join(".partial");
    let downloads = root.join(".download");
    let _ = std::fs::remove_dir_all(&partial);
    let _ = std::fs::remove_dir_all(&downloads);
    let r = (|| {
        std::fs::create_dir_all(&partial).map_err(|e| format!("cannot create {}: {e}", partial.display()))?;
        std::fs::create_dir_all(&downloads).map_err(|e| format!("cannot create {}: {e}", downloads.display()))?;
        let name = url.rsplit('/').next().unwrap_or("tensorrt.whl").to_string();
        let file = downloads.join(&name);
        let mut done = 0u64;
        progress(0, size);
        gpu_libs::save_checked(src.get(url)?, &file, &name, size, sha256, cancel, |n| {
            done += n;
            progress(done, size);
        })?;
        let got = gpu_libs::unzip(&file, KEEP, &partial, cancel)?;
        let _ = std::fs::remove_file(&file);
        if let Some(k) = KEEP[..3].iter().find(|k| !got.iter().any(|g| g.starts_with(*k))) {
            return Err(format!("{name} has no {k}"));
        }
        // Les noms sans version, pour qui charge `libnvinfer.so`.
        for (link, to) in
            [("libnvinfer.so", "libnvinfer.so.10"), ("libnvinfer_plugin.so", "libnvinfer_plugin.so.10"), ("libnvonnxparser.so", "libnvonnxparser.so.10")]
        {
            std::os::unix::fs::symlink(to, partial.join(link)).map_err(|e| format!("cannot link {link}: {e}"))?;
        }
        let bytes = got.iter().filter_map(|n| std::fs::metadata(partial.join(n)).ok()).map(|m| m.len()).sum();
        let info = Installed { version: version.into(), bytes, sha256: sha256.into(), dir: root.join(version) };
        strata_core::files::write_json(&partial.join(MARK), &info, false).map_err(|e| format!("cannot write {MARK}: {e}"))?;
        let _ = std::fs::remove_dir_all(&info.dir);
        std::fs::rename(&partial, &info.dir).map_err(|e| format!("cannot move {}: {e}", partial.display()))?;
        for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n != version && !n.starts_with('.') {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        Ok(info)
    })();
    let _ = std::fs::remove_dir_all(&downloads);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    struct One(String, Vec<u8>);

    impl Fetch for One {
        fn get(&self, url: &str) -> Result<Box<dyn Read>, String> {
            if url == self.0 {
                Ok(Box::new(std::io::Cursor::new(self.1.clone())))
            } else {
                Err(format!("HTTP 404 ({url})"))
            }
        }
    }

    /// Une wheel stockée (sans compression) avec ces fichiers.
    fn wheel(files: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for name in files {
            let data = format!("ELF {name}").into_bytes();
            let mut crc = flate2::Crc::new();
            crc.update(&data);
            let offset = out.len() as u32;
            let common = |v: &mut Vec<u8>| {
                v.extend(0u16.to_le_bytes());
                v.extend([0u8; 4]);
                v.extend(crc.sum().to_le_bytes());
                v.extend((data.len() as u32).to_le_bytes());
                v.extend((data.len() as u32).to_le_bytes());
                v.extend((name.len() as u16).to_le_bytes());
                v.extend(0u16.to_le_bytes());
            };
            out.extend(b"PK\x03\x04\x14\x00\x00\x00");
            common(&mut out);
            out.extend(name.as_bytes());
            out.extend(&data);
            cd.extend(b"PK\x01\x02\x14\x00\x14\x00\x00\x00");
            common(&mut cd);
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

    #[test]
    fn tensorrt_is_installed_checked_and_linked() {
        let d = std::env::temp_dir().join(format!("strata-trt-{}", strata_core::new_id()));
        let root = root(&d);
        let w = wheel(&[
            "tensorrt_libs/libnvinfer.so.10",
            "tensorrt_libs/libnvinfer_plugin.so.10",
            "tensorrt_libs/libnvonnxparser.so.10",
            "tensorrt_libs/libnvinfer_builder_resource_sm75.so.10.16.1",
            "tensorrt_libs/libnvinfer_builder_resource_win_sm75.so.10.16.1",
            "tensorrt_libs/__init__.py",
        ]);
        let sha = crate::install::hex(ring::digest::digest(&ring::digest::SHA256, &w).as_ref());
        let src = One("https://x/trt.whl".into(), w.clone());
        // Une autre empreinte : refusé, rien ne reste.
        let e = install(&src, "https://x/trt.whl", w.len() as u64, &"0".repeat(64), "10.0", &root, &AtomicBool::new(false), |_, _| {}).unwrap_err();
        assert!(e.contains("fingerprint"), "{e}");
        assert!(installed(&d).is_none());
        // Annulé : rien.
        assert_eq!(install(&src, "https://x/trt.whl", w.len() as u64, &sha, "10.0", &root, &AtomicBool::new(true), |_, _| {}).unwrap_err(), CANCELLED);
        let i = install(&src, "https://x/trt.whl", w.len() as u64, &sha, "10.0", &root, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(i.dir.join("libnvinfer_builder_resource_sm75.so.10.16.1").exists());
        assert!(!i.dir.join("libnvinfer_builder_resource_win_sm75.so.10.16.1").exists());
        assert_eq!(std::fs::read_link(i.dir.join("libnvinfer.so")).unwrap(), Path::new("libnvinfer.so.10"));
        assert_eq!(installed(&d).unwrap().version, "10.0");
        // Donné aux plugins, avec son dossier dans LD_LIBRARY_PATH.
        let env = gpu_libs::env(&d);
        assert!(env.iter().any(|(k, v)| k == VAR && v.ends_with(LIB)));
        assert!(env.iter().any(|(k, v)| k == "LD_LIBRARY_PATH" && v.starts_with(&i.dir.display().to_string())));
        // Sans le moteur : refusé.
        let w2 = wheel(&["tensorrt_libs/libnvinfer_plugin.so.10"]);
        let sha2 = crate::install::hex(ring::digest::digest(&ring::digest::SHA256, &w2).as_ref());
        assert!(install(
            &One("https://x/b.whl".into(), w2.clone()),
            "https://x/b.whl",
            w2.len() as u64,
            &sha2,
            "10.1",
            &root,
            &AtomicBool::new(false),
            |_, _| {}
        )
        .is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_pinned_wheel_is_tensorrt_10() {
        assert!(VERSION.starts_with("10.") && URL.contains(VERSION) && URL.ends_with("_x86_64.whl"));
        assert_eq!(SHA256.len(), 64);
    }
}
