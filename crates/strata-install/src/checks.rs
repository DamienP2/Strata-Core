//! Ce que l'installateur regarde avant d'installer : le système (Ubuntu 24.04, processeur, mémoire,
//! disque, internet), le nom du serveur, les cartes Blackmagic et leur pilote, la bibliothèque NDI,
//! le ST 2110 en DPDK (Intel E810), et une installation déjà là.
use std::{
    net::{IpAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use crate::paths;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    /// Possible, mais à savoir.
    Warn,
    /// Bloquant : l'installation s'arrête là.
    Bad,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub label: String,
    pub level: Level,
    pub detail: String,
}

fn check(label: &str, level: Level, detail: impl Into<String>) -> Check {
    Check { label: label.into(), level, detail: detail.into() }
}

/// `/etc/os-release` : (ID, VERSION_ID, PRETTY_NAME).
pub fn os_release(text: &str) -> (String, String, String) {
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(|v| v.trim().trim_matches('"').to_string()).unwrap_or_default();
    (get("ID"), get("VERSION_ID"), get("PRETTY_NAME"))
}

/// `VERSION_ID` vaut 24.04 ou plus (« 24.10 », « 26.04 ») ; faux si illisible.
pub fn at_least_2404(ver: &str) -> bool {
    let mut it = ver.split('.').map(|n| n.parse::<u32>().ok());
    match (it.next().flatten(), it.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= (24, 4),
        _ => false,
    }
}

/// Mémoire totale (Go) d'après `/proc/meminfo`.
pub fn mem_gb(meminfo: &str) -> f64 {
    meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0 / 1024.0)
}

/// Place libre (Go) sur le disque qui porte `path` (ou son premier parent existant).
pub fn free_gb(path: &Path) -> Option<f64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        p = p.parent()?.to_path_buf();
    }
    let c = std::ffi::CString::new(p.as_os_str().to_string_lossy().as_bytes()).ok()?;
    // SAFETY: `st` est rempli par statvfs ; le chemin est une chaîne C valide.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some(st.f_bavail as f64 * st.f_frsize as f64 / 1e9)
}

fn internet() -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).build().into();
    agent.get("https://api.github.com/").header("user-agent", "strata-install").call().map(|_| ()).map_err(|e| e.to_string())
}

/// Le système : ✓, ! ou ✗ pour chaque point. `offline` : une archive du Core est donnée.
pub fn system(offline: bool) -> Vec<Check> {
    let mut out = Vec::new();
    let (id, ver, pretty) = os_release(&std::fs::read_to_string("/etc/os-release").unwrap_or_default());
    out.push(match (id.as_str(), ver.as_str()) {
        ("ubuntu", "24.04") => check("Système", Level::Ok, pretty),
        // Avant 24.04 : des paquets manquent (libelf1t64, libbpf1, polkitd) et le Core, construit
        // sur 24.04, demande la glibc 2.39.
        ("ubuntu", v) if !at_least_2404(v) => {
            check("Système", Level::Bad, format!("{pretty} : trop ancien, Strata demande Ubuntu 24.04 ou plus récent (paquets et glibc 2.39)"))
        }
        ("ubuntu", _) => check("Système", Level::Warn, format!("{pretty} : prévu pour Ubuntu 24.04")),
        _ => check("Système", Level::Bad, format!("{} : Strata s'installe sur Ubuntu 24.04", if pretty.is_empty() { "inconnu".into() } else { pretty })),
    });
    out.push(if std::env::consts::ARCH == "x86_64" {
        check("Processeur", Level::Ok, format!("x86-64, {} cœurs", cores()))
    } else {
        check("Processeur", Level::Bad, format!("{} : x86-64 seulement", std::env::consts::ARCH))
    });
    if cores() < 4 {
        out.last_mut().unwrap().level = Level::Warn;
        out.last_mut().unwrap().detail = format!("{} cœurs : 4 au moins conseillés", cores());
    }
    let vm = virt();
    out.push(cpu_features(&std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default(), vm.as_deref()));
    out.push(st2110(st2110_facts(Path::new("/"), Path::new("/"), vm.is_some()).as_ref()));
    out.push(match Command::new("systemctl").args(["is-active", "--quiet", "systemd-networkd"]).status() {
        Ok(s) if s.success() => check("Réseau", Level::Ok, "systemd-networkd (adresses réglables depuis le cockpit)"),
        _ => check("Réseau", Level::Warn, "systemd-networkd inactif : les adresses IP ne se règlent pas depuis le cockpit"),
    });
    let mem = mem_gb(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default());
    out.push(match mem {
        m if m >= 7.5 => check("Mémoire", Level::Ok, format!("{m:.0} Go")),
        m if m >= 3.5 => check("Mémoire", Level::Warn, format!("{m:.0} Go : 8 Go au moins conseillés")),
        m => check("Mémoire", Level::Bad, format!("{m:.1} Go : 4 Go au moins")),
    });
    out.push(match free_gb(Path::new(paths::DATA)) {
        Some(g) if g >= 20.0 => check("Disque", Level::Ok, format!("{g:.0} Go libres")),
        Some(g) if g >= 5.0 => check("Disque", Level::Warn, format!("{g:.0} Go libres : 20 Go au moins conseillés")),
        Some(g) => check("Disque", Level::Bad, format!("{g:.1} Go libres : 5 Go au moins")),
        None => check("Disque", Level::Warn, "place libre inconnue"),
    });
    out.push(if Path::new("/run/systemd/system").exists() {
        check("systemd", Level::Ok, "présent")
    } else {
        check("systemd", Level::Bad, "absent : le Core est un service systemd")
    });
    out.push(match internet() {
        Ok(()) => check("Internet", Level::Ok, "GitHub joignable"),
        Err(_) if offline => check("Internet", Level::Warn, "pas d'accès : installation depuis l'archive donnée"),
        Err(e) => check("Internet", Level::Bad, format!("GitHub injoignable ({e}) : donnez l'archive du Core (--package)")),
    });
    // SAFETY: geteuid n'a aucune précondition.
    out.push(if unsafe { libc::geteuid() } == 0 { check("Droits", Level::Ok, "root") } else { check("Droits", Level::Bad, "lancez l'installateur avec sudo") });
    out
}

