//! Les GPU du serveur (Réglages › Matériel › GPU) : NVIDIA, Intel, AMD. Pour chacun, son pilote, son
//! nœud de rendu (`/dev/dri/renderD128`), ce qu'il sait encoder et décoder (NVENC/NVDEC chez NVIDIA,
//! VA-API chez Intel et AMD), et sa charge. Les applis le lisent dans `/api/hardware/shared` pour
//! choisir où encoder, décoder ou rendre.
//!
//! Lu sur le bus PCI (`/sys`), avec `lspci` pour le nom, NVML (`nvml`) et `vainfo` pour le reste ;
//! gardé 3 s, relevé toutes les 2 s (les 60 dernières secondes de chacun, `history`).
//! Sans NVML : `nvidia-smi`, lourd (près d'une seconde de processeur à chaque lancement), espacé
//! (10 s quand une page montre les GPU, 1 min sinon ; ses processus seulement quand une page les
//! montre). Un nvidia-smi qui échoue (pilote et bibliothèques de versions différentes…) : son
//! erreur, en clair, dans la note de la carte, et il n'est redemandé qu'avec une attente croissante.
//! `STRATA_FAKE_GPU=nvidia,intel` : des GPU simulés (charge, processus, historique).
//! Qui y travaille et où le Core met son travail : `gpu_tasks`.
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// % du GPU.
    pub gpu: f32,
    /// % de l'encodeur et du décodeur matériels.
    pub encoder: f32,
    pub decoder: f32,
    pub memory_used_mb: u64,
    pub temperature: Option<f32>,
    /// La puissance prise (W).
    pub power: Option<f32>,
    /// Les sessions NVENC ouvertes.
    pub sessions: Option<u32>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    /// L'adresse PCI (`0000:3b:00.0`).
    pub pci: String,
    /// Son numéro pour NVENC/NVDEC (`-gpu`, `-hwaccel_device` : l'ordre PCI de nvidia-smi).
    pub index: Option<u32>,
    /// `nvidia`, `intel`, `amd`, `other`.
    pub vendor: &'static str,
    pub name: String,
    /// Le pilote du noyau en place (`nvidia`, `nouveau`, `i915`, `xe`, `amdgpu`).
    pub driver: Option<String>,
    pub driver_version: Option<String>,
    /// Le nœud de rendu, pour les applis.
    pub render_node: Option<String>,
    pub memory_mb: Option<u64>,
    /// L'interface d'encodage et de décodage : `nvenc` (NVIDIA) ou `vaapi`.
    pub api: Option<&'static str>,
    /// Les codecs encodés et décodés par le matériel (`h264`, `hevc`, `av1`…).
    pub encode: Vec<String>,
    pub decode: Vec<String>,
    /// Les sessions NVENC permises (0 : sans limite ; None : inconnu ou pas NVIDIA).
    pub nvenc_limit: Option<u32>,
    /// Prêt pour les applis : le bon pilote, et l'encodage en état.
    pub ready: bool,
    /// Ce qui manque, en clair.
    pub note: Option<String>,
    pub usage: Option<Usage>,
}

