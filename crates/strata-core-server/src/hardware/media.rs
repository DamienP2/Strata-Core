//! Ce qu'il faut au système pour que le Core tienne les flux ST 2110 avec MTL :
//!
//! - **Hugepages** : MTL (DPDK) range ses images dedans, même par le noyau ou AF_XDP.
//! - **DPDK** : les ports média quittent le noyau pour `vfio-pci` (IOMMU nécessaire), et leur
//!   groupe VFIO passe au compte du service.
//!
//! Le Core (sans droits) écrit ce qu'il veut dans `/etc/strata/media.json` et relance
//! `strata-media.service` (autorisé par polkit) ; ce service, en root, lance
//! `strata-core media-setup`, qui fait le travail et laisse son bilan dans
//! `/run/strata-media.json`. Au démarrage du serveur, il repasse avant le Core.
//!
//! Garde-fous du côté root : seuls des ports Ethernet sont touchés, jamais celui qui porte la
//! route par défaut ; seuls les ports que Strata a passés en DPDK sont rendus au noyau ; les
//! hugepages ne dépassent pas la moitié de la mémoire.
//!
//! - **Interruptions** : celles du matériel (cartes réseau, disques) laissent libres les cœurs des
//!   fils d'envoi, à la demande de `cores` (`/etc/strata/cores.json`, retiré une fois lu).
//!
//! - **File d'envoi de la carte** (mode Noyau) : assez longue pour qu'une carte qui rend ses paquets
//!   un peu tard n'arrête pas l'image en cours.
//!
//! - **AF_XDP** : MTL passe par MTL Manager (le démon root de MTL, livré avec le Core et copié à
//!   root par l'installateur), qui charge le programme XDP et lui passe les sockets. Le Core
//!   démarre `strata-mtl-manager.service` (autorisé par polkit) avant d'ouvrir MTL en AF_XDP, et
//!   l'arrête dans les autres modes : libmtl s'y relie dès qu'il répond, quel que soit le mode.
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use super::{net, parse_format, Essence, HardwareConfig, MediaIo};

/// Pages de 2 Mo.
const PAGE: u64 = 2 * 1024 * 1024;

/// Ce que le Core demande.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    /// Pages de 2 Mo à réserver (0 : rendre celles réservées).
    pub hugepages: u64,
    /// Les ports à passer en DPDK.
    #[serde(default)]
    pub dpdk: Vec<DpdkPort>,
    /// Les ports média du mode Noyau : leur file d'envoi agrandie.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kernel: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct DpdkPort {
    /// Son nom quand le noyau le tenait (`ens1f0`).
    pub iface: String,
    /// `0000:af:00.0`.
    pub pci: String,
}

/// Le bilan du service root.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub ok: bool,
    pub hugepages: u64,
    #[serde(default)]
    pub dpdk: Vec<String>,
    pub error: Option<String>,
    /// Les interruptions que le noyau ne laisse pas déplacer.
    #[serde(default)]
    pub irqs_kept: Vec<u32>,
    /// Les ports dont la file d'envoi a été réglée (vide : un service d'avant ce réglage).
    #[serde(default)]
    pub kernel: Vec<String>,
}

/// Le service root a bien fait ce qui est demandé. Après une mise à jour, le Core passe avant lui :
/// l'ancien service ne fait pas ce qu'il ne connaît pas encore.
fn did(o: &Outcome, want: &Wanted) -> bool {
    o.ok && o.hugepages >= want.hugepages && o.dpdk.len() == want.dpdk.len() && o.kernel == want.kernel
}

fn etc() -> PathBuf {
    std::env::var_os("STRATA_MEDIA_FILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/etc/strata/media.json"))
}

fn outcome_path() -> PathBuf {
    std::env::var_os("STRATA_MEDIA_OUTCOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/run/strata-media.json"))
}

/// Ce qu'il faut d'après les réglages (rien en mode « Off »).
///
/// Les hugepages suivent les flux en marche (`enabled`) : réservées avant que MTL les ouvre, et
/// rendues au système quand aucun ne tourne plus (des Go qui, sinon, ne servent à rien ni à
/// personne). Un flux branché (une route NMOS) attend alors que le service root les réserve
/// (quelques secondes). Les ports DPDK, eux, suivent les flux déclarés : un port ne quitte pas
/// vfio pendant que MTL le tient.
pub fn wanted(cfg: &HardwareConfig) -> Wanted {
    let r = &cfg.network;
    // DPDK avec le PTP sur un port média : MTL tient le PTP, ouvert même sans flux (son port et sa
    // mémoire avec).
    let ptp = super::mtl_ptp::by_mtl(cfg);
    if r.media_io == MediaIo::Off || (cfg.flows.is_empty() && !ptp) {
        return Wanted::default();
    }
    let on: Vec<_> = cfg.flows.iter().filter(|f| f.enabled && !f.unused && !(f.direction == super::Direction::Input && f.unset())).collect();
    // 2 Go de base (le son et les données y tiennent), et par flux vidéo : 512 Mo en HD, 2 Go en
    // UHD ; rien sans flux en marche (sauf MTL ouvert pour le PTP).
    let mut pages = if on.is_empty() && !ptp { 0 } else { 1024 };
    for f in on.iter().filter(|f| f.essence == Essence::Video) {
        let h = parse_format(&f.format).map_or(1080, |v| v.1);
        pages += if h > 1080 { 1024 } else { 256 };
    }
    let mut dpdk = Vec::new();
    if r.media_io == MediaIo::Dpdk {
        // Chaque file reçue a sa réserve de paquets (~8 Mo) : la base en couvre 16 par port (rien
        // sans flux en marche).
        if pages > 0 {
            let queues: u64 = super::st2110io::queue_plan(cfg).iter().map(|q| (q.rx as u64).saturating_sub(16)).sum();
            pages += 4 * queues;
        }
        let known = read_wanted();
        for iface in [&r.media1, &r.media2] {
            if iface.is_empty() || dpdk.iter().any(|p: &DpdkPort| &p.iface == iface) {
                continue;
            }
            if let Some(pci) = pci_of(iface, &known) {
                dpdk.push(DpdkPort { iface: iface.clone(), pci });
            }
        }
    }
    // D'après les flux déclarés, pas ceux en marche : la carte n'est réglée qu'une fois.
    let mut kernel: Vec<String> = Vec::new();
    if r.media_io == MediaIo::Kernel {
        kernel.extend([&r.media1, &r.media2].into_iter().filter(|i| !i.is_empty()).cloned());
        kernel.dedup();
    }
    Wanted { hugepages: pages, dpdk, kernel }
}