/// La machine virtuelle, s'il y en a une (`systemd-detect-virt` : kvm, vmware, microsoft…).
pub fn virt() -> Option<String> {
    let o = Command::new("systemd-detect-virt").arg("--vm").output().ok()?;
    let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !v.is_empty() && v != "none").then_some(v)
}

/// Les jeux d'instructions : AVX2 (MXL, MTL, conversions d'images) ; dans une machine virtuelle,
/// le type de processeur « host » les donne.
pub fn cpu_features(cpuinfo: &str, virt: Option<&str>) -> Check {
    let flags: Vec<&str> =
        cpuinfo.lines().find_map(|l| l.strip_prefix("flags")).map(|l| l.trim_start_matches([' ', '\t', ':']).split_whitespace().collect()).unwrap_or_default();
    let has = |f: &str| flags.contains(&f);
    let model = cpuinfo.lines().find_map(|l| l.strip_prefix("model name")).map(|l| l.trim_start_matches([' ', '\t', ':']).to_string()).unwrap_or_default();
    let vm = virt.map(|v| format!(" (machine virtuelle {v})")).unwrap_or_default();
    match (has("avx2"), has("avx512f")) {
        (true, true) => check("Instructions", Level::Ok, format!("AVX2, AVX-512{vm}")),
        (true, false) => check("Instructions", Level::Ok, format!("AVX2{vm}")),
        _ if virt.is_some() => check(
            "Instructions",
            Level::Warn,
            format!("pas d'AVX2 ({model}) : réglez le type de processeur de la machine virtuelle sur « host » (ou x86-64-v3), sinon le ST 2110 et les images sont lents"),
        ),
        _ => check("Instructions", Level::Warn, format!("pas d'AVX2 ({model}) : le ST 2110 et les conversions d'images seront lents")),
    }
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// Les adresses IPv4 de la machine (hors boucle locale), via `hostname -I`.
pub fn local_ips() -> Vec<IpAddr> {
    Command::new("hostname")
        .arg("-I")
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .filter(|ip: &IpAddr| ip.is_ipv4() && !ip.is_loopback())
                .collect()
        })
        .unwrap_or_default()
}