fn vendor_of(id: &str) -> &'static str {
    match id.trim() {
        "0x10de" => "nvidia",
        "0x8086" => "intel",
        "0x1002" => "amd",
        _ => "other",
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Ce qu'un outil écrit, en 5 s au plus : un pilote bloqué fait parfois attendre nvidia-smi pour
/// toujours, et il ne doit pas bloquer le Core (l'outil est alors arrêté).
fn output(prog: &str, args: &[&str]) -> Option<String> {
    match crate::cmd::run(prog, args, std::time::Duration::from_secs(5)) {
        Ok(d) => d.ok.then_some(d.stdout),
        Err(crate::cmd::Fail::Timeout) => {
            tracing::warn!("{prog} n'a pas répondu en 5 s : arrêté");
            None
        }
        Err(_) => None,
    }
}

/// `lspci -mm` : `00:02.0 "VGA compatible controller" "Intel Corporation" "Device 9a49" …`.
fn lspci_name(slot: &str) -> Option<String> {
    let out = output("lspci", &["-mm", "-s", slot])?;
    let fields: Vec<&str> = out.split('"').filter(|f| !f.trim().is_empty()).collect();
    // slot, classe, fabricant, appareil…
    let device = fields.get(3)?.trim();
    let vendor = fields.get(2)?.trim();
    let short = vendor.split_whitespace().next().unwrap_or_default();
    Some(if device.starts_with("Device ") { format!("{vendor} {device}") } else { format!("{short} {device}") })
}

/// Les codecs d'une sortie de `vainfo` : (encodés, décodés).
pub fn vaapi_codecs(vainfo: &str) -> (Vec<String>, Vec<String>) {
    let mut enc: Vec<String> = Vec::new();
    let mut dec: Vec<String> = Vec::new();
    for l in vainfo.lines() {
        let Some((profile, entry)) = l.split_once(':') else { continue };
        let p = profile.trim();
        let codec = if p.starts_with("VAProfileH264") {
            "h264"
        } else if p.starts_with("VAProfileHEVC") {
            "hevc"
        } else if p.starts_with("VAProfileAV1") {
            "av1"
        } else if p.starts_with("VAProfileVP9") {
            "vp9"
        } else if p.starts_with("VAProfileJPEG") {
            "jpeg"
        } else {
            continue;
        };
        let e = entry.trim();
        let list = if e.starts_with("VAEntrypointEnc") {
            &mut enc
        } else if e == "VAEntrypointVLD" {
            &mut dec
        } else {
            continue;
        };
        if !list.iter().any(|c| c == codec) {
            list.push(codec.into());
        }
    }
    (enc, dec)
}

/// Ce que NVENC/NVDEC savent faire, d'après le modèle (AV1 à l'encodage depuis Ada, au décodage
/// depuis Ampere).
pub fn nvidia_codecs(name: &str) -> (Vec<String>, Vec<String>) {
    let n = name.to_uppercase();
    let ada = ["GEFORCE RTX 40", "GEFORCE RTX 50", " L4", " L40", "ADA", "BLACKWELL", "RTX PRO"].iter().any(|k| n.contains(k));
    let ampere = ada || ["GEFORCE RTX 30", " A2", " A10", " A16", " A40", "RTX A"].iter().any(|k| n.contains(k));
    let mut enc = vec!["h264".to_string(), "hevc".to_string()];
    let mut dec = vec!["h264".to_string(), "hevc".to_string(), "vp9".to_string()];
    if ada {
        enc.push("av1".into());
    }
    if ampere {
        dec.push("av1".into());
    }
    (enc, dec)
}

/// Ce que nvidia-smi dit de chaque GPU (`index`, `pci.bus_id`, `name`…), par nom de champ. Un
/// pilote ancien ne connaît pas les sessions d'encodage : redemandé sans elles.
const SMI_FIELDS: [&str; 12] = [
    "index",
    "pci.bus_id",
    "name",
    "driver_version",
    "memory.total",
    "memory.used",
    "utilization.gpu",
    "utilization.encoder",
    "utilization.decoder",
    "temperature.gpu",
    "power.draw",
    "encoder.stats.sessionCount",
];

type SmiRows = Vec<HashMap<&'static str, String>>;

/// Ce que nvidia-smi a répondu de travers la dernière fois, quand, et l'attente avant de le
/// relancer : tant qu'il échoue, il n'est pas relancé à chaque relevé (10 s, 20 s, 40 s, puis
/// chaque minute), et l'erreur reste montrée sur la page.
static SMI_FAIL: Mutex<Option<(String, Instant, Duration)>> = Mutex::new(None);

fn nvidia_smi() -> Result<SmiRows, String> {
    if let Some((why, at, wait)) = SMI_FAIL.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        if at.elapsed() < *wait {
            return Err(why.clone());
        }
    }
    let r = query_smi();
    let mut f = SMI_FAIL.lock().unwrap_or_else(|p| p.into_inner());
    match &r {
        Ok(_) => {
            if f.take().is_some() {
                tracing::info!("nvidia-smi répond de nouveau");
            }
        }
        Err(why) => {
            let wait = f.as_ref().map_or(Duration::from_secs(10), |(_, _, w)| (*w * 2).min(Duration::from_secs(60)));
            // Une fois dans le journal (pas à chaque nouvel essai).
            if f.as_ref().is_none_or(|(w, _, _)| w != why) {
                tracing::warn!("nvidia-smi : {why}");
            }
            *f = Some((why.clone(), Instant::now(), wait));
        }
    }
    r
}

