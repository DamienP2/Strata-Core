//! Les mises à jour du système qui demandent un redémarrage : le pilote NVIDIA et le noyau
//! (Réglages › Mises à jour › Système). L'installateur les exclut des mises à jour automatiques
//! d'Ubuntu : un pilote mis à jour sans redémarrage ne correspond plus au module chargé, et le GPU
//! (NVENC, NVDEC, CUDA) ne marche plus jusqu'au redémarrage.
//!
//! Sans droits, le Core regarde : les paquets NVIDIA et du noyau en attente (`apt list
//! --upgradable`, sur les listes que rafraîchit le minuteur apt-daily d'Ubuntu), ceux retenus
//! (`apt-mark showhold`), le redémarrage demandé (`/var/run/reboot-required` et `.pkgs`), et le
//! module NVIDIA chargé qui ne correspond plus aux bibliothèques installées. Un redémarrage
//! nécessaire est une alerte (`alerts.rs`), dite une fois tant qu'il attend.
//!
//! Appliquer demande les droits root : le Core écrit sa demande (`refresh`, `upgrade` ou `reboot`,
//! rien d'autre) dans `/etc/strata/sysupdate.json` et démarre `strata-sysupdate.service`
//! (autorisé par polkit) ; ce service, en root, lance `strata-core sysupdate-setup`, qui choisit
//! lui-même les paquets (pilote, modules du noyau et noyau, ensemble, même retenus, puis retenus de
//! nouveau), vérifie que le pilote a son module pour le noyau qui démarrera, et redémarre. Son bilan
//! et son journal restent dans `/var/log` (gardés au redémarrage).
//!
//! Le même service repose les fichiers du système d'une nouvelle version du Core (`system-files`,
//! voir `sysfiles.rs`).
use axum::{
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    state::{AppState, Shared},
};

pub const UNIT_NAME: &str = "strata-sysupdate.service";
const UNIT_PATH: &str = "/etc/systemd/system/strata-sysupdate.service";
/// La demande du Core (/etc/strata est au compte du service).
const REQUEST: &str = "/etc/strata/sysupdate.json";
/// Le bilan et le journal de la dernière opération : écrits par root, lisibles par tous, gardés
/// au redémarrage.
const OUTCOME: &str = "/var/log/strata-sysupdate.json";
const LOG: &str = "/var/log/strata-sysupdate.log";

/// Le service `strata-sysupdate` (posé par l'installateur), lancé à la demande.
pub const UNIT: &str = "[Unit]\n\
Description=Strata: updates the NVIDIA driver and the kernel together, then restarts the server; or sets up the system files of the Core\n\
After=network-online.target\n\
\n\
[Service]\n\
Type=oneshot\n\
Environment=DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=l LC_ALL=C\n\
TimeoutStartSec=2h\n\
ExecStart=/usr/lib/strata/strata-media-setup sysupdate-setup\n";

/// apt-get attend jusqu'à 10 minutes qu'un autre apt ait fini.
const APT_LOCK: [&str; 2] = ["-o", "DPkg::Lock::Timeout=600"];

// ---------- Ce qui est vu ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Nvidia,
    Kernel,
}

/// Un paquet NVIDIA ou du noyau (« linux-… ») : comme les exclut l'installateur.
pub fn kind_of(name: &str) -> Option<Kind> {
    if name.contains("nvidia") {
        Some(Kind::Nvidia)
    } else if name.starts_with("linux-") {
        Some(Kind::Kernel)
    } else {
        None
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pkg {
    pub name: String,
    pub kind: Kind,
    pub from: String,
    pub to: String,
    pub held: bool,
}

/// `apt list --upgradable` : (nom, nouvelle version, version installée). La forme ne dépend pas
/// de la langue (« [upgradable from: X] » est traduit, X en dernier).
pub fn parse_upgradable(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once('/')?;
            let mut w = rest.split_whitespace();
            let to = w.nth(1)?.to_string();
            let from = l.rsplit_once('[').and_then(|(_, r)| r.trim_end().trim_end_matches(']').split_whitespace().last()).unwrap_or("").to_string();
            (!name.is_empty() && !name.contains(' ')).then(|| (name.to_string(), to, from))
        })
        .collect()
}

/// Les paquets NVIDIA et du noyau en attente, avec ceux retenus.
pub fn pending(upgradable: &str, held: &str) -> Vec<Pkg> {
    let held: Vec<&str> = held.split_whitespace().collect();
    let mut v: Vec<Pkg> = parse_upgradable(upgradable)
        .into_iter()
        .filter_map(|(name, to, from)| {
            let kind = kind_of(&name)?;
            Some(Pkg { held: held.contains(&name.as_str()), name, kind, from, to })
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Ressemble à une version du pilote (« 580.95.05 »).
fn is_version(w: &str) -> bool {
    w.contains('.') && w.chars().all(|c| c.is_ascii_digit() || c == '.') && w.starts_with(|c: char| c.is_ascii_digit())
}

/// La version du module NVIDIA chargé (`/proc/driver/nvidia/version`).
pub fn module_version(text: &str) -> Option<String> {
    let line = text.lines().find(|l| l.contains("NVRM"))?;
    line.split_whitespace().find(|w| is_version(w)).map(String::from)
}

/// Compare deux versions chiffre par chiffre (« 580.105.08 » > « 580.95.05 »).
fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse().unwrap_or(0)).collect()
}

/// La version des bibliothèques NVIDIA installées : `libnvidia-ml.so.<version>` (celle qui dit
/// « Driver/library version mismatch »), sinon `libcuda.so.<version>`.
pub fn library_version(dirs: &[PathBuf]) -> Option<String> {
    for lib in ["libnvidia-ml.so.", "libcuda.so."] {
        let mut found: Vec<String> = dirs
            .iter()
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_prefix(lib)).filter(|v| is_version(v)).map(String::from))
            .collect();
        found.sort_by_key(|v| version_key(v));
        if let Some(v) = found.pop() {
            return Some(v);
        }
    }
    None
}