/// Ce que donne le nom : à quelles adresses il mène, et si c'est cette machine.
pub fn dns(name: &str) -> Check {
    let ips: Vec<IpAddr> = (name, 80).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect()).unwrap_or_default();
    let mine = local_ips();
    let first = mine.first().map(|i| i.to_string()).unwrap_or_else(|| "<adresse du serveur>".into());
    if ips.is_empty() {
        return check("Nom DNS", Level::Warn, format!("{name} n'est pas résolu : enregistrements à créer : {name} A {first}, *.{name} A {first}"));
    }
    if ips.iter().any(|i| mine.contains(i) || i.is_loopback()) {
        check("Nom DNS", Level::Ok, format!("{name} → {}", ips.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")))
    } else {
        check(
            "Nom DNS",
            Level::Warn,
            format!("{name} mène à {} et pas à ce serveur ({first})", ips.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")),
        )
    }
}

/// Un nom DNS valable : des mots de lettres, chiffres et tirets, séparés par des points.
pub fn valid_dns(name: &str) -> bool {
    let labels: Vec<&str> = name.split('.').collect();
    name.len() <= 200
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

// ---------- Le matériel ----------

/// Les cartes Blackmagic sur le bus PCI (fabricant 0xbdbd).
pub fn blackmagic_cards() -> usize {
    std::fs::read_dir("/sys/bus/pci/devices")
        .map(|d| d.flatten().filter(|e| std::fs::read_to_string(e.path().join("vendor")).is_ok_and(|v| v.trim() == "0xbdbd")).count())
        .unwrap_or(0)
}

/// Les cartes Blackmagic dont le firmware est plus ancien que le pilote : (indice, modèle).
/// Le pilote ne les montre pas tant qu'il n'est pas mis à jour
/// (`BlackmagicFirmwareUpdater update <indice>`, puis le serveur éteint et rallumé).
pub fn blackmagic_firmware() -> Vec<(u32, String)> {
    if !Path::new("/dev/blackmagic").exists() {
        return Vec::new();
    }
    let Ok(out) = Command::new("BlackmagicFirmwareUpdater").arg("status").stdin(std::process::Stdio::null()).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(outdated_firmware).collect()
}

/// Une ligne de `BlackmagicFirmwareUpdater status` dont la carte attend une mise à jour :
/// `0:\t/dev/blackmagic/io0 [DeckLink 8K Pro]\t0x65\tPLEASE_UPDATE`.
pub fn outdated_firmware(line: &str) -> Option<(u32, String)> {
    let (index, rest) = line.trim().split_once(':')?;
    let index = index.trim().parse().ok()?;
    let (_device, rest) = rest.trim().split_once(char::is_whitespace)?;
    let (model, rest) = match rest.trim().strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((m, r)) => (m.trim().to_string(), r),
        None => (format!("carte {index}"), rest),
    };
    let words: Vec<&str> = rest.split_whitespace().collect();
    (words.len() >= 2 && words[words.len() - 1] != "OK").then_some((index, model))
}

/// Le pilote Desktop Video installé : sa version.
pub fn desktop_video() -> Option<String> {
    let out = Command::new("dpkg-query").args(["-W", "-f=${Version}", "desktopvideo"]).output().ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// Une archive Desktop Video déjà copiée sur le serveur (la plus récente).
/// Ce que Blackmagic donne à télécharger, ou ce qui en sort : l'archive (.tar.gz, .tgz, .tar),
/// son dossier déballé, le paquet .deb, un installateur .sh / .run.
pub fn is_desktop_video(name: &str, dir: bool) -> bool {
    let n = name.to_lowercase().replace(['-', ' '], "_");
    if !(n.contains("desktop_video") || n.contains("desktopvideo")) || n.contains("uninstall") || n.contains("gui") {
        return false;
    }
    dir || [".tar.gz", ".tgz", ".tar", ".deb", ".sh", ".run"].iter().any(|x| n.ends_with(x))
}

/// Un fichier que root peut lancer ou installer : à root ou à l'administrateur qui a lancé
/// l'installateur (`sudo`), et que personne d'autre ne peut modifier (ni lui, ni son dossier).
/// Un fichier déposé par un autre compte (une appli, un utilisateur, dans /tmp) est ignoré.
pub fn trusted(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = std::env::var("SUDO_UID").ok().and_then(|u| u.parse::<u32>().ok());
    let ok = |m: &std::fs::Metadata| (m.uid() == 0 || Some(m.uid()) == me) && m.mode() & 0o022 == 0;
    let Ok(m) = std::fs::symlink_metadata(p) else { return false };
    if m.file_type().is_symlink() || !ok(&m) {
        return false;
    }
    // Son dossier : pas modifiable par d'autres, sauf collant (/tmp) — le fichier y reste alors à
    // son propriétaire.
    match p.parent().and_then(|d| std::fs::metadata(d).ok()) {
        Some(d) => d.mode() & 0o1000 != 0 || ok(&d),
        None => false,
    }
}

pub fn find_desktop_video() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![std::env::current_dir().unwrap_or_default(), "/root".into(), "/tmp".into()];
    if let Ok(home) = std::fs::read_dir("/home") {
        dirs.extend(home.flatten().map(|e| e.path()));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for d in dirs {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            // Un fichier encore en train d'arriver (copie pas finie) attend : rien n'y a été écrit
            // depuis 5 s.
            let settled =
                e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|d| d > std::time::Duration::from_secs(5));
            if is_desktop_video(&e.file_name().to_string_lossy(), e.path().is_dir()) && (settled || e.path().is_dir()) && trusted(&e.path()) {
                found.push(e.path());
            }
        }
    }
    found.sort_by_key(|p| p.file_name().map(|n| n.to_os_string()));
    found.pop()
}

/// Les GPU sur le bus PCI : (fabricant `nvidia` / `intel` / `amd`, pilote du noyau en place).
pub fn gpus() -> Vec<(&'static str, Option<String>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/sys/bus/pci/devices").into_iter().flatten().flatten() {
        let d = e.path();
        if !std::fs::read_to_string(d.join("class")).is_ok_and(|c| c.trim().starts_with("0x03")) {
            continue;
        }
        let vendor = match std::fs::read_to_string(d.join("vendor")).unwrap_or_default().trim() {
            "0x10de" => "nvidia",
            "0x8086" => "intel",
            "0x1002" => "amd",
            _ => continue,
        };
        let driver = std::fs::read_link(d.join("driver")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()));
        out.push((vendor, driver));
    }
    out
}