/// Une page qui montre la charge des GPU ou de leurs processus a été lue (ms depuis le départ).
static VIEWED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn since_start() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Une page montre les GPU (la barre du haut, l'utilisation, la page GPU) : sans NVML,
/// nvidia-smi n'est relevé de près que pendant ce temps.
pub fn viewed() {
    VIEWED.store(since_start(), std::sync::atomic::Ordering::Relaxed);
}

/// Une page montre les GPU depuis moins de 30 s.
fn watched() -> bool {
    let at = VIEWED.load(std::sync::atomic::Ordering::Relaxed);
    at != 0 && since_start().saturating_sub(at) < 30_000
}

/// Sans NVML, nvidia-smi au plus tous les `SMI_WATCHED` quand une page montre les GPU, sinon tous
/// les `SMI_IDLE` (la répartition du travail du Core sur les GPU s'en sert aussi).
const SMI_WATCHED: Duration = Duration::from_secs(10);
const SMI_IDLE: Duration = Duration::from_secs(60);
/// Ses processus (`pmon`, une seconde de mesure) : seulement quand une page les montre, au plus
/// tous les 12 s (le relevé reste valable 15 s).
const PMON_EVERY: Duration = Duration::from_secs(12);

/// La charge des GPU NVIDIA : NVML, sinon le dernier nvidia-smi s'il est assez récent.
fn nvidia_rows() -> Result<SmiRows, String> {
    if let Some(rows) = super::nvml::rows() {
        return Ok(rows);
    }
    static LAST: Mutex<Option<(Instant, Result<SmiRows, String>)>> = Mutex::new(None);
    let every = if watched() { SMI_WATCHED } else { SMI_IDLE };
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, r)) = last.as_ref() {
        if at.elapsed() < every {
            return r.clone();
        }
    }
    let r = nvidia_smi();
    *last = Some((Instant::now(), r.clone()));
    r
}

fn query_smi() -> Result<SmiRows, String> {
    let mut why = String::from("nvidia-smi failed");
    for n in [SMI_FIELDS.len(), SMI_FIELDS.len() - 2] {
        let q = format!("--query-gpu={}", SMI_FIELDS[..n].join(","));
        match crate::cmd::run("nvidia-smi", &[&q, "--format=csv,noheader,nounits"], Duration::from_secs(5)) {
            Ok(d) if d.ok => return Ok(parse_smi(&d.stdout, &SMI_FIELDS[..n])),
            Ok(d) => {
                let said = format!("{}\n{}", d.stdout, d.stderr);
                why = smi_error(&said);
                // Seul un champ inconnu (un pilote ancien) vaut d'être redemandé sans lui.
                if !said.to_lowercase().contains("field") {
                    break;
                }
            }
            Err(crate::cmd::Fail::Timeout) => return Err("nvidia-smi does not answer: the NVIDIA driver may be stuck, restart the server".into()),
            Err(crate::cmd::Fail::Spawn(_)) => return Err("nvidia-smi is missing: install the NVIDIA driver".into()),
        }
    }
    Err(why)
}

/// Ce que dit un nvidia-smi qui échoue, en clair.
pub fn smi_error(said: &str) -> String {
    let low = said.to_lowercase();
    if low.contains("driver/library version mismatch") {
        "NVIDIA driver and libraries of different versions: restart the server".into()
    } else if low.contains("couldn't communicate with the nvidia driver") {
        "nvidia-smi cannot reach the NVIDIA driver: check that it is loaded, or restart the server".into()
    } else if low.contains("no devices were found") {
        "nvidia-smi finds no GPU".into()
    } else if low.contains("insufficient permissions") {
        "nvidia-smi: insufficient permissions".into()
    } else {
        match said.lines().map(str::trim).find(|l| !l.is_empty()) {
            Some(l) => format!("nvidia-smi: {}", l.chars().take(200).collect::<String>()),
            None => "nvidia-smi failed".into(),
        }
    }
}