/// Une carte NVIDIA (fabricant 0x10de, classe « affichage » 0x03…) parmi les appareils PCI.
pub fn gpu_present(sys_pci: &Path) -> bool {
    std::fs::read_dir(sys_pci).into_iter().flatten().flatten().any(|e| {
        let read = |f: &str| std::fs::read_to_string(e.path().join(f)).unwrap_or_default().trim().to_lowercase();
        read("vendor") == "0x10de" && read("class").starts_with("0x03")
    })
}

/// Pourquoi redémarrer.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Le module NVIDIA chargé n'est plus celui des bibliothèques : le GPU ne marche plus.
    Mismatch,
    Nvidia,
    Kernel,
    /// D'autres paquets du système l'ont demandé.
    System,
}

/// Les raisons de redémarrer : le module NVIDIA qui ne correspond plus, et les paquets de
/// `/var/run/reboot-required.pkgs` (le fichier sans liste : le système).
pub fn reasons(required: bool, pkgs: &str, mismatch: bool) -> Vec<Reason> {
    let mut v = Vec::new();
    if mismatch {
        v.push(Reason::Mismatch);
    }
    if required {
        let kinds: Vec<Option<Kind>> = pkgs.split_whitespace().map(kind_of).collect();
        if kinds.contains(&Some(Kind::Nvidia)) && !mismatch {
            v.push(Reason::Nvidia);
        }
        if kinds.contains(&Some(Kind::Kernel)) {
            v.push(Reason::Kernel);
        }
        if kinds.is_empty() || kinds.contains(&None) {
            v.push(Reason::System);
        }
    }
    v
}

/// Ce que dit l'alerte (`fr` : en français).
pub fn reboot_text(reasons: &[Reason], module: Option<&str>, library: Option<&str>, fr: bool) -> String {
    let parts: Vec<String> = reasons
        .iter()
        .map(|r| match (r, fr) {
            (Reason::Mismatch, true) => {
                format!("pilote NVIDIA à recharger ({} chargé, {} installé : NVENC, NVDEC et CUDA arrêtés)", module.unwrap_or("?"), library.unwrap_or("?"))
            }
            (Reason::Mismatch, false) => {
                format!("NVIDIA driver to reload ({} loaded, {} installed: NVENC, NVDEC and CUDA stopped)", module.unwrap_or("?"), library.unwrap_or("?"))
            }
            (Reason::Nvidia, true) => "pilote NVIDIA mis à jour".into(),
            (Reason::Nvidia, false) => "NVIDIA driver updated".into(),
            (Reason::Kernel, true) => "noyau mis à jour".into(),
            (Reason::Kernel, false) => "kernel updated".into(),
            (Reason::System, true) => "mises à jour du système".into(),
            (Reason::System, false) => "system updates".into(),
        })
        .collect();
    if fr {
        format!("Redémarrage nécessaire : {}", parts.join(", "))
    } else {
        format!("Restart needed: {}", parts.join(", "))
    }
}

/// L'état vu.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Une carte NVIDIA est là (sinon la partie NVIDIA est masquée).
    pub gpu: bool,
    /// La version du module chargé, et celle des bibliothèques installées.
    pub module: Option<String>,
    pub library: Option<String>,
    /// Le noyau qui tourne.
    pub kernel: String,
    pub packages: Vec<Pkg>,
    pub reboot: Vec<Reason>,
    /// Quand les listes d'apt ont été rafraîchies (secondes Unix).
    pub lists_at: Option<u64>,
    /// La lecture d'apt a échoué.
    pub error: Option<String>,
    pub at: u64,
}

impl Status {
    pub fn mismatch(&self) -> bool {
        matches!((&self.module, &self.library), (Some(m), Some(l)) if m != l)
    }
}