/// L'adresse PCI d'un port, même déjà passé en DPDK (le noyau ne le voit plus : on la garde).
/// Par le noyau (son nom), puis ce qui est gardé (le nom qu'il avait en passant en DPDK), puis son
/// nom lui-même : un nom de chemin PCI (`enp1s0f0np0` : bus 1, emplacement 0, fonction 0) donne
/// son adresse, si elle existe sur ce serveur (une carte renommée, déjà passée en DPDK).
pub fn pci_of(iface: &str, known: &Wanted) -> Option<String> {
    net::nics()
        .into_iter()
        .find(|n| n.name == iface)
        .and_then(|n| n.pci.map(|p| format!("{p}.{}", n.port.unwrap_or(0))))
        .or_else(|| known.dpdk.iter().find(|p| p.iface == iface).map(|p| p.pci.clone()))
        .or_else(|| pci_of_name(iface).filter(|p| Path::new("/sys/bus/pci/devices").join(p).exists()))
}

/// Les cartes réseau, avec les ports média passés en DPDK que le noyau ne voit plus (retrouvés par
/// leur adresse PCI, gardée dans `media.json` ou dite par leur nom) : sous leur carte, « DPDK » à
/// la place du lien, avec l'adresse que MTL prend.
pub fn nics_with_dpdk(cfg: &HardwareConfig) -> Vec<net::Nic> {
    let mut list = net::nics();
    let r = &cfg.network;
    if r.media_io != MediaIo::Dpdk {
        return list;
    }
    let known = read_wanted();
    for (iface, address) in [(&r.media1, &r.media1_address), (&r.media2, &r.media2_address)] {
        if iface.is_empty() || list.iter().any(|n| &n.name == iface) {
            continue;
        }
        let Some(pci) = pci_of(iface, &known) else { continue };
        let dev = Path::new("/sys/bus/pci/devices").join(&pci);
        let read = |f: &str| std::fs::read_to_string(dev.join(f)).unwrap_or_default();
        let (slot, func) = pci.rsplit_once('.').map_or((pci.clone(), 0), |(a, b)| (a.to_string(), b.parse().unwrap_or(0)));
        let model = net::pci_model(&read("vendor"), &read("device"));
        let mut n = dpdk_nic(iface, slot, func, model, super::st2110io::dpdk_address_now(iface, address));
        n.vf = net::pci_is_vf(&read("vendor"), &read("device"));
        list.push(n);
    }
    list
}

/// Un port est une fonction virtuelle (SR-IOV) : vu par le noyau, ou passé en DPDK (retrouvé par
/// son adresse PCI). Une VF ne tient pas le PTP.
pub fn is_vf(iface: &str) -> bool {
    if iface.trim().is_empty() {
        return false;
    }
    if let Some(n) = net::nics().into_iter().find(|n| n.name == iface) {
        return n.vf;
    }
    pci_of(iface, &read_wanted()).is_some_and(|pci| pci_vf(&SysRoot::from_env(), &pci))
}

/// L'adresse PCI est celle d'une fonction virtuelle (son identité PCI, ou `physfn` côté hôte).
fn pci_vf(sys: &SysRoot, pci: &str) -> bool {
    let id = |f: &str| sys.read(&format!("/sys/bus/pci/devices/{pci}/{f}")).unwrap_or_default();
    net::pci_is_vf(&id("vendor"), &id("device")) || sys.p(&format!("/sys/bus/pci/devices/{pci}/physfn")).exists()
}

fn dpdk_nic(iface: &str, slot: String, func: u32, model: Option<&'static str>, address: Option<String>) -> net::Nic {
    net::Nic {
        name: iface.to_string(),
        ipv4: address.into_iter().collect(),
        kind: Some("ethernet"),
        model: model.map(str::to_string),
        pci: Some(slot),
        port: Some(func),
        connector: model.is_some().then_some("sfp"),
        dpdk: true,
        ..net::Nic::default()
    }
}

/// L'adresse PCI que dit un nom d'interface de chemin PCI de systemd (`en[P<domaine>]p<bus>s<emplacement>[f<fonction>]…`).
pub fn pci_of_name(iface: &str) -> Option<String> {
    let rest = iface.strip_prefix("en")?;
    let (domain, rest) = match rest.strip_prefix('P') {
        Some(r) => {
            let end = r.find(|c: char| !c.is_ascii_digit())?;
            (r[..end].parse::<u32>().ok()?, &r[end..])
        }
        None => (0, rest),
    };
    let num = |s: &str, tag: char| -> Option<(u32, usize)> {
        let s = s.strip_prefix(tag)?;
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        Some((s[..end].parse().ok()?, end + 1))
    };
    let (bus, n) = num(rest, 'p')?;
    let rest = &rest[n..];
    let (slot, n) = num(rest, 's')?;
    let rest = &rest[n..];
    let func = num(rest, 'f').map_or(0, |(f, _)| f);
    (bus <= 0xff && slot <= 0x1f && func <= 7).then(|| format!("{domain:04x}:{bus:02x}:{slot:02x}.{func}"))
}