pub fn parse_smi(text: &str, fields: &[&'static str]) -> Vec<HashMap<&'static str, String>> {
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| fields.iter().copied().zip(l.split(',').map(|f| f.trim().to_string())).collect()).collect()
}

/// Les sessions NVENC d'une carte grand public, d'après son pilote (3, 5 depuis 530, 8 depuis
/// 551) ; les cartes professionnelles n'en ont pas (0).
pub fn nvenc_limit(name: &str, driver: Option<&str>) -> u32 {
    let n = name.to_uppercase();
    if !(n.contains("GEFORCE") || n.contains("TITAN")) {
        return 0;
    }
    match driver.and_then(|d| d.split('.').next()?.parse::<u32>().ok()).unwrap_or(0) {
        v if v >= 551 => 8,
        v if v >= 530 => 5,
        _ => 3,
    }
}

/// `00000000:3B:00.0` et `0000:3b:00.0` : le même bus.
fn same_bus(a: &str, b: &str) -> bool {
    let tail = |s: &str| s.to_lowercase().rsplit(':').take(2).collect::<Vec<_>>().join(":");
    tail(a) == tail(b)
}

fn num(s: Option<&String>) -> Option<f64> {
    s.and_then(|v| v.parse::<f64>().ok())
}

/// La charge d'une carte AMD, d'après le noyau (`amdgpu`).
fn amd_usage(d: &Path) -> Option<Usage> {
    let n = |p: &Path| read(p).parse::<f64>().ok();
    let busy = n(&d.join("gpu_busy_percent"))?;
    let hwmon = std::fs::read_dir(d.join("hwmon")).ok().and_then(|r| r.flatten().next()).map(|e| e.path());
    let h = |f: &str| hwmon.as_ref().and_then(|p| n(&p.join(f)));
    Some(Usage {
        gpu: busy as f32,
        memory_used_mb: n(&d.join("mem_info_vram_used")).map_or(0, |b| (b / 1_048_576.0) as u64),
        temperature: h("temp1_input").map(|m| (m / 1000.0) as f32),
        power: h("power1_average").or_else(|| h("power1_input")).map(|u| (u / 1e6) as f32),
        ..Usage::default()
    })
}

fn scan() -> Vec<Gpu> {
    let mut out = Vec::new();
    // nvidia-smi seulement s'il y a une carte NVIDIA à son pilote.
    let mut smi: Option<Result<SmiRows, String>> = None;
    for e in std::fs::read_dir("/sys/bus/pci/devices").into_iter().flatten().flatten() {
        let d = e.path();
        if !read(&d.join("class")).starts_with("0x03") {
            continue;
        }
        let pci = e.file_name().to_string_lossy().into_owned();
        let vendor = vendor_of(&read(&d.join("vendor")));
        // Seulement NVIDIA, Intel et AMD : l'écran virtuel d'une VM (QEMU, VMware, VirtualBox,
        // Hyper-V, virtio) ou celui du contrôleur d'un serveur (ASPEED, Matrox) n'encode rien.
        if vendor == "other" {
            continue;
        }
        let driver = std::fs::read_link(d.join("driver")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()));
        let render_node = std::fs::read_dir(d.join("drm"))
            .ok()
            .and_then(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.starts_with("renderD")))
            .map(|n| format!("/dev/dri/{n}"));
        let mut g = Gpu {
            name: memo(format!("lspci {pci}"), || lspci_name(&pci)).unwrap_or_else(|| format!("{vendor} {}", read(&d.join("device")))),
            pci,
            vendor,
            driver: driver.clone(),
            render_node,
            ..Gpu::default()
        };
        match vendor {
            "nvidia" if driver.as_deref() == Some("nvidia") => {
                let rows = match smi.get_or_insert_with(nvidia_rows) {
                    Ok(rows) => rows.as_slice(),
                    Err(why) => {
                        g.note = Some(why.clone());
                        &[]
                    }
                };
                if let Some(row) = rows.iter().find(|r| r.get("pci.bus_id").is_some_and(|b| same_bus(b, &g.pci))) {
                    g.index = num(row.get("index")).map(|v| v as u32);
                    g.name = row.get("name").cloned().unwrap_or(g.name);
                    g.driver_version = row.get("driver_version").cloned();
                    g.memory_mb = num(row.get("memory.total")).map(|v| v as u64);
                    g.usage = Some(Usage {
                        memory_used_mb: num(row.get("memory.used")).unwrap_or(0.0) as u64,
                        gpu: num(row.get("utilization.gpu")).unwrap_or(0.0) as f32,
                        encoder: num(row.get("utilization.encoder")).unwrap_or(0.0) as f32,
                        decoder: num(row.get("utilization.decoder")).unwrap_or(0.0) as f32,
                        temperature: num(row.get("temperature.gpu")).map(|v| v as f32),
                        power: num(row.get("power.draw")).map(|v| v as f32),
                        sessions: num(row.get("encoder.stats.sessionCount")).map(|v| v as u32),
                    });
                }
                let (enc, dec) = nvidia_codecs(&g.name);
                g.api = Some("nvenc");
                g.encode = enc;
                g.decode = dec;
                g.nvenc_limit = Some(nvenc_limit(&g.name, g.driver_version.as_deref()));
                g.ready = true;
            }
            "nvidia" => {
                g.note = Some(match driver.as_deref() {
                    Some("nouveau") => "the open nouveau driver cannot encode: install the NVIDIA driver".into(),
                    _ => "no driver: install the NVIDIA driver".into(),
                });
            }
            "intel" | "amd" => {
                let node = g.render_node.clone().unwrap_or_else(|| "/dev/dri/renderD128".into());
                let vainfo = memo(format!("vainfo {node}"), || output("vainfo", &["--display", "drm", "--device", &node]));
                match (&g.render_node, vainfo) {
                    (None, _) => g.note = Some("no render node: driver missing".into()),
                    (Some(_), None) => g.note = Some("VA-API not ready: install vainfo and the VA-API driver".into()),
                    (Some(_), Some(v)) => {
                        let (enc, dec) = vaapi_codecs(&v);
                        g.driver_version = v.lines().find_map(|l| l.split_once("Driver version:").map(|(_, r)| r.trim().to_string()));
                        g.api = Some("vaapi");
                        g.ready = !enc.is_empty() || !dec.is_empty();
                        g.encode = enc;
                        g.decode = dec;
                    }
                }
                if vendor == "amd" {
                    g.usage = amd_usage(&d);
                    g.memory_mb = read(&d.join("mem_info_vram_total")).parse::<u64>().ok().map(|b| b / 1_048_576);
                }
            }
            _ => {}
        }
        out.push(g);
    }
    out.sort_by(|a, b| a.pci.cmp(&b.pci));
    out
}