fn mtime(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok()?.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Ce que disent les fichiers du système sous `root` (« / » : le vrai) ; les paquets en attente
/// viennent d'apt, à part (`apt`).
pub fn read_files(root: &Path, apt: Option<(Vec<Pkg>, Option<String>)>) -> Status {
    let p = |s: &str| root.join(s.trim_start_matches('/'));
    let module = std::fs::read_to_string(p("/proc/driver/nvidia/version")).ok().and_then(|t| module_version(&t));
    let library = library_version(&[p("/usr/lib/x86_64-linux-gnu"), p("/usr/lib64"), p("/usr/lib")]);
    let gpu = module.is_some() || gpu_present(&p("/sys/bus/pci/devices"));
    let required = p("/var/run/reboot-required").exists() || p("/run/reboot-required").exists();
    let pkgs =
        std::fs::read_to_string(p("/var/run/reboot-required.pkgs")).or_else(|_| std::fs::read_to_string(p("/run/reboot-required.pkgs"))).unwrap_or_default();
    let mut st = Status {
        gpu,
        module,
        library,
        kernel: std::fs::read_to_string(p("/proc/sys/kernel/osrelease")).unwrap_or_default().trim().to_string(),
        lists_at: mtime(&p("/var/lib/apt/periodic/update-success-stamp")).or_else(|| mtime(&p("/var/cache/apt/pkgcache.bin"))),
        at: unix_now(),
        ..Status::default()
    };
    st.reboot = reasons(required, &pkgs, st.mismatch());
    if let Some((packages, error)) = apt {
        st.packages = packages;
        st.error = error;
    }
    st
}

/// Les paquets en attente d'après apt (sans droits).
fn read_apt() -> (Vec<Pkg>, Option<String>) {
    let limit = Duration::from_secs(60);
    let list = match crate::cmd::run("apt", &["list", "--upgradable"], limit) {
        Ok(d) if d.ok => d.stdout,
        Ok(d) => return (Vec::new(), Some(format!("apt: {}", d.stderr.trim().lines().last().unwrap_or("failed")))),
        Err(crate::cmd::Fail::Spawn(e)) => return (Vec::new(), Some(e)),
        Err(crate::cmd::Fail::Timeout) => return (Vec::new(), Some("apt did not answer".into())),
    };
    let held = crate::cmd::run("apt-mark", &["showhold"], limit).map(|d| d.stdout).unwrap_or_default();
    (pending(&list, &held), None)
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------- Le bilan (écrit par root) ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Rafraîchir les listes d'apt.
    Refresh,
    /// Mettre à jour le pilote NVIDIA et le noyau, puis redémarrer.
    Upgrade,
    Reboot,
    /// Reposer les fichiers du système de la version du Core (`sysfiles.rs`).
    #[serde(rename = "system-files")]
    SystemFiles,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub action: Action,
    /// Demandé par le créneau automatique.
    #[serde(default)]
    pub auto: bool,
    /// `system-files` : la version du Core (`x.y.z`, vérifiée en root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Outcome {
    pub action: Option<Action>,
    pub auto: bool,
    /// Début et fin (secondes Unix).
    pub start: u64,
    pub end: Option<u64>,
    pub running: bool,
    pub ok: bool,
    pub error: Option<String>,
    /// Les paquets installés : « nom ancienne → nouvelle ».
    pub packages: Vec<String>,
    /// Le serveur redémarre.
    pub rebooting: bool,
}

fn read_outcome() -> Option<Outcome> {
    std::fs::read_to_string(OUTCOME).ok().and_then(|t| serde_json::from_str(&t).ok())
}

// ---------- Le créneau automatique ----------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub auto: bool,
    /// L'heure (0 à 23, à l'heure du serveur).
    pub hour: u8,
    /// Les jours (1 lundi … 7 dimanche).
    pub days: Vec<u8>,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule { auto: false, hour: 4, days: (1..=7).collect() }
    }
}

impl Schedule {
    /// Ce créneau tombe maintenant (jour de 1 à 7, heure).
    pub fn now_in(&self, weekday: u8, hour: u8) -> bool {
        self.auto && self.hour == hour && self.days.contains(&weekday)
    }
}

// ---------- L'état gardé ----------

#[derive(Default)]
struct Inner {
    status: Option<Status>,
    /// La dernière lecture d'apt, et ce qu'elle a donné.
    apt_at: Option<Instant>,
    apt: Option<(Vec<Pkg>, Option<String>)>,
    /// La dernière demande au service (le temps qu'il écrive son bilan).
    asked: Option<Instant>,
    /// Le dernier rafraîchissement des listes demandé sans qu'on le veuille.
    refresh_asked: Option<Instant>,
    was_running: bool,
    /// Le dernier essai du créneau automatique.
    auto_tried: Option<Instant>,
    /// Le démarrage de ce Core (secondes Unix).
    started: u64,
}

static INNER: Mutex<Option<Inner>> = Mutex::new(None);

/// Le moment où ce Core a démarré sa surveillance (0 avant).
pub fn started() -> u64 {
    with(|i| i.started)
}

fn with<R>(f: impl FnOnce(&mut Inner) -> R) -> R {
    let mut g = INNER.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Inner::default))
}

/// Le service est posé (par l'installateur).
pub fn available() -> bool {
    Path::new(UNIT_PATH).exists()
}

/// Une opération tourne : une demande vient d'être faite, ou le service tourne encore (regardé
/// seulement après une demande ou quand le bilan le dit : pas un processus à chaque lecture).
pub fn running() -> bool {
    let asked = with(|i| i.asked.map(|t| t.elapsed()));
    if asked.is_some_and(|t| t < Duration::from_secs(20)) {
        return true;
    }
    (asked.is_some_and(|t| t < Duration::from_secs(3 * 3600))
        || read_outcome().is_some_and(|o| o.running)
        || crate::sysfiles::read_outcome().is_some_and(|o| o.running))
        && crate::cmd::run("systemctl", &["is-active", UNIT_NAME], Duration::from_secs(5)).is_ok_and(|d| matches!(d.stdout.trim(), "active" | "activating"))
}

/// Relit l'état : les fichiers toujours, apt s'il le faut (`apt` : tout de suite).
pub fn rescan(apt: bool) -> Status {
    let stale = with(|i| apt || i.apt.is_none() || i.apt_at.is_none_or(|t| t.elapsed() > Duration::from_secs(15 * 60)));
    let fresh = stale.then(read_apt);
    let st = with(|i| {
        if let Some(a) = fresh {
            i.apt = Some(a);
            i.apt_at = Some(Instant::now());
        }
        let st = read_files(Path::new("/"), i.apt.clone());
        i.status = Some(st.clone());
        st
    });
    st
}