pub fn read_wanted() -> Wanted {
    std::fs::read_to_string(etc()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn read_outcome() -> Option<Outcome> {
    std::fs::read_to_string(outcome_path()).ok().and_then(|s| serde_json::from_str(&s).ok())
}

/// Ce qui a été demandé la dernière fois, sa réponse, quand, et combien d'échecs d'affilée.
type Asked = (Wanted, Result<(), String>, std::time::Instant, u32);

/// L'attente avant de redemander la même chose après `fails` échecs : 30 s, puis le double à
/// chaque fois, 30 min au plus (chaque demande réécrit les hugepages : le noyau compacte la
/// mémoire, un à-coup pour les flux en marche).
fn retry_after(fails: u32) -> std::time::Duration {
    std::time::Duration::from_secs((30u64 << fails.saturating_sub(1).min(6)).min(1800))
}
static LAST: Mutex<Option<Asked>> = Mutex::new(None);

/// Côté Core : obtient du système ce qu'il faut (si ça a changé) ; Err : pourquoi MTL ne
/// pourra pas s'ouvrir.
pub fn prepare(cfg: &HardwareConfig) -> Result<(), String> {
    let mut want = wanted(cfg);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let mut fails = 0;
    if let Some((w, r, at, f)) = last.as_ref() {
        // MTL ouvert : moins de flux (un flux retiré, un format plus petit) ne rend pas les
        // hugepages maintenant, ce qui relancerait le service pour rien ; plus aucun flux en
        // marche : rendues (celles que MTL tient encore le restent, le noyau ne reprend que les
        // libres).
        if r.is_ok() && w.dpdk == want.dpdk && w.hugepages >= want.hugepages && want.hugepages > 0 && super::st2110io::mtl_opened() {
            want.hugepages = w.hugepages;
        }
        // Un échec est redemandé plus tard (le service a pu finir entre-temps), de moins en moins
        // souvent ; aussitôt si la demande change (des flux ajoutés ou retirés).
        if *w == want && (r.is_ok() || at.elapsed() < retry_after(*f)) {
            return r.clone();
        }
        if *w == want {
            fails = *f;
        }
    }
    let r = ask(&want);
    if let Err(e) = &r {
        tracing::warn!("préparation média : {e}");
        fails += 1;
    } else {
        fails = 0;
    }
    *last = Some((want, r.clone(), std::time::Instant::now(), fails));
    r
}

fn ask(want: &Wanted) -> Result<(), String> {
    // Hors d'un serveur installé (développement) : rien à demander, MTL dira ce qui manque.
    if !Path::new("/etc/systemd/system/strata-media.service").exists() {
        return Ok(());
    }
    let current = read_wanted();
    let applied = read_outcome().is_some_and(|o| did(&o, want)) && ddp_in_place(&SysRoot::from_env(), &want.dpdk);
    if current == *want && applied {
        return Ok(());
    }
    // Rien n'est demandé et rien n'a jamais été fait : rien à toucher.
    if *want == Wanted::default() && current == Wanted::default() {
        return Ok(());
    }
    let json = serde_json::to_string_pretty(want).unwrap_or_default();
    std::fs::write(etc(), json).map_err(|e| format!("cannot write {}: {e}", etc().display()))?;
    // Réserver beaucoup de hugepages et rattacher des ports à vfio peut prendre du temps.
    if let Some(e) = super::clock::run_for("systemctl", &["restart", "strata-media"], std::time::Duration::from_secs(90)) {
        // Le bilan dit mieux pourquoi.
        return Err(read_outcome().and_then(|o| o.error).unwrap_or(format!("strata-media: {e}")));
    }
    match read_outcome() {
        Some(o) if o.ok => Ok(()),
        Some(o) => Err(o.error.unwrap_or("the media setup failed".into())),
        None => Err("strata-media gave no outcome".into()),
    }
}

fn cores_file() -> PathBuf {
    etc().with_file_name("cores.json")
}

/// Les interruptions que le service root n'a pas pu déplacer.
pub fn irqs_kept() -> Vec<u32> {
    read_outcome().map(|o| o.irqs_kept).unwrap_or_default()
}

/// Côté Core : demande au service root d'écarter de ces cœurs les interruptions et les
/// tâches de fond du noyau. Faux : pas fait
/// (hors d'un serveur installé, ou des fichiers du système d'avant cette demande).
pub fn free_cores(cores: &[usize]) -> bool {
    if !Path::new("/etc/systemd/system/strata-media.service").exists() {
        return false;
    }
    // Pas en même temps qu'une autre demande.
    let _one = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let file = cores_file();
    if std::fs::write(&file, serde_json::to_string(cores).unwrap_or_default()).is_err() {
        return false;
    }
    let _ = super::clock::run_for("systemctl", &["restart", "strata-media"], std::time::Duration::from_secs(90));
    // Lue, elle n'est plus là.
    let done = !file.exists();
    let _ = std::fs::remove_file(&file);
    done
}

// ---------- MTL Manager (AF_XDP) ----------

/// Le service MTL Manager (posé par l'installateur, avec le programme sous
/// [`MTL_MANAGER_BIN`]). Sans `[Install]` : seul le Core le démarre, en AF_XDP.
pub const MTL_MANAGER_UNIT: &str = "[Unit]\n\
Description=Strata: MTL Manager (ST 2110 by AF_XDP)\n\
\n\
[Service]\n\
Type=exec\n\
ExecStart=/usr/lib/strata/mtl-manager/MtlManager\n\
# Son programme XDP, et ceux de libxdp (des liens vers le système).\n\
Environment=LIBXDP_OBJECT_PATH=/usr/lib/strata/mtl-manager/bpf\n\
# Le dossier du socket (/run/imtl) : à root et au groupe du compte du service seulement.\n\
Group=strata\n\
RuntimeDirectory=imtl\n\
RuntimeDirectoryMode=0750\n\
Restart=on-failure\n\
RestartSec=2\n\
LimitMEMLOCK=infinity\n\
# Programmes XDP (BPF, bpffs de libxdp), règles et files de la carte (ethtool).\n\
CapabilityBoundingSet=CAP_NET_ADMIN CAP_NET_RAW CAP_BPF CAP_PERFMON CAP_SYS_ADMIN CAP_IPC_LOCK CAP_SYS_RESOURCE\n\
NoNewPrivileges=yes\n\
ProtectSystem=full\n\
ProtectHome=yes\n\
PrivateTmp=yes\n";

/// Le programme, copié à root par l'installateur (jamais sous /opt/strata).
pub const MTL_MANAGER_BIN: &str = "/usr/lib/strata/mtl-manager/MtlManager";
const MTL_MANAGER_UNIT_FILE: &str = "/etc/systemd/system/strata-mtl-manager.service";
/// Le socket où libmtl le trouve (`/var/run/imtl/mtl_manager.sock`, /var/run étant /run).
const MTL_MANAGER_SOCK: &str = "/run/imtl/mtl_manager.sock";

pub const MANAGER_MISSING: &str = "the MTL Manager service is not installed (AF_XDP): update Strata Core, or choose the kernel or DPDK mode";
pub const MANAGER_NO_START: &str = "the MTL Manager service does not start (AF_XDP): see systemctl status strata-mtl-manager";
pub const MANAGER_NO_ANSWER: &str = "the MTL Manager service does not answer (AF_XDP): see journalctl -u strata-mtl-manager";

/// Où le chercher (ailleurs pour les essais).
struct Manager {
    unit: PathBuf,
    bin: PathBuf,
    sock: PathBuf,
}

impl Manager {
    fn system() -> Manager {
        Manager { unit: MTL_MANAGER_UNIT_FILE.into(), bin: MTL_MANAGER_BIN.into(), sock: MTL_MANAGER_SOCK.into() }
    }

    fn answers(&self) -> bool {
        std::os::unix::net::UnixStream::connect(&self.sock).is_ok()
    }

    /// Le fait répondre : `start` lance le service (Some : son erreur), puis on attend son socket.
    fn up(&self, start: impl FnOnce() -> Option<String>, wait: std::time::Duration) -> Result<(), String> {
        // Déjà là (lancé par le Core, ou à la main en développement).
        if self.answers() {
            return Ok(());
        }
        if !self.unit.exists() || !self.bin.exists() {
            return Err(MANAGER_MISSING.into());
        }
        if let Some(e) = start() {
            tracing::warn!("strata-mtl-manager : {e}");
            return Err(MANAGER_NO_START.into());
        }
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until {
            if self.answers() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err(MANAGER_NO_ANSWER.into())
    }

    /// Le nôtre tourne-t-il (son socket là, son service posé) ?
    fn ours_running(&self) -> bool {
        self.unit.exists() && self.sock.exists()
    }
}

/// Le dernier échec du démarrage, et quand : redemandé 30 s plus tard au plus tôt.
static MANAGER_FAILED: Mutex<Option<(std::time::Instant, String)>> = Mutex::new(None);
/// Le dernier arrêt demandé : pas plus d'une fois par minute s'il échoue.
static MANAGER_STOPPED: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// AF_XDP : MTL Manager démarré et qui répond, avant d'ouvrir MTL ; Err : pourquoi (en clair).
pub fn mtl_manager_up() -> Result<(), String> {
    let mut failed = MANAGER_FAILED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, e)) = failed.as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(30) {
            return Err(e.clone());
        }
    }
    let start = || super::clock::run_for("systemctl", &["start", "strata-mtl-manager"], std::time::Duration::from_secs(20));
    let r = Manager::system().up(start, std::time::Duration::from_secs(5));
    match &r {
        Ok(()) => tracing::info!("MTL Manager répond (AF_XDP)"),
        Err(e) => tracing::warn!("MTL : {e}"),
    }
    *failed = r.as_ref().err().map(|e| (std::time::Instant::now(), e.clone()));
    r
}