/// Une variation lente (simulée) : entre 0 et `scale`, selon l'heure.
fn wobble(scale: f32, seed: u32) -> f32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let x = (t / 6.0 + seed as f64 * 1.7).sin() * 0.6 + (t / 2.3 + seed as f64).sin() * 0.4;
    ((x + 1.0) / 2.0) as f32 * scale
}

/// Des GPU simulés (`STRATA_FAKE_GPU=nvidia,intel,amd`) : leur charge suit le travail que le Core
/// et les plugins leur donnent (un travail de la file : `JOB_LOAD`).
fn fake(list: &str) -> Vec<Gpu> {
    use super::{gpu_queue, gpu_tasks::Work};
    // Le temps réel (tâches du Core, baux temps réel), puis ce que prend la file.
    let busy = |pci: &str, w: Work| (super::gpu_tasks::count(pci, w) + gpu_queue::busy(pci, w).0) as f32;
    let jobs = |pci: &str, w: Work| gpu_queue::busy(pci, w).1 as f32 * gpu_queue::JOB_LOAD;
    list.split(',')
        .map(str::trim)
        .enumerate()
        .filter_map(|(i, kind)| {
            let pci = format!("0000:{:02x}:00.0", 0x65 + i * 0x10);
            let render = Some(format!("/dev/dri/renderD{}", 128 + i));
            let (enc_n, dec_n) = (busy(&pci, Work::Encode), busy(&pci, Work::Decode));
            let (enc_q, dec_q, ren_q) = (jobs(&pci, Work::Encode), jobs(&pci, Work::Decode), jobs(&pci, Work::Render));
            let seed = i as u32 * 5;
            Some(match kind {
                "nvidia" => {
                    let (enc, dec) = nvidia_codecs("NVIDIA RTX 4000 Ada Generation");
                    Gpu {
                        pci,
                        index: Some(i as u32),
                        vendor: "nvidia",
                        name: "NVIDIA RTX 4000 Ada Generation".into(),
                        driver: Some("nvidia".into()),
                        driver_version: Some("550.120".into()),
                        render_node: render,
                        memory_mb: Some(20475),
                        api: Some("nvenc"),
                        encode: enc,
                        decode: dec,
                        nvenc_limit: Some(0),
                        ready: true,
                        note: None,
                        usage: Some(Usage {
                            gpu: (18.0 + 3.0 * (enc_n + dec_n) + ren_q + wobble(8.0, seed + 1)).min(100.0),
                            encoder: (34.0 + 12.0 * enc_n + enc_q + wobble(6.0, seed + 2)).min(100.0),
                            decoder: (12.0 + 8.0 * dec_n + dec_q + wobble(4.0, seed + 3)).min(100.0),
                            memory_used_mb: 3120 + 400 * (enc_n + dec_n) as u64,
                            temperature: Some(54.0 + wobble(2.0, seed + 4)),
                            power: Some(62.0 + wobble(10.0, seed + 5)),
                            sessions: Some(3 + enc_n as u32),
                        }),
                    }
                }
                "nouveau" => Gpu {
                    pci,
                    vendor: "nvidia",
                    name: "NVIDIA RTX A2000".into(),
                    driver: Some("nouveau".into()),
                    render_node: render,
                    note: Some("the open nouveau driver cannot encode: install the NVIDIA driver".into()),
                    ..Gpu::default()
                },
                "intel" => Gpu {
                    pci,
                    vendor: "intel",
                    name: "Intel UHD Graphics 770".into(),
                    driver: Some("i915".into()),
                    driver_version: Some("Intel iHD driver 24.1.0".into()),
                    render_node: render,
                    api: Some("vaapi"),
                    encode: vec!["h264".into(), "hevc".into(), "jpeg".into()],
                    decode: vec!["h264".into(), "hevc".into(), "vp9".into(), "av1".into(), "jpeg".into()],
                    ready: true,
                    usage: Some(Usage {
                        gpu: (5.0 + 4.0 * (enc_n + dec_n) + ren_q + wobble(3.0, seed + 1)).min(100.0),
                        encoder: (15.0 * enc_n + enc_q + wobble(2.0, seed + 2) * enc_n.min(1.0)).min(100.0),
                        decoder: (9.0 + 10.0 * dec_n + dec_q + wobble(3.0, seed + 3)).min(100.0),
                        memory_used_mb: 290 + 120 * (enc_n + dec_n) as u64,
                        ..Usage::default()
                    }),
                    ..Gpu::default()
                },
                "amd" => Gpu {
                    pci,
                    vendor: "amd",
                    name: "AMD Radeon Pro W7600".into(),
                    driver: Some("amdgpu".into()),
                    render_node: render,
                    note: Some("VA-API not ready: install vainfo and the VA-API driver".into()),
                    ..Gpu::default()
                },
                _ => return None,
            })
        })
        .collect()
}