/// Le dernier état vu (relu s'il n'y en a pas encore).
pub fn status() -> Status {
    match with(|i| i.status.clone()) {
        Some(s) => s,
        None => rescan(false),
    }
}

/// Le redémarrage nécessaire, pour l'alerte : son texte et sa clé (les raisons et le démarrage en
/// cours), sans rien relire.
pub fn reboot_alert(fr: bool) -> Option<(String, String)> {
    let st = with(|i| i.status.clone())?;
    if st.reboot.is_empty() {
        return None;
    }
    let sig = format!("{}:{:?}", boot_id(), st.reboot);
    Some((reboot_text(&st.reboot, st.module.as_deref(), st.library.as_deref(), fr), sig))
}

fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_string()
}

/// L'alerte du redémarrage a déjà été dite pour ce démarrage et ces raisons (le Core relancé ne
/// la redit pas).
pub fn told(data_dir: &Path, sig: &str) -> bool {
    std::fs::read_to_string(data_dir.join("health").join("reboot-told")).is_ok_and(|t| t == sig)
}

pub fn mark_told(data_dir: &Path, sig: &str) {
    let _ = strata_core::files::write_atomic(&data_dir.join("health").join("reboot-told"), sig.as_bytes(), false);
}

/// Combien de choses attendent (0 ou 1) : le compteur du menu.
pub fn badge() -> usize {
    with(|i| i.status.as_ref().is_some_and(|s| !s.packages.is_empty() || !s.reboot.is_empty())).into()
}

/// Demande une opération au service root.
pub fn ask(action: Action, auto: bool) -> Result<(), String> {
    send(Request { action, auto, version: None })
}

/// Dépose la demande et démarre le service root.
pub fn send(req: Request) -> Result<(), String> {
    if !available() {
        return Err("run the installer again (it sets up the service that updates the system)".into());
    }
    if running() {
        return Err("a system update is already running".into());
    }
    let req = serde_json::to_string(&req).unwrap_or_default();
    let _ = std::fs::remove_file(REQUEST);
    std::fs::write(REQUEST, req).map_err(|e| format!("cannot write {REQUEST}: {e}"))?;
    with(|i| i.asked = Some(Instant::now()));
    if let Some(e) = crate::hardware::clock::run_for("systemctl", &["start", "--no-block", UNIT_NAME], Duration::from_secs(30)) {
        with(|i| i.asked = None);
        return Err(format!("strata-sysupdate: {e}"));
    }
    Ok(())
}

/// Un tour (chaque minute) : l'état relu, les listes d'apt rafraîchies si apt-daily ne le fait
/// plus, et le créneau automatique.
fn tick(s: &AppState) {
    let run = running();
    let ended = with(|i| std::mem::replace(&mut i.was_running, run) && !run);
    let st = rescan(ended);
    crate::sysfiles::tell_restart(s, with(|i| i.started));
    if run || !available() {
        return;
    }
    // Un Core plus récent que ses fichiers du système : il les demande (une fois par version).
    if crate::sysfiles::due(&s.updates.exe()).is_some() {
        match crate::sysfiles::ask() {
            Ok(()) => tracing::info!("fichiers système du Core {} demandés à strata-sysupdate", strata_core::VERSION),
            Err(e) => tracing::warn!("fichiers système non demandés : {e}"),
        }
        return;
    }
    // Les listes d'apt ont plus d'un jour et demi (le minuteur apt-daily d'Ubuntu ne tourne pas) :
    // le service les rafraîchit, au plus deux fois par jour.
    let old = st.lists_at.is_none_or(|t| unix_now().saturating_sub(t) > 36 * 3600);
    if old && with(|i| i.refresh_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(12 * 3600))) {
        with(|i| i.refresh_asked = Some(Instant::now()));
        match ask(Action::Refresh, true) {
            Ok(()) => tracing::info!("listes apt de plus de 36 h : relues par strata-sysupdate"),
            Err(e) => tracing::warn!("listes apt non relues : {e}"),
        }
        return;
    }
    auto(s, &st);
}

fn auto(s: &AppState, st: &Status) {
    let cfg = s.config.load();
    let sched = &cfg.updates.system;
    if !sched.auto || (st.packages.is_empty() && st.reboot.is_empty()) {
        return;
    }
    let tz = jiff::tz::TimeZone::get(&cfg.timezone).unwrap_or_else(|_| jiff::tz::TimeZone::system());
    let now = jiff::Timestamp::now().to_zoned_datetime(tz);
    if !sched.now_in(now.weekday().to_monday_one_offset() as u8, now.hour() as u8) {
        return;
    }
    // Une fois par créneau, même si le Core redémarre entre-temps.
    if with(|i| i.auto_tried.is_some_and(|t| t.elapsed() < Duration::from_secs(2 * 3600))) {
        return;
    }
    if read_outcome().is_some_and(|o| o.auto && o.action != Some(Action::Refresh) && unix_now().saturating_sub(o.start) < 2 * 3600) {
        return;
    }
    with(|i| i.auto_tried = Some(Instant::now()));
    let on_air = crate::loadtest::plan::on_air(s);
    if on_air > 0 {
        tracing::warn!("mise à jour du système du créneau non appliquée : {on_air} sorties à l'antenne");
        return;
    }
    let action = if st.packages.is_empty() { Action::Reboot } else { Action::Upgrade };
    match ask(action, true) {
        Ok(()) => tracing::warn!("mise à jour du système du créneau lancée ({action:?})"),
        Err(e) => tracing::warn!("mise à jour du système du créneau non lancée : {e}"),
    }
}