/// Hors AF_XDP : MTL Manager arrêté s'il tourne, pour que les modes Noyau et DPDK restent tels
/// quels (libmtl s'y relie dès qu'il répond et lui confie ses cœurs).
pub fn mtl_manager_down() {
    let m = Manager::system();
    if !m.ours_running() {
        return;
    }
    let mut last = MANAGER_STOPPED.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    *MANAGER_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    match super::clock::run_for("systemctl", &["stop", "strata-mtl-manager"], std::time::Duration::from_secs(20)) {
        None => tracing::info!("MTL Manager arrêté (pas d'AF_XDP)"),
        Some(e) => tracing::warn!("strata-mtl-manager : {e}"),
    }
}

// ---------- Côté root : `strata-core media-setup` ----------

/// Le service `strata-media` (posé par l'installateur).
pub const UNIT: &str = "[Unit]\n\
Description=Strata: hugepages and DPDK ports for ST 2110\n\
Before=strata-core.service\n\
After=systemd-modules-load.service\n\
\n\
[Service]\n\
Type=oneshot\n\
RemainAfterExit=yes\n\
ExecStart=/usr/lib/strata/strata-media-setup media-setup\n\
\n\
[Install]\n\
WantedBy=multi-user.target\n";

/// Applique `/etc/strata/media.json` ; écrit le bilan ; Err si quelque chose a manqué.
pub fn setup(user: &str) -> Result<(), String> {
    let want = read_wanted();
    let sys = SysRoot::from_env();
    let r = setup_in(&sys, &want, user);
    for iface in &want.kernel {
        send_queue(&sys, iface);
    }
    // Une demande vaut une fois : au prochain démarrage du serveur, le Core la refait s'il le faut.
    let asked: Option<Vec<usize>> = std::fs::read_to_string(cores_file()).ok().and_then(|s| serde_json::from_str(&s).ok());
    let _ = std::fs::remove_file(cores_file());
    let irqs_kept = match asked {
        Some(cores) => {
            super::cores::background_aside(&sys.0, &cores);
            super::cores::irqs_aside(&sys.0, &cores)
        }
        None => read_outcome().map(|o| o.irqs_kept).unwrap_or_default(),
    };
    let out = match &r {
        Ok((pages, dpdk)) => Outcome { ok: true, hugepages: *pages, dpdk: dpdk.clone(), error: None, irqs_kept, kernel: want.kernel.clone() },
        Err(e) => Outcome { ok: false, hugepages: sys.hugepages(), dpdk: Vec::new(), error: Some(e.clone()), irqs_kept, kernel: want.kernel.clone() },
    };
    let _ = std::fs::write(outcome_path(), serde_json::to_string_pretty(&out).unwrap_or_default());
    r.map(|(pages, dpdk)| {
        println!("hugepages: {pages} × 2 MB; DPDK: {}", if dpdk.is_empty() { "none".to_string() } else { dpdk.join(", ") });
    })
}