fn fake_list() -> Option<String> {
    std::env::var("STRATA_FAKE_GPU").ok().filter(|v| !v.trim().is_empty())
}

static CACHE: Mutex<Option<(Instant, Vec<Gpu>)>> = Mutex::new(None);

/// Ce qui ne change pas tant que le Core tourne (le nom d'une carte, ce que son pilote VA-API sait
/// faire) : demandé une fois (lspci, vainfo), pas à chaque relevé. Sans réponse (pilote pas encore
/// installé), redemandé au bout d'une minute.
fn memo(key: String, f: impl FnOnce() -> Option<String>) -> Option<String> {
    type Seen = std::collections::HashMap<String, (Instant, Option<String>)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    if let Some((at, v)) = SEEN.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(Default::default).get(&key) {
        if v.is_some() || at.elapsed() < Duration::from_secs(60) {
            return v.clone();
        }
    }
    let v = f();
    SEEN.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(Default::default).insert(key, (Instant::now(), v.clone()));
    v
}

/// Les GPU (relus au plus toutes les 3 s).
pub fn detect() -> Vec<Gpu> {
    if let Some(f) = fake_list() {
        return fake(&f);
    }
    let mut c = CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, v)) = c.as_ref() {
        if at.elapsed() < Duration::from_secs(3) {
            return v.clone();
        }
    }
    let v = scan();
    *c = Some((Instant::now(), v.clone()));
    v
}

/// Un relevé de la charge d'un GPU (l'historique de la page).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    /// ms depuis 1970.
    pub t: u64,
    pub gpu: f32,
    pub encoder: f32,
    pub decoder: f32,
    pub memory_used_mb: u64,
    pub temperature: Option<f32>,
    pub power: Option<f32>,
}

/// Les relevés gardés : 60 s, toutes les 2 s.
pub const HISTORY: usize = 30;
pub const EVERY: Duration = Duration::from_secs(2);

static HISTORIES: Mutex<Option<HashMap<String, VecDeque<Point>>>> = Mutex::new(None);

/// Relit les GPU (sans le cache) et garde un point de chacun. Rend le nombre de GPU.
pub fn sample() -> usize {
    let list = match fake_list() {
        Some(f) => fake(&f),
        None => {
            let v = scan();
            *CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), v.clone()));
            v
        }
    };
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut h = HISTORIES.lock().unwrap_or_else(|p| p.into_inner());
    let h = h.get_or_insert_with(Default::default);
    h.retain(|pci, _| list.iter().any(|g| &g.pci == pci));
    for g in &list {
        let Some(u) = &g.usage else { continue };
        let q = h.entry(g.pci.clone()).or_default();
        if q.len() == HISTORY {
            q.pop_front();
        }
        q.push_back(Point {
            t,
            gpu: u.gpu,
            encoder: u.encoder,
            decoder: u.decoder,
            memory_used_mb: u.memory_used_mb,
            temperature: u.temperature,
            power: u.power,
        });
    }
    list.len()
}