/// Ce qu'il faut pour que les GPU encodent : (pilote NVIDIA à installer, paquets VA-API).
pub fn gpu_needs(gpus: &[(&'static str, Option<String>)]) -> (bool, Vec<String>) {
    let nvidia = gpus.iter().any(|(v, d)| *v == "nvidia" && d.as_deref() != Some("nvidia"));
    let mut pkgs: Vec<String> = Vec::new();
    if gpus.iter().any(|(v, _)| *v == "intel") {
        pkgs.extend(["intel-media-va-driver-non-free", "vainfo"].map(String::from));
    }
    if gpus.iter().any(|(v, _)| *v == "amd") {
        pkgs.extend(["mesa-va-drivers", "vainfo"].map(String::from));
    }
    pkgs.dedup();
    if !pkgs.is_empty() && Command::new("vainfo").arg("--version").output().is_ok_and(|o| o.status.success()) {
        pkgs.clear();
    }
    (nvidia, pkgs)
}

/// Secure Boot actif : un module ajouté (Blackmagic, NVIDIA) doit être signé par une clé enrôlée.
pub fn secure_boot() -> bool {
    Command::new("mokutil").arg("--sb-state").output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("SecureBoot enabled"))
}

/// Le SDK NDI copié à la main (serveur sans internet) : `Install_NDI_SDK_v6_Linux.tar.gz`, ou le
/// `.sh` qu'il contient, dans le dossier personnel, /root ou /tmp.
pub fn find_ndi_sdk() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![std::env::current_dir().unwrap_or_default(), "/root".into(), "/tmp".into()];
    if let Ok(home) = std::fs::read_dir("/home") {
        dirs.extend(home.flatten().map(|e| e.path()));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for d in dirs {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            let settled =
                e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|d| d > std::time::Duration::from_secs(5));
            if n.starts_with("install_ndi_sdk") && n.contains("linux") && (n.ends_with(".tar.gz") || n.ends_with(".sh")) && settled && trusted(&e.path()) {
                found.push(e.path());
            }
        }
    }
    found.sort_by_key(|p| p.file_name().map(|n| n.to_os_string()));
    found.pop()
}

/// La bibliothèque NDI installée.
pub fn ndi() -> Option<PathBuf> {
    ["/usr/local/lib/libndi.so", "/usr/lib/libndi.so", "/usr/lib/x86_64-linux-gnu/libndi.so"].iter().map(PathBuf::from).find(|p| p.exists())
}

// ---------- ST 2110 en DPDK (Intel E810) ----------

pub const DDP: &str = "/lib/firmware/intel/ice/ddp";
pub const DDP_UPDATES: &str = "/lib/firmware/updates/intel/ice/ddp";
pub const GRUB: &str = "/etc/default/grub";

fn hex(p: &Path) -> Option<u32> {
    u32::from_str_radix(std::fs::read_to_string(p).ok()?.trim().trim_start_matches("0x"), 16).ok()
}

/// Une Intel E8xx (pilote ice) : identifiants PCI des E810, E822/E823 et E830.
pub fn is_e8xx(vendor: u32, device: u32) -> bool {
    vendor == 0x8086 && matches!(device, 0x1591..=0x159b | 0x124c..=0x124f | 0x151d | 0x188a..=0x1899 | 0x579c..=0x579f)
}

/// Une fonction virtuelle de E810 (SR-IOV, pilote iavf : « Adaptive Virtual Function »).
pub fn is_e810_vf(vendor: u32, device: u32) -> bool {
    vendor == 0x8086 && device == 0x1889
}

/// Les VF de E810 sur le bus PCI (dans une VM : celles que l'hôte lui a passées).
pub fn e810_vfs(sys: &Path) -> usize {
    std::fs::read_dir(sys.join("sys/bus/pci/devices"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let d = e.path();
            hex(&d.join("vendor")).zip(hex(&d.join("device"))).is_some_and(|(v, d)| is_e810_vf(v, d))
        })
        .count()
}