/// Regarde chaque minute tant que le Core tourne (la première fois 20 s après le démarrage).
pub fn start(s: &Shared) {
    with(|i| i.started = unix_now());
    let weak = std::sync::Arc::downgrade(s);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let Some(s) = weak.upgrade() else { return };
            let _ = tokio::task::spawn_blocking(move || tick(&s)).await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

// ---------- API (administrateurs) ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/updates/system", get(read))
        .route("/api/updates/system/check", post(check))
        .route("/api/updates/system/apply", post(apply))
        .route("/api/updates/system/schedule", put(schedule))
        .route("/api/updates/system/log", get(log))
}

/// La dernière ligne du journal (l'avancement).
pub(crate) fn last_line(text: &str) -> Option<String> {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(200).collect())
}

pub(crate) fn tail(path: &str, max: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(max)));
    let mut b = Vec::new();
    let _ = f.take(max).read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}

fn view(s: &AppState) -> Value {
    let st = status();
    let run = running();
    let last = read_outcome();
    json!({
        "available": available(),
        "status": st,
        "mismatch": st.mismatch(),
        "running": run,
        "progress": if run { last_line(&tail(if crate::sysfiles::read_outcome().is_some_and(|o| o.running) { crate::sysfiles::LOG } else { LOG }, 4096)) } else { None },
        "last": last,
        "schedule": s.config.load().updates.system,
        "onAir": crate::loadtest::plan::on_air(s),
    })
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(blocking(move || view(&s)).await?))
}

/// Relit tout, et fait rafraîchir les listes d'apt si elles ont plus d'une heure.
async fn check(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(
        blocking(move || {
            let st = rescan(true);
            if available() && !running() && st.lists_at.is_none_or(|t| unix_now().saturating_sub(t) > 3600) {
                if let Err(e) = ask(Action::Refresh, false) {
                    tracing::warn!("listes apt non relues : {e}");
                }
            }
            view(&s)
        })
        .await?,
    ))
}

#[derive(Deserialize)]
struct ApplyBody {
    action: Action,
    /// Malgré les sorties à l'antenne.
    #[serde(default)]
    force: bool,
}

async fn apply(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<ApplyBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if b.action == Action::Refresh {
        return Err(bad("upgrade or reboot"));
    }
    let who = me.username.clone();
    if b.action == Action::SystemFiles {
        return blocking(move || {
            crate::sysfiles::ask().map_err(bad)?;
            tracing::info!("fichiers système demandés par {who}");
            Ok(Json(view(&s)))
        })
        .await?;
    }
    blocking(move || {
        let on_air = crate::loadtest::plan::on_air(&s);
        if on_air > 0 && !b.force {
            return Err((StatusCode::CONFLICT, format!("{on_air} outputs are on air: the server restarts")));
        }
        ask(b.action, false).map_err(bad)?;
        tracing::warn!("système {:?} demandé par {who}{}", b.action, if on_air > 0 { format!(" ({on_air} sorties à l'antenne)") } else { String::new() });
        Ok(Json(view(&s)))
    })
    .await?
}

async fn schedule(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut b): Json<Schedule>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if b.hour > 23 || b.days.iter().any(|d| !(1..=7).contains(d)) {
        return Err(bad("the hour is 0 to 23, the days 1 to 7"));
    }
    b.days.sort_unstable();
    b.days.dedup();
    blocking(move || {
        s.update_config(|cfg| {
            cfg.updates.system = b;
            Ok(())
        })
        .map_err(bad)?;
        Ok(Json(view(&s)))
    })
    .await?
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct LogAsk {
    /// `files` : celui des fichiers du système.
    of: Option<String>,
}

async fn log(CurrentUser(me): CurrentUser, Query(q): Query<LogAsk>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let path = if q.of.as_deref() == Some("files") { crate::sysfiles::LOG } else { LOG };
    Ok(Json(json!({ "text": blocking(move || tail(path, 64 * 1024)).await? })))
}

// ---------- Côté root : `strata-core sysupdate-setup` ----------

/// La demande du Core : lue sans suivre de lien (le dossier est au compte du service), un fichier
/// ordinaire seulement (pas un tube qui bloquerait), puis retirée.
fn take_request() -> Result<Request, String> {
    let r = read_request(Path::new(REQUEST));
    let _ = std::fs::remove_file(REQUEST);
    r
}

fn read_request(path: &Path) -> Result<Request, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut text = String::new();
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(|e| format!("no request ({e})"))?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err("the request is not a file".into());
    }
    f.take(4096).read_to_string(&mut text).map_err(|e| format!("no request ({e})"))?;
    serde_json::from_str(&text).map_err(|_| "the request is not understood".to_string())
}

fn write_outcome(o: &Outcome) {
    let _ = strata_core::files::write_atomic(Path::new(OUTCOME), serde_json::to_string_pretty(o).unwrap_or_default().as_bytes(), false);
}

/// Une commande, sa sortie au journal.
fn logged(log: &mut std::fs::File, prog: &str, args: &[&str]) -> Result<String, String> {
    let _ = writeln!(log, "$ {prog} {}", args.join(" "));
    let out = Command::new(prog)
        .args(args)
        .env("DEBIAN_FRONTEND", "noninteractive")
        .env("NEEDRESTART_MODE", "l")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(log.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null()))
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("{prog}: {e}"))?;
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = log.write_all(err.as_bytes());
    if out.status.success() {
        Ok(err)
    } else {
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim().to_string();
        Err(format!("{prog}: {last}"))
    }
}