/// Les 60 dernières secondes d'un GPU.
pub fn history(pci: &str) -> Vec<Point> {
    HISTORIES.lock().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|h| h.get(pci)).map(|q| q.iter().cloned().collect()).unwrap_or_default()
}

/// Ce qu'un processus prend d'un GPU.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcUse {
    /// % du GPU, de l'encodeur et du décodeur.
    pub gpu: f32,
    pub encoder: f32,
    pub decoder: f32,
    /// Octets de mémoire du GPU.
    pub memory: u64,
}

impl ProcUse {
    pub fn add(&mut self, b: &ProcUse) {
        self.gpu += b.gpu;
        self.encoder += b.encoder;
        self.decoder += b.decoder;
        self.memory += b.memory;
    }
}

/// Par GPU (son pci), ce que prend chaque processus.
pub type ProcsByGpu = HashMap<String, HashMap<u32, ProcUse>>;

/// `nvidia-smi pmon -c 1 -s um` : une ligne par (GPU, processus), colonnes nommées par la première
/// ligne (`# gpu pid type sm mem enc dec … fb command`) ; `-` : rien. Par numéro de GPU.
pub fn parse_pmon_by_gpu(text: &str) -> HashMap<u32, HashMap<u32, ProcUse>> {
    let mut out: HashMap<u32, HashMap<u32, ProcUse>> = HashMap::new();
    let mut cols: Vec<String> = Vec::new();
    for l in text.lines() {
        if let Some(h) = l.trim_start().strip_prefix('#') {
            if cols.is_empty() {
                cols = h.split_whitespace().map(str::to_lowercase).collect();
            }
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        let get = |name: &str| cols.iter().position(|c| c == name).and_then(|i| f.get(i)).and_then(|v| v.parse::<f64>().ok());
        let Some(pid) = get("pid").map(|p| p as u32) else { continue };
        let gpu = get("gpu").map_or(0, |g| g as u32);
        out.entry(gpu).or_default().entry(pid).or_default().add(&ProcUse {
            gpu: get("sm").unwrap_or(0.0) as f32,
            encoder: get("enc").unwrap_or(0.0) as f32,
            decoder: get("dec").unwrap_or(0.0) as f32,
            memory: (get("fb").unwrap_or(0.0) * 1_048_576.0) as u64,
        });
    }
    out
}

/// Tous les GPU additionnés.
pub fn parse_pmon(text: &str) -> HashMap<u32, ProcUse> {
    sum(parse_pmon_by_gpu(text).into_values())
}

pub fn sum(maps: impl IntoIterator<Item = HashMap<u32, ProcUse>>) -> HashMap<u32, ProcUse> {
    let mut out: HashMap<u32, ProcUse> = HashMap::new();
    for m in maps {
        for (pid, u) in m {
            out.entry(pid).or_default().add(&u);
        }
    }
    out
}

/// Ce que chaque processus prend de chaque GPU NVIDIA (vide sans eux) ; None : pas relevé cette
/// fois (sans NVML, nvidia-smi est espacé). Sans NVML, prend une seconde (nvidia-smi mesure) : à
/// demander hors des requêtes.
fn measure_processes() -> Option<ProcsByGpu> {
    let gpus = detect();
    if fake_list().is_some() {
        // Simulé : les ffmpeg du Core, sur le GPU où le Core les a mis.
        let mut out = ProcsByGpu::new();
        for (i, t) in super::gpu_tasks::tasks().into_iter().enumerate() {
            let Some(g) = gpus.iter().find(|g| g.pci == t.pci && g.vendor == "nvidia") else { continue };
            let enc = t.work == super::gpu_tasks::Work::Encode;
            for pid in t.pids {
                let u = ProcUse {
                    gpu: 2.0 + wobble(3.0, i as u32),
                    encoder: if enc { 10.0 + wobble(10.0, i as u32 + 1) } else { 0.0 },
                    decoder: if enc { 0.0 } else { 6.0 + wobble(6.0, i as u32 + 2) },
                    memory: (200 + 60 * i as u64) * 1_048_576,
                };
                out.entry(g.pci.clone()).or_default().insert(pid, u);
            }
        }
        return Some(out);
    }
    if !gpus.iter().any(|g| g.vendor == "nvidia" && g.usage.is_some()) {
        return Some(Default::default());
    }
    let by_index = match super::nvml::processes() {
        Some(m) => m,
        None => {
            // Sans NVML : nvidia-smi pmon, seulement pour une page qui les montre, espacé.
            static PMON: Mutex<Option<Instant>> = Mutex::new(None);
            let mut last = PMON.lock().unwrap_or_else(|p| p.into_inner());
            if !watched() || last.is_some_and(|t| t.elapsed() < PMON_EVERY) {
                return None;
            }
            *last = Some(Instant::now());
            drop(last);
            output("nvidia-smi", &["pmon", "-c", "1", "-s", "um"]).map(|o| parse_pmon_by_gpu(&o)).unwrap_or_default()
        }
    };
    Some(by_index.into_iter().filter_map(|(i, m)| Some((gpus.iter().find(|g| g.vendor == "nvidia" && g.index == Some(i))?.pci.clone(), m))).collect())
}

static PROCS: Mutex<Option<(Instant, ProcsByGpu)>> = Mutex::new(None);

/// Relève ce que prennent les processus (le fil `gpu-procs`, toutes les 4 s ; sans NVML, plus
/// espacé : le dernier relevé reste).
pub fn watch_processes() {
    if let Some(m) = measure_processes() {
        *PROCS.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), m));
    }
}