/// L'horloge de l'hôte (`ptp_kvm`) : `/dev/ptp_kvm`, ou une horloge PTP « KVM virtual PTP ».
pub fn ptp_kvm(sys: &Path) -> bool {
    sys.join("dev/ptp_kvm").exists()
        || std::fs::read_dir(sys.join("sys/class/ptp"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| std::fs::read_to_string(e.path().join("clock_name")).is_ok_and(|n| n.trim() == "KVM virtual PTP"))
}

/// Les ports Intel E8xx sur le bus PCI (une fonction par port) : leurs identifiants de carte.
pub fn e8xx_ports(sys: &Path) -> Vec<u32> {
    let mut v: Vec<(String, u32)> = std::fs::read_dir(sys.join("sys/bus/pci/devices"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let d = e.path();
            let device = hex(&d.join("device"))?;
            is_e8xx(hex(&d.join("vendor"))?, device).then(|| (e.file_name().to_string_lossy().into_owned(), device))
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, d)| d).collect()
}

/// Le paquet DDP de la carte, que le pilote DPDK veut tel quel (`ice.pkg`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ddp {
    Ready,
    /// Seulement compressé (Ubuntu) : (fichier, outil qui le décompresse).
    Packed(String, &'static str),
    Missing,
}

pub fn ddp(root: &Path) -> Ddp {
    if [DDP_UPDATES, DDP].iter().any(|d| std::fs::metadata(paths::under(root, &format!("{d}/ice.pkg"))).is_ok_and(|m| m.len() > 0)) {
        return Ddp::Ready;
    }
    for (ext, tool) in [("zst", "zstd"), ("xz", "xz")] {
        for d in [DDP_UPDATES, DDP] {
            let f = format!("{d}/ice.pkg.{ext}");
            if paths::under(root, &f).exists() {
                return Ddp::Packed(f, tool);
            }
        }
    }
    Ddp::Missing
}

/// Ce qu'on sait du serveur pour le ST 2110 en DPDK (`sys` : où lire /sys et /proc ; `root` :
/// /etc et /lib).
#[derive(Clone, Debug)]
pub struct St2110 {
    /// Les ports de la carte (PF, pilote ice).
    pub devices: Vec<u32>,
    /// Les VF de E810 (SR-IOV, pilote iavf) : pas de paquet DDP.
    pub vfs: usize,
    pub vm: bool,
    /// L'horloge de l'hôte (ptp_kvm) : le PTP tenu par l'hôte.
    pub ptp_kvm: bool,
    /// Un IOMMU décrit au système (ACPI : DMAR, IVRS, VIOT) : dans une VM, le vIOMMU.
    pub viommu: bool,
    pub groups: usize,
    pub cmdline: String,
    /// GRUB_CMDLINE_LINUX et GRUB_CMDLINE_LINUX_DEFAULT (rien sans /etc/default/grub).
    pub grub: Option<String>,
    pub ddp: Ddp,
    pub balloon: bool,
}

/// Rien sans carte Intel E8xx (ni VF de E810).
pub fn st2110_facts(sys: &Path, root: &Path, vm: bool) -> Option<St2110> {
    let devices = e8xx_ports(sys);
    let vfs = e810_vfs(sys);
    if devices.is_empty() && vfs == 0 {
        return None;
    }
    let count = |d: &str| std::fs::read_dir(sys.join(d)).map_or(0, |d| d.count());
    Some(St2110 {
        devices,
        vfs,
        vm,
        ptp_kvm: ptp_kvm(sys),
        viommu: ["DMAR", "IVRS", "VIOT"].iter().any(|t| sys.join("sys/firmware/acpi/tables").join(t).exists()) || count("sys/kernel/iommu_groups") > 0,
        groups: count("sys/kernel/iommu_groups"),
        cmdline: std::fs::read_to_string(sys.join("proc/cmdline")).unwrap_or_default(),
        grub: std::fs::read_to_string(paths::under(root, GRUB)).ok().map(|t| grub_args(&t)),
        ddp: ddp(root),
        // Le ballon de mémoire virtio (périphérique 5).
        balloon: std::fs::read_dir(sys.join("sys/bus/virtio/devices")).into_iter().flatten().flatten().any(|e| hex(&e.path().join("device")) == Some(5)),
    })
}

/// La ligne de démarrage voulue pour le DPDK : (à mettre, à retirer). Serveur physique :
/// intel_iommu=on iommu=pt. VM avec vIOMMU : intel_iommu=on sans iommu=pt (avec, le pilote ice ne
/// démarre pas). VM sans vIOMMU : rien, le DPDK y est impossible.
pub fn iommu_args(vm: bool, viommu: bool) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match (vm, viommu) {
        (false, _) => Some((&["intel_iommu=on", "iommu=pt"], &[])),
        (true, true) => Some((&["intel_iommu=on"], &["iommu=pt"])),
        (true, false) => None,
    }
}

fn arg_key(t: &str) -> &str {
    t.split_once('=').map_or(t, |(k, _)| k)
}

/// Un argument à retirer : dans `remove`, ou une autre valeur d'une option de `add`
/// (intel_iommu=off).
pub fn unwanted(t: &str, add: &[&str], remove: &[&str]) -> bool {
    remove.contains(&t) || add.iter().any(|a| *a != t && arg_key(a) == arg_key(t))
}

/// Ce qui manque et ce qui est en trop dans une ligne de démarrage.
pub fn cmdline_diff(cmdline: &str, add: &[&str], remove: &[&str]) -> (Vec<String>, Vec<String>) {
    let have: Vec<&str> = cmdline.split_whitespace().collect();
    (
        add.iter().filter(|a| !have.contains(a)).map(|a| a.to_string()).collect(),
        have.iter().filter(|t| unwanted(t, add, remove)).map(|t| t.to_string()).collect(),
    )
}

/// Une ligne `GRUB_CMDLINE_LINUX[_DEFAULT]=…` hors commentaire : (retrait, variable, guillemet,
/// valeur).
pub fn grub_assign(line: &str) -> Option<(&str, &str, &str, &str)> {
    let t = line.trim_start();
    let indent = &line[..line.len() - t.len()];
    let (var, rest) = t.split_once('=')?;
    if var != "GRUB_CMDLINE_LINUX" && var != "GRUB_CMDLINE_LINUX_DEFAULT" {
        return None;
    }
    let rest = rest.trim_end();
    for q in ["\"", "'"] {
        if rest.len() >= 2 && rest.starts_with(q) && rest.ends_with(q) {
            return Some((indent, var, q, &rest[1..rest.len() - 1]));
        }
    }
    Some((indent, var, "", rest))
}

/// Les arguments du noyau donnés par GRUB (les deux variables).
pub fn grub_args(text: &str) -> String {
    text.lines().filter_map(grub_assign).map(|(_, _, _, v)| v).collect::<Vec<_>>().join(" ")
}