/// `/sys`, `/proc` et `/dev` (sous un autre dossier pour les essais).
struct SysRoot(PathBuf);

impl SysRoot {
    fn from_env() -> SysRoot {
        SysRoot(std::env::var_os("STRATA_SYSTEM_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")))
    }

    fn p(&self, p: &str) -> PathBuf {
        self.0.join(p.trim_start_matches('/'))
    }

    fn read(&self, p: &str) -> Option<String> {
        std::fs::read_to_string(self.p(p)).ok().map(|s| s.trim().to_string())
    }

    fn write(&self, p: &str, v: &str) -> Result<(), String> {
        std::fs::write(self.p(p), v).map_err(|e| format!("{p}: {e}"))
    }

    fn hugepages(&self) -> u64 {
        self.read("/proc/sys/vm/nr_hugepages").and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    fn mem_total(&self) -> u64 {
        self.read("/proc/meminfo")
            .and_then(|m| m.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()))
            .map_or(0, |kb| kb * 1024)
    }

    fn driver(&self, pci: &str) -> Option<String> {
        std::fs::read_link(self.p(&format!("/sys/bus/pci/devices/{pci}/driver"))).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()))
    }
}

/// Les hugepages réservées avant Strata : rendues telles quelles quand on n'en veut plus.
const BASELINE: &str = "/run/strata-media.baseline";

fn setup_in(sys: &SysRoot, want: &Wanted, user: &str) -> Result<(u64, Vec<String>), String> {
    // Les hugepages.
    let now = sys.hugepages();
    let baseline_file = sys.p(BASELINE);
    let baseline: u64 = std::fs::read_to_string(&baseline_file).ok().and_then(|v| v.trim().parse().ok()).unwrap_or_else(|| {
        let _ = std::fs::write(&baseline_file, now.to_string());
        now
    });
    let cap = sys.mem_total() / 2 / PAGE;
    let target = if want.hugepages == 0 { baseline } else { baseline.max(want.hugepages.min(cap.max(1))) };
    if target != now {
        sys.write("/proc/sys/vm/nr_hugepages", &target.to_string())?;
    }
    let got = sys.hugepages();
    if want.hugepages > 0 && got < target {
        return Err(format!("only {got} of the {target} hugepages could be reserved (memory too fragmented: restart the server)"));
    }
    // Les ports DPDK.
    let keep: Vec<&str> = want.dpdk.iter().map(|p| p.pci.as_str()).collect();
    release_others(sys, &keep)?;
    let mut bound = Vec::new();
    if !want.dpdk.is_empty() {
        if std::fs::read_dir(sys.p("/sys/kernel/iommu_groups")).map_or(true, |mut d| d.next().is_none()) {
            return Err("the IOMMU is off: add intel_iommu=on iommu=pt to the kernel command line (GRUB_CMDLINE_LINUX in /etc/default/grub, then update-grub; in a VM: the vIOMMU and intel_iommu=on without iommu=pt) and restart the server".into());
        }
        ice_ddp(sys, &want.dpdk)?;
        let _ = super::clock::run("modprobe", &["vfio-pci"]);
        let main = default_route_ifaces(sys);
        for p in &want.dpdk {
            bind_vfio(sys, p, &main)?;
            give_group(sys, &p.pci, user)?;
            bound.push(format!("{} ({})", p.iface, p.pci));
        }
    }
    Ok((got, bound))
}

/// La file d'envoi de la carte, en paquets (20 ms de HD).
const SEND_RING: u32 = 4096;
/// Ce que Linux y laisse toujours entrer, en octets (BQL : sinon une demi-milliseconde ou moins).
const SEND_BYTES: u64 = 4 * 1024 * 1024;

/// La file d'envoi d'après `ethtool -g` : la plus longue possible, et l'actuelle.
fn send_ring(text: &str) -> Option<(u32, u32)> {
    let mut tx = text.lines().filter_map(|l| l.trim().strip_prefix("TX:")?.trim().parse().ok());
    Some((tx.next()?, tx.next()?))
}

/// La carte continue d'envoyer quand Linux tarde à reprendre les paquets partis : sa file, courte
/// au départ, se remplissait et l'image en cours s'arrêtait un instant. Ce qui manque (une carte
/// sans ce réglage) n'empêche rien.
fn send_queue(sys: &SysRoot, iface: &str) {
    if !super::ip::valid_name(iface) || !sys.p(&format!("/sys/class/net/{iface}/device")).exists() {
        return;
    }
    let ring = std::process::Command::new("ethtool").args(["-g", iface]).env("LC_ALL", "C").output().ok();
    if let Some((max, now)) = ring.and_then(|o| send_ring(&String::from_utf8_lossy(&o.stdout))) {
        let want = max.min(SEND_RING);
        // La changer coupe le port un instant : seulement s'il le faut.
        if now < want {
            if let Some(e) = super::clock::run("ethtool", &["-G", iface, "tx", &want.to_string()]) {
                println!("{iface}: transmit ring left at {now}: {e}");
            }
        }
    }
    for q in std::fs::read_dir(sys.p(&format!("/sys/class/net/{iface}/queues"))).into_iter().flatten().flatten() {
        let least = q.path().join("byte_queue_limits/limit_min");
        if least.exists() {
            let _ = std::fs::write(least, SEND_BYTES.to_string());
        }
    }
}

/// Une Intel E8xx (pilote ice) : identifiants PCI des E810, E822/E823 et E830.
fn is_ice(sys: &SysRoot, pci: &str) -> bool {
    let id = |f: &str| sys.read(&format!("/sys/bus/pci/devices/{pci}/{f}")).and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok());
    id("vendor") == Some(0x8086) && id("device").is_some_and(|d| matches!(d, 0x1591..=0x159b | 0x124c..=0x124f | 0x151d | 0x188a..=0x1899 | 0x579c..=0x579f))
}