/// Une commande dont on lit la sortie (apt list, apt-mark).
fn output(prog: &str, args: &[&str]) -> String {
    Command::new(prog)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Le noyau qui démarrera : celui de `/boot/vmlinuz`, sinon le plus récent de `/lib/modules`.
pub fn next_kernel(root: &Path) -> Option<String> {
    if let Ok(t) = std::fs::read_link(root.join("boot/vmlinuz")) {
        if let Some(k) = t.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("vmlinuz-")) {
            return Some(k.to_string());
        }
    }
    let mut v: Vec<String> =
        std::fs::read_dir(root.join("lib/modules")).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().map(String::from)).collect();
    v.sort_by_key(|k| version_key(k));
    v.pop()
}

/// Le module NVIDIA est là pour ce noyau (DKMS, ou les modules signés d'Ubuntu).
pub fn has_nvidia_module(root: &Path, kernel: &str) -> bool {
    let mut todo = vec![root.join("lib/modules").join(kernel)];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                todo.push(e.path());
            } else if e.file_name().to_str().is_some_and(|n| n == "nvidia.ko" || n.starts_with("nvidia.ko.")) {
                return true;
            }
        }
    }
    false
}

/// Le pilote NVIDIA, les modules du noyau et le noyau, ensemble (même retenus, puis retenus de
/// nouveau) ; rend les paquets installés.
fn upgrade(log: &mut std::fs::File) -> Result<Vec<String>, String> {
    let mut args = APT_LOCK.to_vec();
    args.extend(["update", "-q"]);
    if let Err(e) = logged(log, "apt-get", &args) {
        let _ = writeln!(log, "warning: {e}");
    }
    let held = output("apt-mark", &["showhold"]);
    let pkgs = pending(&output("apt", &["list", "--upgradable"]), &held);
    if pkgs.is_empty() {
        let _ = writeln!(log, "nothing to update");
        return Ok(Vec::new());
    }
    let names: Vec<&str> = pkgs.iter().map(|p| p.name.as_str()).collect();
    let mut args = APT_LOCK.to_vec();
    // Les mises à jour « progressives » d'Ubuntu comprises : sinon une partie pourrait attendre.
    args.extend([
        "-o",
        "APT::Get::Always-Include-Phased-Updates=true",
        "-o",
        "Dpkg::Options::=--force-confdef",
        "-o",
        "Dpkg::Options::=--force-confold",
        "install",
        "-y",
        "-q",
        "--only-upgrade",
        "--allow-change-held-packages",
    ]);
    args.extend(&names);
    let r = logged(log, "apt-get", &args);
    // Ce qui était retenu le reste, même après un échec.
    let was_held: Vec<&str> = held.split_whitespace().collect();
    if !was_held.is_empty() {
        let mut a = vec!["hold"];
        a.extend(&was_held);
        if let Err(e) = logged(log, "apt-mark", &a) {
            let _ = writeln!(log, "warning: {e}");
        }
    }
    r?;
    // Le pilote doit avoir son module pour le noyau qui démarrera, sinon pas de redémarrage.
    let root = Path::new("/");
    let st = read_files(root, None);
    if st.gpu && st.library.is_some() {
        if let Some(k) = next_kernel(root) {
            if !has_nvidia_module(root, &k) {
                return Err(format!("the NVIDIA driver has no module for the kernel {k}: the server is not restarted"));
            }
        }
    }
    Ok(pkgs.iter().map(|p| format!("{} {} → {}", p.name, p.from, p.to)).collect())
}