/// Ce que changerait « Préparer le DPDK » sur la ligne de démarrage qui tourne. Dans une VM dont
/// l'IOMMU marche déjà, intel_iommu=on est écrit mais ne demande pas de redémarrer.
pub fn iommu_pending(f: &St2110) -> Option<(Vec<String>, Vec<String>)> {
    let (add, remove) = iommu_args(f.vm, f.viommu)?;
    let (mut a, r) = cmdline_diff(&f.cmdline, add, remove);
    if f.vm && f.groups > 0 {
        a.clear();
    }
    Some((a, r))
}

/// IOMMU déjà réglé dans GRUB, pas encore au démarrage : redémarrer.
pub fn reboot_needed(f: &St2110) -> bool {
    let Some((add, remove)) = iommu_args(f.vm, f.viommu) else { return false };
    let pending = iommu_pending(f).is_some_and(|(a, r)| !a.is_empty() || !r.is_empty());
    pending && f.grub.as_deref().is_some_and(|g| cmdline_diff(g, add, remove) == (Vec::new(), Vec::new()))
}

/// « Préparer le DPDK » changerait quelque chose (ligne de démarrage, paquet DDP).
pub fn st2110_to_prepare(f: &St2110) -> bool {
    let grub =
        iommu_args(f.vm, f.viommu).is_some_and(|(add, remove)| f.grub.as_deref().is_some_and(|g| cmdline_diff(g, add, remove) != (Vec::new(), Vec::new())));
    grub || (!f.devices.is_empty() && matches!(f.ddp, Ddp::Packed(..)))
}

/// L'état, point par point.
pub fn st2110_items(f: &St2110) -> Vec<(Level, String)> {
    let mut v = Vec::new();
    let ports = |n: usize| format!("{n} port{}", if n > 1 { "s" } else { "" });
    if !f.devices.is_empty() {
        let model = if f.devices.iter().all(|d| (0x1591..=0x159b).contains(d)) { "Intel E810" } else { "Intel E8xx" };
        v.push((Level::Ok, format!("{model}, {}", ports(f.devices.len()))));
    }
    if f.vfs > 0 {
        v.push((Level::Ok, format!("Intel E810 (VF), {}", ports(f.vfs))));
    }
    match iommu_pending(f) {
        None => v.push((Level::Warn, "pas de vIOMMU : DPDK impossible (Proxmox : Machine › vIOMMU Intel)".into())),
        Some((a, r)) if a.is_empty() && r.is_empty() => v.push(match f.groups {
            0 if f.vm => (Level::Warn, "IOMMU inactif".into()),
            0 => (Level::Warn, "IOMMU inactif : VT-d à activer dans le BIOS".into()),
            g => (Level::Ok, format!("IOMMU actif ({g} groupe{})", if g > 1 { "s" } else { "" })),
        }),
        Some(_) if reboot_needed(f) => v.push((Level::Warn, "IOMMU réglé : redémarrage en attente".into())),
        Some((a, r)) => {
            if !a.is_empty() {
                v.push((Level::Warn, format!("{} absent", a.join(" "))));
            }
            if !r.is_empty() {
                v.push((Level::Warn, format!("{} en trop", r.join(" "))));
            }
        }
    }
    // Une VF (iavf) n'a pas besoin du paquet DDP.
    if !f.devices.is_empty() {
        v.push(match &f.ddp {
            Ddp::Ready => (Level::Ok, "paquet DDP en place".into()),
            Ddp::Packed(..) => (Level::Warn, "paquet DDP compressé".into()),
            Ddp::Missing => (Level::Warn, "paquet DDP absent (linux-firmware)".into()),
        });
    }
    // Une VF ne tient pas le PTP : l'hôte le tient, lu par ptp_kvm.
    if f.vm {
        v.push(if f.ptp_kvm { (Level::Ok, "ptp_kvm présent".into()) } else { (if f.vfs > 0 { Level::Warn } else { Level::Ok }, "ptp_kvm absent".into()) });
    }
    if f.vm && f.balloon {
        v.push((Level::Warn, "ballooning à désactiver".into()));
    }
    v
}

/// La ligne « ST 2110 » des vérifications : jamais bloquante (le DPDK est un choix).
pub fn st2110(f: Option<&St2110>) -> Check {
    let Some(f) = f else { return check("ST 2110", Level::Ok, "pas de carte Intel E810 : sans DPDK") };
    let items = st2110_items(f);
    let level = if items.iter().any(|(l, _)| *l != Level::Ok) { Level::Warn } else { Level::Ok };
    check("ST 2110", level, items.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join(" ; "))
}