const DDP: &str = "/lib/firmware/intel/ice/ddp";
const DDP_UPDATES: &str = "/lib/firmware/updates/intel/ice/ddp";

/// Le paquet DDP lisible par DPDK, ou rien à en faire (pas de E8xx en DPDK).
fn ddp_in_place(sys: &SysRoot, ports: &[DpdkPort]) -> bool {
    !ports.iter().any(|p| is_ice(sys, &p.pci))
        || [format!("{DDP_UPDATES}/ice.pkg"), format!("{DDP}/ice.pkg")].iter().any(|p| std::fs::metadata(sys.p(p)).is_ok_and(|m| m.len() > 0))
}

/// Le paquet DDP d'une Intel E8xx, sans lequel le pilote DPDK refuse la carte. Ubuntu ne le livre
/// que compressé (`ice.pkg.zst`, `.xz`) : DPDK ne le lit pas ainsi. Il est décompressé dans
/// `/lib/firmware/updates` (une mise à jour de linux-firmware ne l'écrase pas).
fn ice_ddp(sys: &SysRoot, ports: &[DpdkPort]) -> Result<(), String> {
    if ddp_in_place(sys, ports) {
        return Ok(());
    }
    let out = sys.p(&format!("{DDP_UPDATES}/ice.pkg"));
    for (ext, tool) in [("zst", "zstd"), ("xz", "xz")] {
        for dir in [DDP_UPDATES, DDP] {
            let packed = sys.p(&format!("{dir}/ice.pkg.{ext}"));
            if !packed.exists() {
                continue;
            }
            // Le vrai fichier : `ice.pkg.zst` est un lien, que zstd refuse (« is a symbolic link »).
            let real = std::fs::canonicalize(&packed).unwrap_or_else(|_| packed.clone());
            let data = std::process::Command::new(tool)
                .args(["-dc"])
                .arg(&real)
                .output()
                .map_err(|e| format!("Intel E810: cannot unpack its DDP package {} ({tool}: {e})", packed.display()))?;
            if !data.status.success() || data.stdout.is_empty() {
                return Err(format!("Intel E810: cannot unpack its DDP package {}", packed.display()));
            }
            if let Some(d) = out.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            std::fs::write(&out, &data.stdout).map_err(|e| format!("{}: {e}", out.display()))?;
            return Ok(());
        }
    }
    Err(format!("Intel E810: its DDP package is missing ({DDP}/ice.pkg): install linux-firmware"))
}

fn valid_pci(pci: &str) -> bool {
    let b = pci.as_bytes();
    b.len() == 12 && b[4] == b':' && b[7] == b':' && b[10] == b'.' && pci.chars().enumerate().all(|(i, c)| [4, 7, 10].contains(&i) || c.is_ascii_hexdigit())
}

/// Ethernet (classe PCI 0x02).
fn is_ethernet(sys: &SysRoot, pci: &str) -> bool {
    sys.read(&format!("/sys/bus/pci/devices/{pci}/class")).is_some_and(|c| c.starts_with("0x02"))
}

/// Les ports qui portent une route par défaut. Le seul qui la porte n'est jamais passé en DPDK (le
/// serveur ne répondrait plus) ; une passerelle donnée aussi au port média ne compte pas tant que
/// l'administration en a une.
fn default_route_ifaces(sys: &SysRoot) -> Vec<String> {
    let Some(table) = sys.read("/proc/net/route") else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for l in table.lines().skip(1) {
        let mut f = l.split_whitespace();
        if let (Some(iface), Some("00000000")) = (f.next(), f.next()) {
            if !out.iter().any(|o| o == iface) {
                out.push(iface.to_string());
            }
        }
    }
    out
}

fn bind_vfio(sys: &SysRoot, p: &DpdkPort, main: &[String]) -> Result<(), String> {
    if !valid_pci(&p.pci) || !is_ethernet(sys, &p.pci) {
        return Err(format!("{}: not a network port", p.pci));
    }
    if sys.driver(&p.pci).as_deref() == Some("vfio-pci") {
        return Ok(());
    }
    // Le port tient-il seul la route par défaut ?
    let mine = |m: &String| sys.p(&format!("/sys/bus/pci/devices/{}/net/{m}", p.pci)).exists();
    if !main.is_empty() && main.iter().all(mine) {
        return Err(format!("{} carries the server's default route: it cannot go to DPDK", p.iface));
    }
    let dev = format!("/sys/bus/pci/devices/{}", p.pci);
    sys.write(&format!("{dev}/driver_override"), "vfio-pci")?;
    if sys.driver(&p.pci).is_some() {
        sys.write(&format!("{dev}/driver/unbind"), &p.pci)?;
    }
    sys.write("/sys/bus/pci/drivers_probe", &p.pci)?;
    match sys.driver(&p.pci).as_deref() {
        Some("vfio-pci") => Ok(()),
        _ => Err(format!("{}: vfio-pci did not take it", p.iface)),
    }
}

/// Le groupe VFIO du port au compte du service.
fn give_group(sys: &SysRoot, pci: &str, user: &str) -> Result<(), String> {
    let group = std::fs::read_link(sys.p(&format!("/sys/bus/pci/devices/{pci}/iommu_group")))
        .ok()
        .and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned()));
    let Some(g) = group else { return Err(format!("{pci}: no IOMMU group")) };
    let node = sys.p(&format!("/dev/vfio/{g}"));
    if sys.0 == Path::new("/") {
        if let Some(e) = super::clock::run("chown", &[user, &node.display().to_string()]) {
            return Err(format!("{}: {e}", node.display()));
        }
    }
    Ok(())
}