/// Fait ce que le Core a demandé dans `/etc/strata/sysupdate.json` ; écrit le bilan.
pub fn setup() -> Result<(), String> {
    let req = take_request()?;
    // Les listes d'apt rafraîchies : le bilan et le journal de la dernière mise à jour gardés.
    if req.action == Action::Refresh {
        let mut args = APT_LOCK.to_vec();
        args.extend(["update", "-q"]);
        let out = Command::new("apt-get")
            .args(&args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("apt-get: {e}"))?;
        return if out.status.success() { Ok(()) } else { Err(format!("apt-get update: {}", String::from_utf8_lossy(&out.stderr).trim())) };
    }
    // Les fichiers du système d'une version du Core : leur bilan et leur journal à part.
    if req.action == Action::SystemFiles {
        return crate::sysfiles::apply(req.version.as_deref());
    }
    let mut o = Outcome { action: Some(req.action), auto: req.auto, start: unix_now(), running: true, ..Outcome::default() };
    write_outcome(&o);
    let mut log = std::fs::File::create(LOG).map_err(|e| format!("cannot write {LOG}: {e}"))?;
    let _ = writeln!(log, "strata-sysupdate: {:?}{}", req.action, if req.auto { " (slot)" } else { "" });
    let r = match req.action {
        Action::Upgrade => upgrade(&mut log),
        Action::Refresh | Action::Reboot | Action::SystemFiles => Ok(Vec::new()),
    };
    o.running = false;
    o.end = Some(unix_now());
    o.ok = r.is_ok();
    // Redémarrer : demandé, ou des paquets mis à jour, ou un redémarrage qui attendait déjà.
    let reboot = match (&r, req.action) {
        (Ok(_), Action::Reboot) => true,
        (Ok(p), Action::Upgrade) => !p.is_empty() || !read_files(Path::new("/"), None).reboot.is_empty(),
        _ => false,
    };
    match r {
        Ok(p) => o.packages = p,
        Err(e) => {
            let _ = writeln!(log, "error: {e}");
            o.error = Some(e);
        }
    }
    o.rebooting = reboot;
    write_outcome(&o);
    if reboot {
        let _ = writeln!(log, "restarting the server");
        let _ = log.sync_all();
        return logged(&mut log, "systemctl", &["reboot"]).map(|_| ());
    }
    o.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APT: &str = "Listing...\n\
linux-generic/noble-updates,noble-security 6.8.0-51.52 amd64 [upgradable from: 6.8.0-49.49]\n\
linux-headers-generic/noble-updates 6.8.0-51.52 amd64 [upgradable from: 6.8.0-49.49]\n\
linux-image-generic/noble-updates 6.8.0-51.52 amd64 [pouvant être mis à jour depuis : 6.8.0-49.49]\n\
nvidia-driver-580/noble-updates 580.105.08-0ubuntu0.24.04.1 amd64 [upgradable from: 580.95.05-0ubuntu0.24.04.2]\n\
libnvidia-compute-580/noble-updates 580.105.08-0ubuntu0.24.04.1 amd64 [upgradable from: 580.95.05-0ubuntu0.24.04.2]\n\
curl/noble-updates 8.5.0-2ubuntu10.6 amd64 [upgradable from: 8.5.0-2ubuntu10.5]\n";

    #[test]
    fn pending_nvidia_and_kernel() {
        let held = "linux-generic\nlinux-image-generic\nnvidia-driver-580\n";
        let p = pending(APT, held);
        let names: Vec<&str> = p.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, vec!["libnvidia-compute-580", "linux-generic", "linux-headers-generic", "linux-image-generic", "nvidia-driver-580"]);
        let img = p.iter().find(|x| x.name == "linux-image-generic").unwrap();
        assert_eq!((img.kind, img.from.as_str(), img.to.as_str(), img.held), (Kind::Kernel, "6.8.0-49.49", "6.8.0-51.52", true));
        let drv = p.iter().find(|x| x.name == "nvidia-driver-580").unwrap();
        assert_eq!((drv.kind, drv.held), (Kind::Nvidia, true));
        assert!(!p.iter().find(|x| x.name == "linux-headers-generic").unwrap().held);
        // Les modules signés d'Ubuntu vont avec le pilote.
        assert_eq!(kind_of("linux-modules-nvidia-580-generic"), Some(Kind::Nvidia));
        assert_eq!(kind_of("curl"), None);
        assert!(pending("Listing...\n", "").is_empty());
    }

    #[test]
    fn nvidia_versions() {
        let open = "NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  580.95.05  Release Build  (dvs-builder@U16-I3-B03-4-3)  Tue Sep 23 09:52:25 UTC 2025\nGCC version:  gcc version 13.3.0 (Ubuntu 13.3.0-6ubuntu2~24.04)\n";
        assert_eq!(module_version(open).as_deref(), Some("580.95.05"));
        let closed = "NVRM version: NVIDIA UNIX x86_64 Kernel Module  550.120  Fri Sep 13 10:10:01 UTC 2024\n";
        assert_eq!(module_version(closed).as_deref(), Some("550.120"));
        assert!(module_version("").is_none());
        assert!(version_key("580.105.08") > version_key("580.95.05"));
    }

    #[test]
    fn requests_are_never_read_through_a_link() {
        let r = fake_root("request");
        put(&r, "/elsewhere.json", r#"{"action":"reboot"}"#);
        let req = r.join("sysupdate.json");
        std::os::unix::fs::symlink(r.join("elsewhere.json"), &req).unwrap();
        assert!(read_request(&req).unwrap_err().starts_with("no request"));
        std::fs::remove_file(&req).unwrap();
        // Un dossier, ou un tube nommé (qui bloquerait root) : refusés.
        std::fs::create_dir(&req).unwrap();
        assert!(read_request(&req).is_err());
        std::fs::remove_dir(&req).unwrap();
        let c = std::ffi::CString::new(req.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(read_request(&req).unwrap_err(), "the request is not a file");
        std::fs::remove_file(&req).unwrap();
        put(&r, "/sysupdate.json", r#"{"action":"system-files","version":"1.2.3"}"#);
        assert_eq!(read_request(&req).unwrap().version.as_deref(), Some("1.2.3"));
        let _ = std::fs::remove_dir_all(&r);
    }

    fn fake_root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("strata-sysupd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        r
    }

    fn put(root: &Path, p: &str, text: &str) {
        let f = root.join(p.trim_start_matches('/'));
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    }

    #[test]
    fn mismatch_after_an_update_without_restart() {
        let r = fake_root("mismatch");
        put(&r, "/proc/driver/nvidia/version", "NVRM version: NVIDIA UNIX x86_64 Kernel Module  580.95.05  Tue Sep 23 2025\n");
        put(&r, "/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.580.105.08", "");
        put(&r, "/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.1", "");
        put(&r, "/usr/lib/x86_64-linux-gnu/libcuda.so.580.105.08", "");
        put(&r, "/proc/sys/kernel/osrelease", "6.8.0-49-generic\n");
        let st = read_files(&r, None);
        assert!(st.gpu && st.mismatch());
        assert_eq!((st.module.as_deref(), st.library.as_deref(), st.kernel.as_str()), (Some("580.95.05"), Some("580.105.08"), "6.8.0-49-generic"));
        assert_eq!(st.reboot, vec![Reason::Mismatch]);
        let fr = reboot_text(&st.reboot, st.module.as_deref(), st.library.as_deref(), true);
        assert!(fr.starts_with("Redémarrage nécessaire : pilote NVIDIA à recharger (580.95.05 chargé, 580.105.08 installé"), "{fr}");
        // Le noyau mis à jour en plus.
        put(&r, "/var/run/reboot-required", "*** System restart required ***\n");
        put(&r, "/var/run/reboot-required.pkgs", "linux-image-6.8.0-51-generic\nlinux-base\nnvidia-dkms-580\n");
        let st = read_files(&r, None);
        assert_eq!(st.reboot, vec![Reason::Mismatch, Reason::Kernel]);
        assert_eq!(
            reboot_text(&st.reboot, None, None, false),
            "Restart needed: NVIDIA driver to reload (? loaded, ? installed: NVENC, NVDEC and CUDA stopped), kernel updated"
        );
        // Redémarré : le module est celui des bibliothèques.
        put(&r, "/proc/driver/nvidia/version", "NVRM version: NVIDIA UNIX x86_64 Kernel Module  580.105.08  Tue Nov 4 2025\n");
        std::fs::remove_file(r.join("var/run/reboot-required")).unwrap();
        let st = read_files(&r, Some((pending(APT, ""), None)));
        assert!(!st.mismatch() && st.reboot.is_empty());
        assert_eq!(st.packages.len(), 5);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn no_nvidia_card() {
        let r = fake_root("nogpu");
        put(&r, "/sys/bus/pci/devices/0000:00:02.0/vendor", "0x8086\n");
        put(&r, "/sys/bus/pci/devices/0000:00:02.0/class", "0x030000\n");
        put(&r, "/var/run/reboot-required", "");
        let st = read_files(&r, None);
        assert!(!st.gpu && st.module.is_none() && st.library.is_none() && !st.mismatch());
        // Sans liste : le système.
        assert_eq!(st.reboot, vec![Reason::System]);
        put(&r, "/sys/bus/pci/devices/0000:01:00.0/vendor", "0x10de\n");
        put(&r, "/sys/bus/pci/devices/0000:01:00.0/class", "0x030000\n");
        assert!(read_files(&r, None).gpu);
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn reboot_reasons() {
        assert!(reasons(false, "", false).is_empty());
        assert_eq!(reasons(true, "nvidia-dkms-580\n", false), vec![Reason::Nvidia]);
        assert_eq!(reasons(true, "libc6\nlinux-image-6.8.0-51-generic\n", false), vec![Reason::Kernel, Reason::System]);
        assert_eq!(reasons(true, "nvidia-dkms-580\n", true), vec![Reason::Mismatch]);
    }

    #[test]
    fn module_for_the_next_kernel() {
        let r = fake_root("modules");
        put(&r, "/lib/modules/6.8.0-49-generic/updates/dkms/nvidia.ko.zst", "");
        put(&r, "/lib/modules/6.8.0-51-generic/kernel/drivers/net/e1000e.ko.zst", "");
        put(&r, "/lib/modules/6.8.0-9-generic/modules.dep", "");
        assert_eq!(next_kernel(&r).as_deref(), Some("6.8.0-51-generic"));
        assert!(has_nvidia_module(&r, "6.8.0-49-generic"));
        assert!(!has_nvidia_module(&r, "6.8.0-51-generic"));
        // Les modules signés d'Ubuntu (linux-modules-nvidia-580-generic).
        put(&r, "/lib/modules/6.8.0-51-generic/kernel/nvidia-580/nvidia.ko", "");
        assert!(has_nvidia_module(&r, "6.8.0-51-generic"));
        std::fs::create_dir_all(r.join("boot")).unwrap();
        std::os::unix::fs::symlink("vmlinuz-6.8.0-49-generic", r.join("boot/vmlinuz")).unwrap();
        assert_eq!(next_kernel(&r).as_deref(), Some("6.8.0-49-generic"));
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn requests_and_slots() {
        let r: Request = serde_json::from_str(r#"{"action":"upgrade"}"#).unwrap();
        assert_eq!(r, Request { action: Action::Upgrade, auto: false, version: None });
        assert!(serde_json::from_str::<Request>(r#"{"action":"rm -rf /"}"#).is_err());
        let r: Request = serde_json::from_str(r#"{"action":"system-files","auto":true,"version":"1.2.3"}"#).unwrap();
        assert_eq!((r.action, r.version.as_deref()), (Action::SystemFiles, Some("1.2.3")));
        // Rien d'autre qu'une action et une version : pas de chemin, pas d'argument.
        assert!(serde_json::from_str::<Request>(r#"{"action":"system-files","url":"https://evil/x"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"action":"system-files","args":["--package","/tmp/x"]}"#).is_err());
        let s = Schedule { auto: true, hour: 4, days: vec![2, 6] };
        assert!(s.now_in(2, 4) && !s.now_in(3, 4) && !s.now_in(2, 5));
        assert!(!Schedule { auto: false, ..s.clone() }.now_in(2, 4));
        assert_eq!(Schedule::default().days, vec![1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(last_line("a\nGet:1 x\n\n").as_deref(), Some("Get:1 x"));
    }
}