/// La version du Core installé (`strata-core 0.3.0`), s'il l'est.
pub fn installed_core(root: &Path) -> Option<String> {
    // Une installation interrompue avant les réglages (pas de config.json) est reprise du début.
    if !paths::under(root, paths::DATA).join("config.json").exists() {
        return None;
    }
    let bin = paths::under(root, paths::BIN);
    // Le programme est au compte du service : root ne le lance pas lui-même.
    let out = if root == Path::new("/") && unsafe { libc::geteuid() } == 0 {
        Command::new("runuser").args(["-u", paths::USER, "--"]).arg(&bin).arg("--version").output().ok()?
    } else {
        Command::new(&bin).arg("--version").output().ok()?
    };
    let v = String::from_utf8_lossy(&out.stdout).split_whitespace().last().unwrap_or_default().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// Un dossier temporaire à soi : nom imprévisible, créé neuf (pas un dossier posé d'avance par un
/// autre compte), 0700.
pub fn private_tmp(prefix: &str) -> Result<PathBuf, String> {
    private_dir(&std::env::temp_dir(), prefix)
}

/// Le même, dans `parent` (un dossier à root : /tmp peut être monté noexec).
pub fn private_dir(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    use std::io::Read;
    use std::os::unix::fs::DirBuilderExt;
    let mut r = [0u8; 8];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut r)).map_err(|e| e.to_string())?;
    let dir = parent.join(format!("{prefix}-{}", r.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Un faux serveur pour les essais : /sys, /proc et /etc sous un dossier.
#[cfg(test)]
pub fn fake_server(name: &str, e810: bool, vm_viommu: Option<bool>, cmdline: &str, grub: Option<&str>) -> PathBuf {
    let root = std::env::temp_dir().join(format!("strata-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let put = |p: &str, v: &str| {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, v).unwrap();
    };
    if e810 {
        for f in ["0000:01:00.0", "0000:01:00.1"] {
            put(&format!("sys/bus/pci/devices/{f}/vendor"), "0x8086\n");
            put(&format!("sys/bus/pci/devices/{f}/device"), "0x159b\n");
        }
    }
    put("sys/bus/pci/devices/0000:00:1f.0/vendor", "0x8086\n");
    put("sys/bus/pci/devices/0000:00:1f.0/device", "0x2918\n");
    put("proc/cmdline", cmdline);
    std::fs::create_dir_all(root.join("sys/kernel/iommu_groups")).unwrap();
    match vm_viommu {
        None | Some(true) => put("sys/firmware/acpi/tables/DMAR", "x"),
        Some(false) => put("sys/bus/virtio/devices/virtio0/device", "0x0005\n"),
    }
    if cmdline.contains("intel_iommu=on") && vm_viommu != Some(false) {
        std::fs::create_dir_all(root.join("sys/kernel/iommu_groups/0")).unwrap();
    }
    if let Some(g) = grub {
        put("etc/default/grub", g);
    }
    put("lib/firmware/intel/ice/ddp/ice.pkg.zst", "zst");
    root
}

#[cfg(test)]
mod tests {
    #[test]
    fn st2110_line() {
        use super::*;
        // Pas de carte : une ligne neutre.
        let none = fake_server("st-none", false, None, "", None);
        assert!(st2110_facts(&none, &none, false).is_none());
        assert_eq!(st2110(None).level, Level::Ok);

        // Serveur physique, rien de réglé.
        let bare = fake_server("st-bare", true, None, "BOOT_IMAGE=/vmlinuz ro quiet", Some("GRUB_CMDLINE_LINUX=\"\"\n"));
        let f = st2110_facts(&bare, &bare, false).unwrap();
        assert_eq!((f.devices.len(), f.viommu, f.groups), (2, true, 0));
        assert_eq!(f.ddp, Ddp::Packed("/lib/firmware/intel/ice/ddp/ice.pkg.zst".into(), "zstd"));
        let c = st2110(Some(&f));
        assert_eq!(c.level, Level::Warn);
        assert!(c.detail.starts_with("Intel E810, 2 ports ; intel_iommu=on iommu=pt absent ; paquet DDP compressé"), "{}", c.detail);
        assert!(st2110_to_prepare(&f) && !reboot_needed(&f));

        // Serveur physique réglé, DDP en place.
        let ok = fake_server("st-ok", true, None, "ro intel_iommu=on iommu=pt", Some("GRUB_CMDLINE_LINUX=\"intel_iommu=on iommu=pt\"\n"));
        std::fs::write(ok.join("lib/firmware/intel/ice/ddp/ice.pkg"), "pkg").unwrap();
        let f = st2110_facts(&ok, &ok, false).unwrap();
        let c = st2110(Some(&f));
        assert_eq!((c.level, c.detail.as_str()), (Level::Ok, "Intel E810, 2 ports ; IOMMU actif (1 groupe) ; paquet DDP en place"));
        assert!(!st2110_to_prepare(&f));

        // GRUB réglé, pas encore redémarré.
        let wait = fake_server("st-wait", true, None, "ro", Some("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet intel_iommu=on\"\nGRUB_CMDLINE_LINUX=\"iommu=pt\"\n"));
        let f = st2110_facts(&wait, &wait, false).unwrap();
        assert!(reboot_needed(&f));
        assert!(st2110(Some(&f)).detail.contains("redémarrage en attente"));

        // VM avec vIOMMU et iommu=pt : le pilote ice ne démarre pas.
        let vm = fake_server("st-vm", true, Some(true), "ro intel_iommu=on iommu=pt", Some("GRUB_CMDLINE_LINUX=\"intel_iommu=on iommu=pt\"\n"));
        let f = st2110_facts(&vm, &vm, true).unwrap();
        let c = st2110(Some(&f));
        assert!(c.detail.contains("iommu=pt en trop") && !c.detail.contains("intel_iommu=on absent"), "{}", c.detail);
        assert!(st2110_to_prepare(&f));

        // VM sans vIOMMU, avec le ballon de mémoire.
        let novi = fake_server("st-novi", true, Some(false), "ro", None);
        let f = st2110_facts(&novi, &novi, true).unwrap();
        assert!(!f.viommu && f.balloon && iommu_args(f.vm, f.viommu).is_none());
        let c = st2110(Some(&f));
        assert_eq!(c.level, Level::Warn);
        assert!(c.detail.contains("pas de vIOMMU") && c.detail.contains("ballooning à désactiver"), "{}", c.detail);
        for d in [none, bare, ok, wait, vm, novi] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn st2110_line_with_an_e810_vf() {
        use super::*;
        // Une VM avec une VF de E810 (SR-IOV) : pas de paquet DDP demandé, ptp_kvm dit.
        let vm = fake_server("st-vf", false, Some(true), "ro intel_iommu=on", Some("GRUB_CMDLINE_LINUX=\"intel_iommu=on\"\n"));
        let dev = vm.join("sys/bus/pci/devices/0000:06:10.0");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("vendor"), "0x8086\n").unwrap();
        std::fs::write(dev.join("device"), "0x1889\n").unwrap();
        let f = st2110_facts(&vm, &vm, true).unwrap();
        assert_eq!((f.devices.len(), f.vfs, f.ptp_kvm), (0, 1, false));
        let c = st2110(Some(&f));
        assert_eq!(c.level, Level::Warn);
        assert_eq!(c.detail, "Intel E810 (VF), 1 port ; IOMMU actif (1 groupe) ; ptp_kvm absent");
        // Le paquet DDP compressé ne compte pas pour une VF.
        assert!(!st2110_to_prepare(&f));
        // ptp_kvm chargé : son horloge.
        std::fs::create_dir_all(vm.join("sys/class/ptp/ptp0")).unwrap();
        std::fs::write(vm.join("sys/class/ptp/ptp0/clock_name"), "KVM virtual PTP\n").unwrap();
        let c = st2110(Some(&st2110_facts(&vm, &vm, true).unwrap()));
        assert_eq!((c.level, c.detail.as_str()), (Level::Ok, "Intel E810 (VF), 1 port ; IOMMU actif (1 groupe) ; ptp_kvm présent"));
        let _ = std::fs::remove_dir_all(vm);
    }

    #[test]
    fn firmware_to_update() {
        assert_eq!(outdated_firmware("0:\t/dev/blackmagic/io0 [DeckLink 8K Pro]\t0x65\tPLEASE_UPDATE"), Some((0, "DeckLink 8K Pro".into())));
        assert_eq!(outdated_firmware("1: /dev/blackmagic/io1 [DeckLink Duo 2] 0x0b OK"), None);
        assert_eq!(outdated_firmware("2: /dev/blackmagic/io2 [DeckLink Duo 2] 0x0b"), None);
        assert_eq!(outdated_firmware("No Blackmagic Design devices were found."), None);
    }

    #[test]
    fn cpu_features_in_a_vm() {
        let qemu = "model name\t: QEMU Virtual CPU version 2.5+\nflags\t\t: fpu sse sse2 sse4_1 sse4_2\n";
        let c = super::cpu_features(qemu, Some("kvm"));
        assert_eq!(c.level, super::Level::Warn);
        assert!(c.detail.contains("host"), "{}", c.detail);
        let host = "model name\t: Intel(R) Core(TM) i9-9900X\nflags\t\t: sse4_2 avx2 avx512f avx512bw\n";
        assert_eq!(super::cpu_features(host, Some("kvm")).level, super::Level::Ok);
    }

    use super::*;

    #[test]
    fn recognises_the_blackmagic_download() {
        assert!(is_desktop_video("Blackmagic_Desktop_Video_Linux_15.0.tar.gz", false));
        assert!(is_desktop_video("Blackmagic_Desktop_Video_Linux_15.0", true));
        assert!(is_desktop_video("desktopvideo_14.4.1a4_amd64.deb", false));
        assert!(is_desktop_video("Blackmagic Desktop Video Linux 15.0.sh", false));
        assert!(!is_desktop_video("desktopvideo-gui_14.4_amd64.deb", false));
        assert!(!is_desktop_video("Blackmagic_Desktop_Video_Linux_15.0.zip", false));
        assert!(!is_desktop_video("notes.txt", false));
    }

    #[test]
    fn reads_the_system() {
        let (id, v, p) = os_release("NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nID=ubuntu\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n");
        assert_eq!((id.as_str(), v.as_str(), p.as_str()), ("ubuntu", "24.04", "Ubuntu 24.04.1 LTS"));
        assert!(at_least_2404("24.04") && at_least_2404("24.10") && at_least_2404("26.04"));
        assert!(!at_least_2404("22.04") && !at_least_2404("23.10") && !at_least_2404("") && !at_least_2404("noble"));
        assert!((mem_gb("MemTotal:       16303860 kB\nMemFree: 1 kB\n") - 15.55).abs() < 0.01);
        assert!(free_gb(Path::new("/tmp/does/not/exist")).is_some());
        assert!(valid_dns("strata01.regie.fr") && !valid_dns("strata01") && !valid_dns("Strata.fr") && !valid_dns("a..b"));
    }
}