/// Le dernier relevé des processus (vieux de plus de 15 s : rien).
pub fn processes() -> ProcsByGpu {
    PROCS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(15))
        .map(|(_, m)| m.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codecs() {
        let v = "vainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 24.1.0\n\
                 VAProfileH264Main               :\tVAEntrypointVLD\n\
                 VAProfileH264Main               :\tVAEntrypointEncSliceLP\n\
                 VAProfileHEVCMain               :\tVAEntrypointVLD\n\
                 VAProfileAV1Profile0            :\tVAEntrypointVLD\n\
                 VAProfileNone                   :\tVAEntrypointVideoProc\n";
        let (enc, dec) = vaapi_codecs(v);
        assert_eq!(enc, ["h264"]);
        assert_eq!(dec, ["h264", "hevc", "av1"]);
        assert!(nvidia_codecs("NVIDIA L4").0.contains(&"av1".to_string()));
        assert!(!nvidia_codecs("Quadro RTX 4000").1.contains(&"av1".to_string()));
        assert!(same_bus("00000000:3B:00.0", "0000:3b:00.0"));
        let pm = parse_pmon(
            "# gpu         pid   type     sm    mem    enc    dec    jpg    ofa     fb   command\n\
             # Idx           #    C/G      %      %      %      %      %      %     MB   name\n\
                 0       4242     C      4      2      -      9      -      -    120   ffmpeg\n\
                 1       4242     C      1      -     30      -      -      -     10   ffmpeg\n\
                 0          -     -      -      -      -      -      -      -      -   -\n",
        );
        assert_eq!(pm.len(), 1);
        assert_eq!(pm[&4242], ProcUse { gpu: 5.0, encoder: 30.0, decoder: 9.0, memory: 130 * 1_048_576 });
        let by = parse_pmon_by_gpu("# gpu pid type sm mem enc dec fb command\n    0 10 C 4 - 20 - 100 ffmpeg\n    1 11 C 1 - - 7 50 ffmpeg\n");
        assert_eq!((by[&0][&10].encoder, by[&1][&11].decoder), (20.0, 7.0));
        let f = fake("nvidia,intel,nouveau");
        assert_eq!(f.len(), 3);
        assert!(f[0].ready && !f[2].ready);
        assert!(f[1].usage.is_some() && f[0].index == Some(0));
        let rows = parse_smi("0, 00000000:3B:00.0, NVIDIA GeForce RTX 4070, 555.42, 12282, 410, 7, 21, 0, 48, 31.5, 2\n", &SMI_FIELDS);
        assert_eq!((rows[0]["index"].as_str(), rows[0]["encoder.stats.sessionCount"].as_str()), ("0", "2"));
        assert_eq!(nvenc_limit("NVIDIA GeForce RTX 4070", Some("555.42")), 8);
        assert_eq!(nvenc_limit("NVIDIA GeForce GTX 1080", Some("470.1")), 3);
        assert_eq!(nvenc_limit("NVIDIA RTX A4000", Some("550.1")), 0);
        assert_eq!(
            smi_error("Failed to initialize NVML: Driver/library version mismatch\nNVML library version: 595.112\n"),
            "NVIDIA driver and libraries of different versions: restart the server"
        );
        assert!(smi_error("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver. Make sure…").contains("cannot reach"));
        assert_eq!(smi_error("\n  Unknown Error\n"), "nvidia-smi: Unknown Error");
        assert_eq!(smi_error(""), "nvidia-smi failed");
    }
}