/// Rend au noyau les ports que Strata avait passés en DPDK et qu'on ne veut plus.
fn release_others(sys: &SysRoot, keep: &[&str]) -> Result<(), String> {
    let Ok(dir) = std::fs::read_dir(sys.p("/sys/bus/pci/devices")) else { return Ok(()) };
    for d in dir.flatten() {
        let pci = d.file_name().to_string_lossy().into_owned();
        if keep.contains(&pci.as_str()) || !is_ethernet(sys, &pci) {
            continue;
        }
        let dev = format!("/sys/bus/pci/devices/{pci}");
        if sys.read(&format!("{dev}/driver_override")).as_deref() != Some("vfio-pci") {
            continue;
        }
        sys.write(&format!("{dev}/driver_override"), "\n")?;
        if sys.driver(&pci).is_some() {
            sys.write(&format!("{dev}/driver/unbind"), &pci)?;
        }
        sys.write("/sys/bus/pci/drivers_probe", &pci)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_e810_ddp_package_is_unpacked_for_dpdk() {
        let dir = std::env::temp_dir().join(format!("strata-ddp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sys = SysRoot(dir.clone());
        let dev = dir.join("sys/bus/pci/devices/0000:01:00.0");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("vendor"), "0x8086\n").unwrap();
        std::fs::write(dev.join("device"), "0x159b\n").unwrap();
        let port = [DpdkPort { iface: "enp1s0f0np0".into(), pci: "0000:01:00.0".into() }];
        assert!(ice_ddp(&sys, &port).unwrap_err().contains("DDP package is missing"));
        let ddp = dir.join(DDP.trim_start_matches('/'));
        std::fs::create_dir_all(&ddp).unwrap();
        std::fs::write(ddp.join("ice.pkg"), b"pkg").unwrap();
        assert!(ice_ddp(&sys, &port).is_ok());
        std::fs::write(dev.join("device"), "0x1572\n").unwrap();
        std::fs::remove_file(ddp.join("ice.pkg")).unwrap();
        assert!(ice_ddp(&sys, &port).is_ok(), "not an E8xx: nothing to do");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_e810_vf_needs_no_ddp_package() {
        let dir = std::env::temp_dir().join(format!("strata-vf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sys = SysRoot(dir.clone());
        let dev = dir.join("sys/bus/pci/devices/0000:06:10.0");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("vendor"), "0x8086\n").unwrap();
        std::fs::write(dev.join("device"), "0x1889\n").unwrap();
        // Une VF (iavf) : pas le pilote ice, pas de paquet DDP.
        assert!(pci_vf(&sys, "0000:06:10.0"));
        assert!(!is_ice(&sys, "0000:06:10.0"));
        let port = [DpdkPort { iface: "enp6s16".into(), pci: "0000:06:10.0".into() }];
        assert!(ddp_in_place(&sys, &port) && ice_ddp(&sys, &port).is_ok());
        let n = dpdk_nic("enp6s16", "0000:06:10".into(), 0, net::pci_model("0x8086", "0x1889"), None);
        assert_eq!(n.model.as_deref(), Some("Intel E810 (VF)"));
        // La carte elle-même (PF) : pas une VF ; côté hôte, une VF a son `physfn`.
        std::fs::write(dev.join("device"), "0x159b\n").unwrap();
        assert!(!pci_vf(&sys, "0000:06:10.0") && is_ice(&sys, "0000:06:10.0"));
        std::fs::create_dir_all(dev.join("physfn")).unwrap();
        assert!(pci_vf(&sys, "0000:06:10.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_setup_is_asked_again_less_and_less_often() {
        let s = |f| retry_after(f).as_secs();
        assert_eq!((s(1), s(2), s(3), s(6), s(7), s(30)), (30, 60, 120, 960, 1800, 1800));
    }

    #[test]
    fn mtl_manager_is_started_then_waited_for() {
        let dir = std::env::temp_dir().join(format!("strata-mtlm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let m = Manager { unit: dir.join("strata-mtl-manager.service"), bin: dir.join("MtlManager"), sock: dir.join("mtl_manager.sock") };
        let wait = std::time::Duration::from_millis(300);
        // Pas posé : le dire, sans rien lancer.
        assert_eq!(m.up(|| panic!("started"), wait).unwrap_err(), MANAGER_MISSING);
        std::fs::write(&m.unit, MTL_MANAGER_UNIT).unwrap();
        assert_eq!(m.up(|| panic!("started"), wait).unwrap_err(), MANAGER_MISSING);
        std::fs::write(&m.bin, b"").unwrap();
        assert!(!m.ours_running());
        // Le service refusé (polkit, unité absente pour systemd).
        assert_eq!(m.up(|| Some("exit status 5".into()), wait).unwrap_err(), MANAGER_NO_START);
        // Démarré, mais son socket ne répond pas.
        assert_eq!(m.up(|| None, wait).unwrap_err(), MANAGER_NO_ANSWER);
        // Démarré : son socket répond.
        let sock = m.sock.clone();
        let r = m.up(
            move || {
                let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
                std::thread::spawn(move || drop(l.accept()));
                None
            },
            wait,
        );
        assert!(r.is_ok() && m.ours_running());
        // Déjà là : rien de relancé.
        std::fs::remove_file(&m.sock).unwrap();
        let _l = std::os::unix::net::UnixListener::bind(&m.sock).unwrap();
        assert!(m.up(|| panic!("started again"), wait).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mtl_manager_unit_runs_only_when_asked() {
        let u = MTL_MANAGER_UNIT;
        // Jamais au démarrage du serveur : seul le Core le démarre (AF_XDP).
        assert!(!u.contains("[Install]") && !u.contains("WantedBy"));
        assert!(u.contains(&format!("ExecStart={MTL_MANAGER_BIN}\n")) && MTL_MANAGER_BIN.starts_with("/usr/lib/strata/"));
        // Le socket au seul compte du service (et root).
        assert!(u.contains("Group=strata\n") && u.contains("RuntimeDirectory=imtl\n") && u.contains("RuntimeDirectoryMode=0750\n"));
        assert!(u.contains("LIBXDP_OBJECT_PATH=/usr/lib/strata/mtl-manager/bpf\n"));
        assert!(u.contains("CAP_BPF") && u.contains("CAP_NET_ADMIN"));
    }

    #[test]
    fn a_pci_path_name_gives_its_address() {
        assert_eq!(pci_of_name("enp1s0f0np0").as_deref(), Some("0000:01:00.0"));
        assert_eq!(pci_of_name("enp1s0f1np1").as_deref(), Some("0000:01:00.1"));
        assert_eq!(pci_of_name("enp6s16f0np0").as_deref(), Some("0000:06:10.0"));
        assert_eq!(pci_of_name("enp175s0f1").as_deref(), Some("0000:af:00.1"));
        assert_eq!(pci_of_name("enp6s18").as_deref(), Some("0000:06:12.0"));
        assert_eq!(pci_of_name("enP2p3s0").as_deref(), Some("0002:03:00.0"));
        for other in ["eno1", "ens1f0", "eth0", "enx3cecef100001", "wlp2s0", "enp", "enps0"] {
            assert_eq!(pci_of_name(other), None, "{other}");
        }
    }

    #[test]
    fn mtl_keeps_its_port_and_memory_for_the_ptp_in_dpdk() {
        use super::super::{MediaIo, NetworkRoles};
        let cfg = |io: MediaIo, ptp: &str| HardwareConfig {
            network: NetworkRoles { media_io: io, media1: "enp1s0f0np0".into(), ptp: ptp.into(), ..Default::default() },
            ..Default::default()
        };
        // DPDK, PTP sur le port média, aucun flux : sa mémoire de base reste (MTL ouvert pour le PTP).
        assert!(wanted(&cfg(MediaIo::Dpdk, "enp1s0f0np0")).hugepages >= 1024);
        // Le PTP ailleurs, ou un autre mode : rien sans flux.
        assert_eq!(wanted(&cfg(MediaIo::Dpdk, "eno1")), Wanted::default());
        assert_eq!(wanted(&cfg(MediaIo::Kernel, "enp1s0f0np0")), Wanted::default());
        assert_eq!(wanted(&cfg(MediaIo::AfXdp, "enp1s0f0np0")), Wanted::default());
    }

    #[test]
    fn a_dpdk_port_stays_under_its_card() {
        let n = dpdk_nic("enp1s0f0np0", "0000:01:00".into(), 0, net::pci_model("0x8086", "0x159b"), Some("10.1.1.200/24".into()));
        assert!(n.dpdk && n.up.is_none(), "no link said: the kernel no longer sees it");
        assert_eq!((n.model.as_deref(), n.pci.as_deref(), n.port), (Some("Intel E810"), Some("0000:01:00"), Some(0)));
        assert_eq!(n.ipv4, ["10.1.1.200/24"]);
    }

    #[test]
    fn pci_addresses_are_checked() {
        assert!(valid_pci("0000:af:00.0"));
        assert!(!valid_pci("0000:af:00"));
        assert!(!valid_pci("../../../x.0"));
    }

    #[test]
    fn the_card_keeps_sending_when_linux_is_late() {
        let e810 = "Ring parameters for enp1s0f0np0:\nPre-set maximums:\nRX:\t\t8160\nRX Mini:\tn/a\nTX:\t\t8160\nTX push buff len:\tn/a\nCurrent hardware settings:\nRX:\t\t2048\nTX:\t\t256\n";
        assert_eq!(send_ring(e810), Some((8160, 256)));
        assert_eq!(send_ring("netlink error: Operation not supported\n"), None);
        // Le bilan d'un service d'avant ce réglage : à redemander.
        let want = Wanted { hugepages: 1280, kernel: vec!["ens2f0".into()], ..Default::default() };
        let old: Outcome = serde_json::from_str(r#"{"ok":true,"hugepages":1280,"error":null}"#).unwrap();
        assert!(!did(&old, &want) && did(&old, &Wanted { kernel: vec![], ..want.clone() }));
        assert!(did(&Outcome { kernel: want.kernel.clone(), ..old }, &want));
        let dir = std::env::temp_dir().join(format!("strata-queue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let least = |i: &str, q: &str| dir.join(format!("sys/class/net/{i}/queues/{q}/byte_queue_limits/limit_min"));
        for (i, q) in [("strata-t0", "tx-0"), ("strata-t0", "tx-1"), ("strata-v0", "tx-0")] {
            std::fs::create_dir_all(least(i, q).parent().unwrap()).unwrap();
            std::fs::write(least(i, q), "0\n").unwrap();
        }
        // Une vraie carte, et une interface virtuelle.
        std::fs::create_dir_all(dir.join("sys/class/net/strata-t0/device")).unwrap();
        std::fs::create_dir_all(dir.join("sys/class/net/strata-t0/queues/rx-0")).unwrap();
        let sys = SysRoot(dir.clone());
        for i in ["strata-t0", "strata-v0", "../strata-t0"] {
            send_queue(&sys, i);
        }
        let now = |i, q| std::fs::read_to_string(least(i, q)).unwrap();
        assert_eq!((now("strata-t0", "tx-0").as_str(), now("strata-t0", "tx-1").as_str()), ("4194304", "4194304"));
        assert_eq!(now("strata-v0", "tx-0"), "0\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hugepages_follow_the_flows_and_are_capped() {
        let dir = std::env::temp_dir().join(format!("strata-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("proc/sys/vm")).unwrap();
        std::fs::create_dir_all(dir.join("run")).unwrap();
        std::fs::write(dir.join("proc/sys/vm/nr_hugepages"), "16\n").unwrap();
        // 4 Go de mémoire : 1024 pages au plus.
        std::fs::write(dir.join("proc/meminfo"), "MemTotal:        4194304 kB\n").unwrap();
        let sys = SysRoot(dir.clone());
        let (got, _) = setup_in(&sys, &Wanted { hugepages: 2048, ..Default::default() }, "strata").unwrap();
        assert_eq!(got, 1024);
        // Plus rien de demandé : on rend ce qu'il y avait avant.
        let (got, _) = setup_in(&sys, &Wanted::default(), "strata").unwrap();
        assert_eq!(got, 16);
        // Sans IOMMU, le DPDK est refusé avec la marche à suivre.
        let e = setup_in(
            &sys,
            &Wanted { hugepages: 512, dpdk: vec![DpdkPort { iface: "ens1f0".into(), pci: "0000:af:00.0".into() }], ..Default::default() },
            "strata",
        )
        .unwrap_err();
        assert!(e.contains("intel_iommu=on"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
