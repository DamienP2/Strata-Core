//! L'horloge du site (Réglages › Matériel › Horloge) : la cadence maison, d'où le serveur prend
//! l'heure, le timecode maison, et un bilan.
//!
//! - **L'heure** : un seul service la règle, chrony, sur une seule source : le PTP ou le NTP.
//!   Avec le PTP, chrony suit l'horloge de la carte réseau PTP (tenue par ptp4l, en TAI) ; les
//!   serveurs NTP sont seulement mesurés (noselect), même le PTP perdu : l'heure continue alors sur
//!   sa lancée, comme celle des autres appareils du réseau. Les serveurs NTP d'Ubuntu sont retirés
//!   par le fichier principal de chrony de Strata (posé par l'installateur), où l'heure saute plutôt
//!   que de glisser au-delà de 0,5 s. Avec le NTP, il suit les serveurs NTP. phc2sys ne règle pas l'horloge lui-même : il mesure l'horloge de la carte
//!   contre celle du système et donne ses mesures à chrony, seulement une fois ptp4l synchronisé
//!   (`-w`). Lue directement par chrony, l'horloge de la carte l'était aussi avant : à l'heure du
//!   démarrage (l'UTC, pas encore le TAI du grandmaster) puis réglée par à-coups ; chrony faisait
//!   sauter ou glisser l'heure du serveur d'autant, jusqu'à 8 % trop vite, une à deux minutes, et
//!   MTL, cadencé sur elle, perdait des paquets. Un phc2sys qui règle l'horloge lui-même est
//!   signalé dans le bilan.
//! - **Les fichiers** : le Core écrit `/etc/chrony/conf.d/strata.conf`, et pour le PTP
//!   `/etc/strata/ptp4l.conf` et le service `strata-ptp4l`, puis relance ce qu'il faut.
//!   Sans les droits (l'installateur les donnera), il le dit, et les fichiers restent lisibles dans
//!   l'interface et dans `<données>/clock/`. `STRATA_SYSTEM_ROOT` : écrire ailleurs qu'à la racine
//!   (essais), sans rien relancer.
//! - **Le timecode maison** : `strata_core::timecode`, à partir de l'heure du serveur.
//! - **Le bilan** : l'heure suit-elle le PTP, les REF des cartes sont-elles verrouillées et à la
//!   cadence maison, le timecode des entrées SDI est-il celui de la maison.
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use strata_core::timecode::{house_timecode, HouseClock, TcRate, Timecode};

use super::{capture, decklink, net, playout, sync::SyncStatus, HardwareConfig};

/// D'où le serveur prend l'heure.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TimeSource {
    /// Le PTP seulement (l'horloge de la carte réseau PTP) ; les serveurs NTP sont mesurés.
    #[default]
    Ptp,
    /// Les serveurs NTP seulement.
    Ntp,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ClockSettings {
    pub source: TimeSource,
    /// Les serveurs NTP (le leader en sert souvent un), dans l'ordre.
    pub ntp_servers: Vec<String>,
    /// La cadence et le timecode maison.
    pub house: HouseClock,
}

fn valid_host(h: &str) -> bool {
    h.parse::<IpAddr>().is_ok()
        || (h.len() <= 253
            && h.split('.').all(|l| {
                !l.is_empty()
                    && l.len() <= 63
                    && !l.starts_with('-')
                    && !l.ends_with('-')
                    && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            }))
}

impl ClockSettings {
    pub fn check(&mut self) -> Result<(), String> {
        let mut servers: Vec<String> = Vec::new();
        for s in &self.ntp_servers {
            let s = s.trim().to_ascii_lowercase();
            if s.is_empty() || servers.contains(&s) {
                continue;
            }
            if !valid_host(&s) {
                return Err(format!("not an NTP server: {s}"));
            }
            servers.push(s);
        }
        if servers.len() > 8 {
            return Err("at most 8 NTP servers".into());
        }
        self.ntp_servers = servers;
        let jam = self.house.daily_jam.trim();
        let ok = jam
            .split_once(':')
            .is_some_and(|(h, m)| h.len() == 2 && m.len() == 2 && h.parse::<u8>().is_ok_and(|h| h < 24) && m.parse::<u8>().is_ok_and(|m| m < 60));
        if !ok {
            return Err("the daily jam is written HH:MM".into());
        }
        self.house.daily_jam = jam.to_string();
        if self.house.fixed_minutes.abs() > 24 * 60 {
            return Err("the timecode offset is out of range".into());
        }
        Ok(())
    }
}

// ---------- Les fichiers du système ----------

/// Ce que le Core écrit pour que le système tienne l'heure comme réglé.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemFiles {
    /// `/etc/chrony/conf.d/strata.conf`.
    pub chrony: String,
    /// `/etc/strata/ptp4l.conf` (None : pas de PTP).
    pub ptp4l: Option<String>,
    /// `/etc/systemd/system/strata-ptp4l.service` (toujours le même).
    pub ptp4l_unit: Option<String>,
    /// La carte PTP et son horloge matérielle.
    pub ptp_interface: Option<String>,
    pub phc: Option<String>,
    /// `/etc/strata/phc2sys.env` : les options de phc2sys (None : chrony lit l'horloge de la carte
    /// lui-même, ou pas de PTP).
    pub phc2sys: Option<String>,
}

const CHRONY: &str = "etc/chrony/conf.d/strata.conf";
const PTP4L: &str = "etc/strata/ptp4l.conf";
const UNIT: &str = "etc/systemd/system/strata-ptp4l.service";
const PHC2SYS: &str = "etc/strata/phc2sys.env";
const CHRONY_MAIN_PATH: &str = "etc/chrony/strata-main.conf";
const DEFAULT_CHRONY: &str = "etc/default/chrony";

/// Le fichier principal de chrony de Strata (posé par l'installateur, lu par chronyd avec `-f`
/// dans `/etc/default/chrony`) : celui d'Ubuntu sans ses serveurs NTP (le pool, ceux du DHCP),
/// qui régleraient l'heure à la place du PTP (au démarrage, le PTP perdu), et l'heure qui saute
/// plutôt que de glisser.
pub const CHRONY_MAIN: &str = "# Strata Core : le fichier principal de chrony (posé par l'installateur, lu avec -f dans\n\
# /etc/default/chrony). Les sources de l'heure sont dans conf.d/strata.conf, écrit par le Core\n\
# (Réglages › Matériel › Synchro). Pas de serveurs NTP ici : l'heure vient du PTP ou du NTP,\n\
# l'un ou l'autre, comme réglé dans le Core.\n\
confdir /etc/chrony/conf.d\n\
keyfile /etc/chrony/chrony.keys\n\
driftfile /var/lib/chrony/chrony.drift\n\
ntsdumpdir /var/lib/chrony\n\
logdir /var/log/chrony\n\
maxupdateskew 100.0\n\
rtcsync\n\
# Plus de 0,5 s d'écart, à tout moment : l'heure saute. Rattrapée en glissant (jusqu'à 8 % trop\n\
# vite), elle ferait couper les flux ST 2110 pendant des minutes.\n\
makestep 0.5 -1\n\
leapsectz right/UTC\n";

/// chronyd lit le fichier principal de Strata (installateur assez récent) : seuls les serveurs
/// NTP du Core existent, le Core décide s'ils règlent l'heure.
fn chrony_main_installed() -> bool {
    let root = system_root().0;
    root.join(CHRONY_MAIN_PATH).exists()
        && std::fs::read_to_string(root.join(DEFAULT_CHRONY))
            .is_ok_and(|t| t.lines().any(|l| l.trim_start().starts_with("DAEMON_OPTS") && l.contains("strata-main.conf")))
}

/// Ce que la machine a de posé : le service phc2sys, le fichier principal de chrony de Strata,
/// l'horloge de l'hôte (ptp_kvm, dans une VM).
#[derive(Clone, Debug)]
pub(crate) struct Host {
    pub phc2sys: bool,
    pub main: bool,
    pub kvm: Option<String>,
}

impl Host {
    fn now() -> Host {
        Host { phc2sys: phc2sys_installed(), main: chrony_main_installed(), kvm: super::ptp_kvm::device() }
    }
}
const PHC2SYS_UNIT_PATH: &str = "etc/systemd/system/strata-phc2sys.service";

/// Le service phc2sys de Strata (posé par l'installateur) : lancé et relancé avec ptp4l, il donne
/// à chrony l'écart entre l'horloge de la carte PTP et celle du système, une fois ptp4l
/// synchronisé ; il ne règle rien lui-même.
pub const PHC2SYS_UNIT: &str = "[Unit]\n\
Description=Strata Core : PTP vers chrony (phc2sys, après la synchro de ptp4l)\n\
After=strata-ptp4l.service\n\
PartOf=strata-ptp4l.service\n\
ConditionPathExists=/etc/strata/phc2sys.env\n\
\n\
[Service]\n\
EnvironmentFile=/etc/strata/phc2sys.env\n\
ExecStart=/usr/sbin/phc2sys $PHC2SYS_ARGS\n\
Restart=always\n\
RestartSec=2\n\
\n\
[Install]\n\
WantedBy=strata-ptp4l.service\n";

/// Le service phc2sys est posé (par un installateur assez récent).
fn phc2sys_installed() -> bool {
    system_root().0.join(PHC2SYS_UNIT_PATH).exists()
}

/// Le service ptp4l de Strata : toujours là (posé par l'installateur), il ne démarre que si ses
/// réglages existent ; le Core le relance ou l'arrête (droits donnés par l'installateur, polkit).
pub const PTP4L_UNIT: &str = "[Unit]\n\
Description=Strata Core : PTP (ptp4l, ST 2059-2)\n\
After=network-online.target\n\
Wants=network-online.target\n\
ConditionPathExists=/etc/strata/ptp4l.conf\n\
\n\
[Service]\n\
ExecStart=/usr/sbin/ptp4l -f /etc/strata/ptp4l.conf\n\
Restart=always\n\
RestartSec=2\n\
\n\
[Install]\n\
WantedBy=multi-user.target\n";

pub fn files(cfg: &HardwareConfig) -> SystemFiles {
    files_with(cfg, Host::now(), net::phc_of)
}

/// `host.phc2sys` : le service phc2sys est posé ; sans lui, chrony lit l'horloge de la carte
/// lui-même. `host.main` : chronyd lit le fichier principal de Strata (pas d'autres serveurs NTP
/// que ceux écrits ici).
/// `phc_of` : l'horloge matérielle d'une carte réseau (`ptp0`).
fn files_with(cfg: &HardwareConfig, host: Host, phc_of: fn(&str) -> Option<String>) -> SystemFiles {
    let phc2sys = host.phc2sys;
    let c = &cfg.clock;
    let p = &cfg.ptp;
    // Dès qu'une carte a le rôle PTP, le PTP est écouté : il tient l'heure (source PTP), ou il est
    // seulement mesuré contre l'heure du serveur (source NTP), pour voir un grandmaster qui dérive.
    // L'hôte tient le PTP (ptp_kvm) : pas de carte PTP ici.
    let kvm = super::ptp_kvm::chosen(cfg);
    let iface = Some(cfg.network.ptp.trim()).filter(|i| !i.is_empty() && !kvm).map(str::to_string);
    let phc = iface.as_deref().and_then(phc_of);
    let leads = c.source == TimeSource::Ptp;
    // L'horodatage : par la carte (sa propre horloge) quand elle en a une, sinon par le système.
    // Mesuré seulement : toujours par le système, l'horloge comparée est alors celle du serveur.
    let hardware = leads
        && match p.timestamping {
            super::PtpStamping::Hardware => true,
            super::PtpStamping::Software => false,
            super::PtpStamping::Auto => phc.is_some(),
        };
    let mut chrony = String::from(
        "# Strata Core : l'heure du serveur (Réglages › Matériel › Horloge).\n# Écrit par le Core : modifiez les réglages plutôt que ce fichier.\n",
    );
    let mut phc2sys_env = None;
    // chrony a le PTP pour source (une ligne refclock).
    let mut ptp_ref = true;
    // DPDK, le port PTP est un port média : MTL tient le PTP (le noyau ne voit plus le port), le
    // Core donne son heure à chrony par la mémoire partagée 2 (ouverte au compte du Core : 0666).
    let mtl = super::mtl_ptp::by_mtl(cfg);
    let kvm_dev = host.kvm.clone().unwrap_or_else(|| super::ptp_kvm::LINK.to_string());
    match (&iface, &phc) {
        // L'hôte tient le PTP (ptp4l et phc2sys sur sa carte) : son heure (UTC), lue par ptp_kvm.
        _ if kvm && leads => chrony.push_str(&format!(
            "\n# PTP d'abord, tant qu'il répond : tenu par l'hôte, son heure (UTC) lue par ptp_kvm. « trust » : le\n# NTP ne peut pas l'écarter, même s'il ne donne pas la même heure.\nrefclock PHC {kvm_dev} poll 0 dpoll -2 trust prefer refid PTP\n"
        )),
        _ if kvm => {
            ptp_ref = false;
            chrony.push_str("\n# PTP : tenu par l'hôte (ptp_kvm), il ne tient pas l'heure.\n");
        }
        (Some(i), _) if mtl && leads => chrony.push_str(&format!(
            "\n# PTP d'abord, tant qu'il répond : tenu par MTL sur {i} (DPDK), l'heure de la carte (− {} s pour\n# l'UTC) donnée par le Core une fois le PTP calé, par la mémoire partagée 2. « trust » : le NTP ne\n# peut pas l'écarter, même s'il ne donne pas la même heure.\nrefclock SHM 2:perm=0666 poll 0 dpoll -2 precision 1e-7 trust prefer refid PTP\n",
            p.tai_offset
        )),
        (Some(i), _) if mtl => {
            ptp_ref = false;
            chrony.push_str(&format!("\n# PTP : tenu par MTL sur {i} (DPDK) et mesuré, il ne tient pas l'heure.\n"));
        }
        (Some(i), Some(_)) if hardware && phc2sys => {
            chrony.push_str(&format!(
                "\n# PTP d'abord, tant qu'il répond : l'horloge de {i}, tenue par ptp4l (domaine {}), mesurée par\n# phc2sys une fois ptp4l synchronisé (− {} s pour l'UTC), par la mémoire partagée 2. « trust » : le\n# NTP ne peut pas l'écarter, même s'il ne donne pas la même heure.\nrefclock SHM 2 poll 0 dpoll -2 precision 1e-7 trust prefer refid PTP\n",
                p.domain, p.tai_offset
            ));
            phc2sys_env = Some(format!(
                "# Strata Core : phc2sys (Réglages › Matériel › Horloge). Écrit par le Core.\n# Attend que ptp4l soit synchronisé (-w), puis donne à chrony (mémoire partagée 2) l'écart entre\n# l'horloge de {i} (TAI) et celle du système (UTC : -O).\nPHC2SYS_ARGS=-s {i} -c CLOCK_REALTIME -E ntpshm -M 2 -w -n {} -O -{} -R 4\n",
                p.domain, p.tai_offset
            ));
        }
        (Some(i), Some(ph)) if hardware => {
            chrony.push_str(&format!(
                "\n# PTP d'abord, tant qu'il répond : l'horloge de {i}, tenue par ptp4l (domaine {}), est en TAI ;\n# − {} s pour l'UTC. « trust » : le NTP ne peut pas l'écarter, même s'il ne donne pas la même heure.\nrefclock PHC /dev/{ph} poll 0 dpoll -2 offset -{} trust prefer refid PTP\n",
                p.domain, p.tai_offset, p.tai_offset
            ));
        }
        (Some(i), _) if !leads => {
            ptp_ref = false;
            chrony.push_str(&format!("\n# PTP : écouté sur {i} et mesuré contre l'heure du serveur, il ne la tient pas.\n"));
        }
        (Some(i), _) if !hardware => chrony.push_str(&format!(
            "\n# PTP d'abord, tant qu'il répond : horodaté par le système sur {i} (pas d'horloge sur la carte),\n# ptp4l (domaine {}) donne ses mesures par la mémoire partagée 2. « trust » : le NTP ne peut pas\n# l'écarter, même s'il ne donne pas la même heure.\nrefclock SHM 2 poll 2 precision 1e-5 trust prefer refid PTP\n",
            p.domain
        )),
        (Some(i), _) => {
            ptp_ref = false;
            chrony.push_str(&format!("\n# PTP : {i} n'a pas d'horloge matérielle, le PTP ne peut pas tenir l'heure.\n"));
        }
        (None, _) => {
            ptp_ref = false;
            if c.source == TimeSource::Ptp {
                chrony.push_str("\n# PTP : aucune carte réseau n'a le rôle PTP (Réglages › Matériel › Réseau).\n");
            }
        }
    }
    // L'un ou l'autre : avec le PTP, le NTP est seulement mesuré (noselect), pour l'écart du
    // grandmaster à la vraie heure ; il ne règle jamais l'heure, même le PTP perdu (elle continue
    // sur sa lancée, à quelques ms près en dix minutes, comme les autres appareils du réseau).
    let (head, opt) = if ptp_ref { ("\n# NTP mesuré seulement (noselect) : seul le PTP règle l'heure.\n", " noselect") } else { ("\n# NTP.\n", "") };
    if !c.ntp_servers.is_empty() {
        chrony.push_str(head);
        for s in &c.ntp_servers {
            chrony.push_str(&format!("server {s} iburst{opt}\n"));
        }
    } else if host.main {
        // Le fichier principal de Strata n'a pas de serveurs : ceux d'Ubuntu, ici.
        chrony.push_str(head);
        chrony.push_str(&format!("pool ntp.ubuntu.com iburst maxsources 4{opt}\n"));
    } else {
        chrony.push_str("\n# NTP : aucun serveur réglé ; ceux du système restent utilisés.\n");
    }
    // MTL tient le PTP : pas de ptp4l (ni de phc2sys) sur ce port.
    let ptp4l = iface.as_ref().filter(|_| !mtl && (!hardware || phc.is_some())).map(|i| ptp4l_conf(p, i, hardware, leads));
    let unit = Some(PTP4L_UNIT.to_string());
    let phc = if kvm { Some(kvm_dev.trim_start_matches("/dev/").to_string()) } else { phc };
    SystemFiles { chrony, ptp4l, ptp4l_unit: unit, ptp_interface: iface, phc, phc2sys: phc2sys_env }
}

/// Le fichier de ptp4l : esclave seulement, aux réglages donnés. Horodaté par la carte, il tient
/// l'horloge de la carte (que chrony suit). Horodaté par le système : s'il tient l'heure, il donne
/// ses mesures à chrony (`ntpshm`) sans toucher l'horloge ; sinon, il mesure seulement
/// (`free_running`) et chrony garde l'heure du NTP.
fn ptp4l_conf(p: &super::PtpSettings, iface: &str, hardware: bool, leads: bool) -> String {
    let (transport, delay) = (
        match p.transport {
            super::PtpTransport::Udpv4 => "UDPv4",
            super::PtpTransport::L2 => "L2",
        },
        match p.delay {
            super::PtpDelay::E2e => "E2E",
            super::PtpDelay::P2p => "P2P",
        },
    );
    let mut s = format!(
        "# Strata Core : PTP, esclave seulement. Écrit par le Core : modifiez les réglages plutôt que ce fichier.\n\
         [global]\n\
         domainNumber            {}\n\
         slaveOnly               1\n\
         time_stamping           {}\n\
         network_transport       {transport}\n\
         delay_mechanism         {delay}\n\
         logAnnounceInterval     {}\n\
         logSyncInterval         {}\n\
         logMinDelayReqInterval  {}\n\
         logMinPdelayReqInterval {}\n\
         announceReceiptTimeout  {}\n\
         dscp_event              46\n\
         dscp_general            46\n\
         tx_timestamp_timeout    50\n",
        p.domain,
        if hardware { "hardware" } else { "software" },
        p.log_announce,
        p.log_sync,
        p.log_delay_req,
        p.log_delay_req,
        p.announce_timeout,
    );
    match (hardware, leads) {
        (true, _) => {}
        (false, true) => s.push_str("clock_servo             ntpshm\nntpshm_segment          2\n"),
        (false, false) => s.push_str("free_running            1\n"),
    }
    // La version des messages : linuxptp 4 la règle (2.1 par défaut) ; avant, toujours 2.0.
    match linuxptp_version().and_then(|v| v.split('.').next()?.parse::<u32>().ok()) {
        Some(major) if major >= 4 => s.push_str(&format!("ptp_minor_version       {}\n", p.minor_version)),
        _ if p.minor_version == 1 => s.push_str("# PTP 2.1 demandé : ce linuxptp (avant 4.0) n'envoie que du 2.0.\n"),
        _ => {}
    }
    s.push_str(&format!("\n[{iface}]\n"));
    s
}

/// Une demi-image à la cadence maison, en nanosecondes : l'écart au-delà duquel un timecode
/// tiré du PTP n'est plus celui de l'heure du serveur.
pub fn half_frame_ns(cfg: &HardwareConfig) -> f64 {
    let (num, den) = cfg.clock.house.rate.ratio();
    0.5e9 * den as f64 / num as f64
}

/// La version de linuxptp installée (`4.0`), lue une fois.
pub fn linuxptp_version() -> Option<String> {
    static V: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        // `ptp4l -v` écrit sa version (sur la sortie d'erreur pour certaines versions).
        let d = crate::cmd::run("ptp4l", &["-v"], Duration::from_secs(15)).ok()?;
        parse_linuxptp_version(&d.stdout).or_else(|| parse_linuxptp_version(&d.stderr))
    })
    .clone()
}

/// `4.0` (ou `3.1.1`) au début de ce qu'écrit `ptp4l -v`.
fn parse_linuxptp_version(out: &str) -> Option<String> {
    let v = out.split_whitespace().next()?.trim().to_string();
    v.chars().next().is_some_and(|c| c.is_ascii_digit()).then_some(v)
}

/// Une étape de la mise en place.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// `chrony`, `ptp4l`, `unit`, `restartChrony`, `startPtp4l`, `stopPtp4l`.
    pub what: &'static str,
    pub ok: bool,
    pub message: Option<String>,
}

fn system_root() -> (PathBuf, bool) {
    match std::env::var_os("STRATA_SYSTEM_ROOT") {
        Some(r) if !r.is_empty() => (PathBuf::from(r), false),
        _ => (PathBuf::from("/"), true),
    }
}

/// Lance une commande (15 s au plus) : None si elle réussit, sinon pourquoi.
pub(crate) fn run(program: &str, args: &[&str]) -> Option<String> {
    run_for(program, args, Duration::from_secs(15))
}

/// Comme `run`, avec son délai.
pub(crate) fn run_for(program: &str, args: &[&str], limit: Duration) -> Option<String> {
    match crate::cmd::run(program, args, limit) {
        Ok(d) if d.ok => None,
        Ok(d) => Some(d.stderr.trim().lines().last().unwrap_or("failed").to_string()),
        Err(crate::cmd::Fail::Spawn(e)) => Some(e),
        Err(crate::cmd::Fail::Timeout) => Some(format!("{program} did not finish")),
    }
}

/// Écrit un fichier s'il change : Ok(vrai) s'il a changé.
fn put(path: &Path, content: Option<&str>) -> Result<bool, String> {
    let old = std::fs::read_to_string(path).ok();
    match content {
        Some(c) if old.as_deref() == Some(c) => Ok(false),
        Some(c) => {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            }
            std::fs::write(path, c).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            Ok(true)
        }
        None if old.is_some() => std::fs::remove_file(path).map(|_| true).map_err(|e| format!("cannot remove {}: {e}", path.display())),
        None => Ok(false),
    }
}

/// Au démarrage du Core : les réglages de phc2sys et de chrony en place s'ils manquent ou ont
/// changé (service phc2sys ou fichier principal de chrony posés par une installation plus récente
/// que les réglages de l'heure).
pub fn catch_up(data_dir: &Path, cfg: &HardwareConfig) -> Option<Vec<Step>> {
    let f = files(cfg);
    let root = system_root().0;
    let phc2sys = std::fs::read_to_string(root.join(PHC2SYS)).ok();
    let chrony = std::fs::read_to_string(root.join(CHRONY)).ok();
    (f.phc2sys != phc2sys || chrony.as_deref() != Some(f.chrony.as_str())).then(|| apply(data_dir, &f, false))
}

/// L'écart (ms) au-delà duquel chrony, relancé, fait sauter l'heure du serveur plutôt que de la
/// faire glisser : le `makestep 1 3` d'Ubuntu (plus d'une seconde, à ses trois premières mises à
/// l'heure).
const FAR_MS: f64 = 1000.0;

/// L'heure du serveur loin du PTP (plus d'une seconde, en ms) alors que ptp4l est calé sur le
/// grandmaster. Passé ses trois premières mises à l'heure, chrony ne fait plus sauter l'heure : il
/// la rattrape en la faisant glisser, jusqu'à 8 % trop vite, de longues secondes ou minutes pour
/// un écart de quelques secondes (le NTP pris au démarrage de chrony, avant que le PTP ne
/// réponde ; l'horloge de la carte pas encore en TAI). MTL et les images reçues sont posés sur
/// cette heure : les horodatages des flux s'en écartent d'une seconde toutes les 12 s environ, et
/// le 2110 coupe autant de fois. Relancé, chrony fait sauter l'heure d'un coup : une coupure.
pub fn far_from_ptp(st: &SyncStatus) -> Option<f64> {
    if !st.ptp.locked || st.ntp.ptp_ref.is_none_or(|r| r == "unusable") {
        return None;
    }
    // Ce qu'il reste à rattraper (chrony suit le PTP), ou ce que chrony mesure du PTP.
    let gap = [st.ntp.offset_ms, st.ntp.ptp_ref_offset_ms].into_iter().flatten().map(f64::abs).fold(0.0, f64::max);
    (gap > FAR_MS).then_some(gap)
}

/// Relance chrony : à ses premières mises à l'heure, il fait sauter l'heure sur le PTP.
pub fn step_to_ptp() -> Option<String> {
    run("systemctl", &["restart", "chrony"])
}

/// Met en place les fichiers et relance ce qui a changé (`force` : relancer quand même).
pub fn apply(data_dir: &Path, f: &SystemFiles, force: bool) -> Vec<Step> {
    // Une copie dans les données du Core, toujours lisible.
    let keep = data_dir.join("clock");
    let _ = put(&keep.join("chrony-strata.conf"), Some(&f.chrony));
    let _ = put(&keep.join("strata-ptp4l.conf"), f.ptp4l.as_deref());
    let _ = put(&keep.join("phc2sys.env"), f.phc2sys.as_deref());

    let (root, live) = system_root();
    let mut steps = Vec::new();
    let mut write = |what: &'static str, rel: &str, content: Option<&str>| -> Option<bool> {
        match put(&root.join(rel), content) {
            Ok(changed) => {
                steps.push(Step { what, ok: true, message: None });
                Some(changed)
            }
            Err(e) => {
                steps.push(Step { what, ok: false, message: Some(e) });
                None
            }
        }
    };
    let chrony = write("chrony", CHRONY, Some(&f.chrony));
    let ptp = write("ptp4l", PTP4L, f.ptp4l.as_deref());
    let unit = write("unit", UNIT, f.ptp4l_unit.as_deref());
    // Relancé avec ptp4l (PartOf) : un changement de ses options relance ptp4l.
    let phc2sys = write("phc2sys", PHC2SYS, f.phc2sys.as_deref());
    if !live {
        return steps;
    }
    let step = |what, r: Option<String>| Step { what, ok: r.is_none(), message: r };
    if unit == Some(true) {
        let _ = run("systemctl", &["daemon-reload"]);
        let _ = run("systemctl", &["enable", "strata-ptp4l"]);
    }
    if f.ptp4l.is_some() {
        if ptp.is_some() && (force || ptp == Some(true) || phc2sys == Some(true)) {
            steps.push(step("startPtp4l", run("systemctl", &["restart", "strata-ptp4l"])));
        }
    } else if ptp == Some(true) {
        // Ses réglages viennent d'être retirés.
        steps.push(step("stopPtp4l", run("systemctl", &["stop", "strata-ptp4l"])));
    }
    if chrony.is_some() && (force || chrony == Some(true)) {
        steps.push(step("restartChrony", run("systemctl", &["restart", "chrony"])));
    }
    steps
}

// ---------- Le timecode maison, maintenant ----------

pub fn now_ns() -> i128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128)
}

/// Le timecode maison à cet instant, pour l'affichage (qui le fait avancer de lui-même). Sans
/// synchro externe, à la cadence interne ; avec (PTP, référence), chaque flux le compte à sa
/// cadence : il est donné aux deux cadences des formats de diffusion, 25 (50 Hz) et 29,97
/// (59,94 Hz).
pub fn house_now(cfg: &HardwareConfig, tz: &str) -> Value {
    let now = now_ns();
    let h = &cfg.clock.house;
    let at = |rate: TcRate| {
        let tc = house_timecode(now, h, rate, tz, cfg.ptp.tai_offset);
        let (num, den) = rate.ratio();
        json!({
            "rate": rate.name(),
            "timecode": tc.to_string(),
            "frame": tc.frame_of_day(rate.nominal()),
            "fps": num as f64 / den as f64,
            "nominal": rate.nominal(),
            "dropFrame": tc.drop_frame,
        })
    };
    let internal = cfg.internal_rate();
    let rates = match internal {
        Some(r) => vec![at(r)],
        None => vec![at(TcRate::R25), at(TcRate::R2997)],
    };
    json!({
        "unixMs": (now / 1_000_000) as u64,
        "utcOffset": strata_core::timecode::utc_offset(h, tz, (now / 1_000_000_000) as i64),
        "internal": internal.is_some(),
        "rates": rates,
    })
}

// ---------- Le bilan ----------

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Ok,
    Info,
    Warn,
    Bad,
}

/// Un point du bilan : `code` et ses `params` sont mis en mots par l'interface.
#[derive(Serialize, Clone, Debug)]
pub struct Check {
    pub code: &'static str,
    pub level: Level,
    pub params: Map<String, Value>,
}

fn check(code: &'static str, level: Level, params: Value) -> Check {
    Check { code, level, params: params.as_object().cloned().unwrap_or_default() }
}

/// La cadence d'un format (« 1080i50 », « 525i59.94 », « 720p25 »).
fn rate_of_format(f: &str) -> Option<TcRate> {
    // La cadence suit la dernière lettre : 1080i50, 720p25, 1080psf25.
    let i = f.rfind(['i', 'p', 'f'])?;
    let v: f64 = f[i + 1..].parse().ok()?;
    TcRate::of_fps(v)
}

/// La famille de cadences d'un format : une référence ne cale que les sorties de sa famille (un
/// black burst 625i50 ou un tri-level 1080i50 pour du 50 Hz, du 525i59.94 ou du 1080i59.94 pour
/// du 59,94…). `50`, `59.94` (29,97 ; 59,94 ; 23,98) ou `60` (30, 60, 24).
fn family(format: &str) -> Option<&'static str> {
    Some(match rate_of_format(format)? {
        TcRate::R25 => "50",
        TcRate::R2997 | TcRate::R2398 => "59.94",
        TcRate::R30 | TcRate::R24 => "60",
    })
}

/// L'écart entre le timecode d'une entrée et le timecode maison compté à sa cadence, en images
/// (None : pas de timecode).
fn input_gap(share: &Path, cfg: &HardwareConfig, rate: TcRate, tz: &str) -> Option<i64> {
    let mut r = strata_share::Reader::observe(share).ok()?;
    let mut tc = None;
    let f = r.latest_with(|f, _| tc = f.info.timecode)?;
    let t = tc?;
    let nominal = rate.nominal();
    let theirs = Timecode { hours: t.hours, minutes: t.minutes, seconds: t.seconds, frames: t.frames, drop_frame: t.drop_frame };
    let ours = house_timecode(f.captured_ns as i128, &cfg.clock.house, rate, tz, cfg.ptp.tai_offset);
    Some(Timecode { drop_frame: ours.drop_frame, ..theirs }.frames_from(&ours, nominal))
}

pub fn checks(
    cfg: &HardwareConfig,
    st: &SyncStatus,
    cards: &[decklink::DetectedCard],
    inputs: &[capture::Status],
    outputs: &[playout::OutStatus],
    tz: &str,
) -> Vec<Check> {
    use Level::*;
    let mut out = Vec::new();
    let ptp_iface = cfg.network.ptp.trim();
    let from_ptp = st.ntp.source.as_deref() == Some("PTP");

    // D'où vient l'heure.
    match cfg.clock.source {
        TimeSource::Ptp => {
            let kvm = super::ptp_kvm::chosen(cfg);
            if ptp_iface.is_empty() {
                out.push(check("ptpNoInterface", Bad, json!({})));
            } else if kvm {
                if super::ptp_kvm::device().is_none() {
                    out.push(check("ptpKvmMissing", Bad, json!({})));
                }
            } else if super::media::is_vf(ptp_iface) && !super::mtl_ptp::by_mtl(cfg) && net::phc_of(ptp_iface).is_none() {
                // Une VF (SR-IOV) : le PTP vient de l'hôte.
                out.push(check("ptpOnVf", Bad, json!({"interface": ptp_iface})));
            } else if !super::mtl_ptp::by_mtl(cfg) && net::phc_of(ptp_iface).is_none() {
                // (MTL tient le PTP en DPDK : l'horloge de la carte, que le noyau ne voit plus.)
                // Sans horloge sur la carte : horodaté par le système, il tient l'heure à quelques
                // dizaines de µs (à moins de l'avoir voulu par la carte : impossible).
                let level = if cfg.ptp.timestamping == super::PtpStamping::Hardware { Bad } else { Info };
                out.push(check("ptpNoPhc", level, json!({"interface": ptp_iface})));
            }
            // L'heure suit le grandmaster : les serveurs NTP disent s'il s'écarte de la vraie.
            if let (true, Some(gap)) = (from_ptp, st.ntp.ntp_gap_ms) {
                let half = half_frame_ns(cfg) / 1e6;
                if gap.abs() > half {
                    out.push(check("ptpDrift", Warn, json!({"grandmaster": st.ptp.grandmaster, "offsetMs": gap, "halfFrameMs": half})));
                }
            }
            if st.ptp.locked && from_ptp && kvm {
                out.push(check("timeFromHost", Ok, json!({"offsetNs": st.ptp.offset_ns})));
            } else if st.ptp.locked && from_ptp {
                out.push(check("timeFromPtp", Ok, json!({"grandmaster": st.ptp.grandmaster, "offsetNs": st.ptp.offset_ns})));
            } else if st.ptp.locked && st.ntp.ptp_ref == Some("rejected") {
                // PTP et NTP ne donnent pas la même heure : chrony écarte le PTP, et les flux
                // ST 2110 sont alors datés sur l'heure du NTP, pas sur celle du grandmaster.
                out.push(check("ptpRejected", Bad, json!({"offsetMs": st.ntp.ptp_ref_offset_ms, "server": st.ntp.source})));
            } else if st.ptp.locked {
                out.push(check("ptpNotFollowed", Warn, json!({})));
            } else if chrony_main_installed() {
                // Seul le PTP règle l'heure : sans lui, elle continue sur sa lancée.
                out.push(check("ptpHoldover", Bad, json!({"running": st.ptp.running})));
            } else if st.ntp.synced == Some(true) {
                out.push(check("ptpFallbackNtp", Warn, json!({"server": st.ntp.source, "running": st.ptp.running})));
            } else {
                out.push(check("noTime", Bad, json!({})));
            }
        }
        TimeSource::Ntp => {
            if st.ntp.synced == Some(true) {
                out.push(check("timeFromNtp", Ok, json!({"server": st.ntp.source, "offsetMs": st.ntp.offset_ms})));
            } else {
                out.push(check("noTime", Bad, json!({})));
            }
            // Le PTP mesuré contre cette heure : un grandmaster réglé à la main dérive.
            // (« locked » ne vaut pas ici : il demande moins de 10 µs, la mesure peut être en ms.)
            if let (false, true, Some(o)) = (ptp_iface.is_empty(), st.ptp.measuring(), st.ptp.offset_ns) {
                let half = half_frame_ns(cfg);
                let params = json!({"grandmaster": st.ptp.grandmaster, "offsetMs": o / 1e6, "halfFrameMs": half / 1e6});
                out.push(if o.abs() > half { check("ptpDrift", Warn, params) } else { check("ptpMeasured", Ok, params) });
            }
        }
    }
    // Les serveurs NTP d'Ubuntu (le pool, ceux du DHCP) restent dans le fichier principal de
    // chrony tant que l'installateur n'a pas posé celui de Strata : ils règlent l'heure tant que
    // le PTP ne répond pas (au démarrage, quand il est perdu).
    if cfg.clock.source == TimeSource::Ptp && !ptp_iface.is_empty() && !chrony_main_installed() {
        out.push(check("ntpSystemServers", Info, json!({})));
    }
    if st.ptp.sets_clock && st.ntp.synced == Some(true) {
        out.push(check("twoClockSetters", Warn, json!({})));
    }

    // Les références des cartes DeckLink.
    for d in cards.iter().filter(|d| d.has_reference) {
        let c = cfg.cards.iter().find(|c| c.id == d.id);
        let name = c.map(|c| c.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(&d.model_name);
        let genlock = c.is_some_and(|c| c.genlock);
        match (d.reference_locked, &d.reference_format) {
            (Some(true), fmt) => {
                out.push(check(
                    if genlock { "refLocked" } else { "refLockedNoGenlock" },
                    if genlock { Ok } else { Info },
                    json!({"card": name, "format": fmt}),
                ));
            }
            (Some(false), _) => {
                out.push(check(if genlock { "refMissing" } else { "refMissingNoGenlock" }, if genlock { Bad } else { Info }, json!({"card": name})))
            }
            (None, _) => {}
        }
        // Une sortie d'une autre famille de cadences que la REF : la carte ne peut pas la caler
        // dessus (elle part sur l'horloge de la carte, sans le dire).
        if let (true, Some(reference)) = (genlock, d.reference_format.as_deref()) {
            for o in outputs.iter().filter(|o| o.card == d.id) {
                if let Some(format) = o.format.as_deref() {
                    if family(reference).zip(family(format)).is_some_and(|(a, b)| a != b) {
                        out.push(check("refMismatch", Bad, json!({"card": name, "format": reference, "output": o.connector, "outputFormat": format})));
                    }
                }
            }
        }
    }

    // Les entrées SDI : leur timecode, comparé au timecode maison compté à leur cadence.
    for i in inputs {
        let card = cfg.cards.iter().find(|c| c.id == i.card);
        let wire = card.and_then(|c| c.connectors.get(i.connector as usize - 1)).map(|k| k.name.as_str()).filter(|n| !n.is_empty());
        let name = wire.map_or_else(|| format!("SDI {}", i.connector), |w| format!("SDI {} · {w}", i.connector));
        if i.signal != Some(true) {
            continue;
        }
        let rate = i.format.as_deref().and_then(rate_of_format).unwrap_or_default();
        match input_gap(&i.share, cfg, rate, tz) {
            Some(0) => out.push(check("inputTcMatches", Ok, json!({"input": name}))),
            Some(g) => out.push(check("inputTcOff", Warn, json!({"input": name, "frames": g}))),
            None => out.push(check("inputNoTc", Info, json!({"input": name}))),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_checked() {
        let mut c = ClockSettings { ntp_servers: vec![" 10.0.0.1 ".into(), "NTP.Regie.fr".into(), "10.0.0.1".into(), "".into()], ..ClockSettings::default() };
        c.check().unwrap();
        assert_eq!(c.ntp_servers, ["10.0.0.1", "ntp.regie.fr"]);
        c.ntp_servers.push("pas un nom".into());
        assert_eq!(c.check().unwrap_err(), "not an NTP server: pas un nom");
        let mut c = ClockSettings::default();
        c.house.daily_jam = "6:00".into();
        assert_eq!(c.check().unwrap_err(), "the daily jam is written HH:MM");
    }

    #[test]
    fn ptp_keeps_the_time_even_without_a_card_clock() {
        // Pas d'horloge sur la carte (une VM) : ptp4l donne ses mesures à chrony, qui le suit en
        // premier, sans que le NTP puisse l'écarter.
        let mut cfg = HardwareConfig::default();
        cfg.clock.source = TimeSource::Ptp;
        cfg.network.ptp = "nic-sans-horloge".into();
        cfg.clock.ntp_servers = vec!["10.0.0.1".into()];
        let f = files(&cfg);
        assert!(f.chrony.contains("refclock SHM 2 poll 2 precision 1e-5 trust prefer refid PTP"), "{}", f.chrony);
        let ptp4l = f.ptp4l.unwrap();
        assert!(ptp4l.contains("clock_servo             ntpshm") && ptp4l.contains("ntpshm_segment          2"), "{ptp4l}");
        assert!(!ptp4l.contains("free_running"));
        // L'heure sur le NTP : ptp4l mesure seulement, chrony ne le suit pas.
        cfg.clock.source = TimeSource::Ntp;
        let f = files(&cfg);
        assert!(!f.chrony.contains("refclock"));
        assert!(f.ptp4l.unwrap().contains("free_running            1"));
        // Une demi-image à 25 : 20 ms.
        assert_eq!(half_frame_ns(&cfg), 20e6);
    }

    fn host(phc2sys: bool) -> Host {
        Host { phc2sys, main: false, kvm: None }
    }

    #[test]
    fn either_ptp_or_ntp_sets_the_time() {
        let mut cfg = HardwareConfig::default();
        cfg.clock.source = TimeSource::Ptp;
        cfg.network.ptp = "enp1s0".into();
        cfg.clock.ntp_servers = vec!["10.0.0.1".into()];
        let card = |_: &str| Some("ptp1".to_string());
        let main = Host { phc2sys: true, main: true, kvm: None };
        // Le PTP règle l'heure, le NTP est seulement mesuré.
        let f = files_with(&cfg, main.clone(), card).chrony;
        assert!(f.contains("refclock SHM 2") && f.contains("server 10.0.0.1 iburst noselect\n"), "{f}");
        // Sans serveur réglé, le fichier principal de Strata n'en a pas : ceux d'Ubuntu, mesurés.
        cfg.clock.ntp_servers.clear();
        let f = files_with(&cfg, main.clone(), card).chrony;
        assert!(f.contains("pool ntp.ubuntu.com iburst maxsources 4 noselect\n"), "{f}");
        // Fichier principal d'Ubuntu : ses serveurs restent, rien à ajouter.
        assert!(files_with(&cfg, Host { main: false, ..main.clone() }, card).chrony.contains("ceux du système restent utilisés"));
        // L'heure sur le NTP : il la règle, le PTP est seulement mesuré.
        cfg.clock.source = TimeSource::Ntp;
        cfg.clock.ntp_servers = vec!["10.0.0.1".into()];
        let f = files_with(&cfg, main, card).chrony;
        assert!(f.contains("server 10.0.0.1 iburst\n") && !f.contains("noselect") && !f.contains("refclock"), "{f}");
    }

    #[test]
    fn far_from_ptp_only_once_ptp4l_is_locked() {
        let mut st = SyncStatus::default();
        st.ntp.ptp_ref = Some("selected");
        st.ntp.offset_ms = Some(-4200.0);
        // ptp4l pas encore calé : rien.
        assert_eq!(far_from_ptp(&st), None);
        st.ptp.locked = true;
        assert_eq!(far_from_ptp(&st), Some(4200.0));
        // Quelques ms : chrony les rattrape vite en glissant.
        st.ntp.offset_ms = Some(3.0);
        st.ntp.ptp_ref_offset_ms = Some(-0.2);
        assert_eq!(far_from_ptp(&st), None);
        // Ce que chrony mesure du PTP compte aussi.
        st.ntp.ptp_ref_offset_ms = Some(37_000.0);
        assert_eq!(far_from_ptp(&st), Some(37_000.0));
        // Pas de PTP chez chrony, ou rien de lui encore.
        st.ntp.ptp_ref = Some("unusable");
        assert_eq!(far_from_ptp(&st), None);
        st.ntp.ptp_ref = None;
        assert_eq!(far_from_ptp(&st), None);
    }

    #[test]
    fn phc2sys_waits_for_ptp4l_before_chrony_follows() {
        // Une carte avec son horloge (E810) : chrony ne suit le PTP qu'une fois ptp4l synchronisé,
        // par phc2sys ; sans quoi il suivrait l'horloge de la carte pendant qu'elle se cale.
        let mut cfg = HardwareConfig::default();
        cfg.clock.source = TimeSource::Ptp;
        cfg.network.ptp = "enp1s0".into();
        cfg.ptp.domain = 127;
        let card = |_: &str| Some("ptp1".to_string());
        let f = files_with(&cfg, host(true), card);
        assert!(f.chrony.contains("refclock SHM 2 poll 0 dpoll -2 precision 1e-7 trust prefer refid PTP"), "{}", f.chrony);
        assert!(!f.chrony.contains("refclock PHC"));
        let env = f.phc2sys.unwrap();
        let tai = cfg.ptp.tai_offset;
        assert!(env.contains(&format!("PHC2SYS_ARGS=-s enp1s0 -c CLOCK_REALTIME -E ntpshm -M 2 -w -n 127 -O -{tai} -R 4\n")), "{env}");
        assert!(f.ptp4l.is_some());
        // Le service pas encore posé (installation plus ancienne) : chrony lit l'horloge de la carte.
        let f = files_with(&cfg, host(false), card);
        assert!(f.chrony.contains("refclock PHC /dev/ptp1 poll 0 dpoll -2"), "{}", f.chrony);
        assert!(f.phc2sys.is_none());
        // Horodaté par le système : pas de phc2sys, ptp4l donne lui-même ses mesures à chrony.
        cfg.ptp.timestamping = super::super::PtpStamping::Software;
        let f = files_with(&cfg, host(true), card);
        assert!(f.phc2sys.is_none() && f.chrony.contains("refclock SHM 2 poll 2"));
        // L'heure sur le NTP : rien pour phc2sys.
        cfg.ptp.timestamping = super::super::PtpStamping::Auto;
        cfg.clock.source = TimeSource::Ntp;
        assert!(files_with(&cfg, host(true), card).phc2sys.is_none());
    }

    #[test]
    fn mtl_keeps_ptp_on_a_dpdk_media_port() {
        // DPDK, le port PTP est le port média : ni ptp4l ni phc2sys, chrony lit la mémoire
        // partagée 2 que le Core remplit avec l'heure de MTL.
        let mut cfg = HardwareConfig::default();
        cfg.clock.source = TimeSource::Ptp;
        cfg.network.media_io = super::super::MediaIo::Dpdk;
        cfg.network.media1 = "ens2f0".into();
        cfg.network.ptp = "ens2f0".into();
        let card = |_: &str| Some("ptp1".to_string());
        let f = files_with(&cfg, host(true), card);
        assert!(f.ptp4l.is_none() && f.phc2sys.is_none());
        assert!(f.chrony.contains("refclock SHM 2:perm=0666 poll 0 dpoll -2 precision 1e-7 trust prefer refid PTP"), "{}", f.chrony);
        // Mesuré seulement : chrony ne le suit pas.
        cfg.clock.source = TimeSource::Ntp;
        let f = files_with(&cfg, host(true), card);
        assert!(f.ptp4l.is_none() && !f.chrony.contains("refclock"));
        // En noyau : ptp4l et phc2sys, comme avant.
        cfg.clock.source = TimeSource::Ptp;
        cfg.network.media_io = super::super::MediaIo::Kernel;
        let f = files_with(&cfg, host(true), card);
        assert!(f.ptp4l.is_some() && f.phc2sys.is_some() && !f.chrony.contains("perm=0666"));
        // DPDK, mais le PTP sur une autre carte (que le noyau voit) : ptp4l.
        cfg.network.media_io = super::super::MediaIo::Dpdk;
        cfg.network.ptp = "eno1".into();
        assert!(files_with(&cfg, host(true), card).ptp4l.is_some());
    }

    #[test]
    fn the_host_keeps_ptp_through_ptp_kvm() {
        // SR-IOV dans une VM : l'hôte tient le PTP, chrony lit son heure par ptp_kvm ; ni ptp4l ni
        // phc2sys ici, pas de décalage TAI (l'heure du système de l'hôte, en UTC).
        let mut cfg = HardwareConfig::default();
        cfg.clock.source = TimeSource::Ptp;
        cfg.network.media_io = super::super::MediaIo::Dpdk;
        cfg.network.media1 = "enp6s16".into();
        cfg.network.ptp = "kvm".into();
        cfg.clock.ntp_servers = vec!["10.0.0.1".into()];
        let card = |_: &str| Some("ptp1".to_string());
        let vm = Host { phc2sys: true, main: true, kvm: Some("/dev/ptp_kvm".into()) };
        let f = files_with(&cfg, vm.clone(), card);
        assert!(f.ptp4l.is_none() && f.phc2sys.is_none() && f.ptp_interface.is_none(), "{f:?}");
        assert!(f.chrony.contains("\nrefclock PHC /dev/ptp_kvm poll 0 dpoll -2 trust prefer refid PTP\n"), "{}", f.chrony);
        assert!(!f.chrony.contains("offset") && !f.chrony.contains("SHM"), "{}", f.chrony);
        assert!(f.chrony.contains("server 10.0.0.1 iburst noselect\n"));
        assert_eq!(f.phc.as_deref(), Some("ptp_kvm"));
        // Sans le lien de udev : le /dev/ptpN de l'hôte.
        let f = files_with(&cfg, Host { kvm: Some("/dev/ptp2".into()), ..vm.clone() }, card);
        assert!(f.chrony.contains("refclock PHC /dev/ptp2 poll 0 dpoll -2 trust prefer refid PTP\n"), "{}", f.chrony);
        // L'heure sur le NTP : chrony ne suit pas l'hôte.
        cfg.clock.source = TimeSource::Ntp;
        let f = files_with(&cfg, vm, card);
        assert!(f.ptp4l.is_none() && !f.chrony.contains("refclock") && f.chrony.contains("server 10.0.0.1 iburst\n"), "{}", f.chrony);
    }

    #[test]
    fn formats_have_a_rate() {
        assert_eq!(rate_of_format("625i50"), Some(TcRate::R25));
        assert_eq!(rate_of_format("1080i59.94"), Some(TcRate::R2997));
        assert_eq!(rate_of_format("720p25"), Some(TcRate::R25));
        assert_eq!(rate_of_format("1080p23.98"), Some(TcRate::R2398));
        assert_eq!(rate_of_format("1080psf25"), Some(TcRate::R25));
        assert_eq!(rate_of_format("pal "), None);
    }

    #[test]
    fn a_reference_locks_the_outputs_of_its_family() {
        assert_eq!(family("625i50"), Some("50"));
        assert_eq!(family("1080p50"), Some("50"));
        assert_eq!(family("720p25"), Some("50"));
        assert_eq!(family("525i59.94"), Some("59.94"));
        assert_eq!(family("1080p23.98"), Some("59.94"));
        assert_eq!(family("1080i60"), Some("60"));
        assert_ne!(family("625i50"), family("1080i59.94"));
        assert_eq!(family("?"), None);
    }
}

#[cfg(test)]
mod linuxptp_tests {
    #[test]
    fn linuxptp_version_is_read() {
        assert_eq!(super::parse_linuxptp_version("4.0\n").as_deref(), Some("4.0"));
        assert_eq!(super::parse_linuxptp_version("3.1.1\n").as_deref(), Some("3.1.1"));
        assert_eq!(super::parse_linuxptp_version("ptp4l: invalid option\n"), None);
        assert_eq!(super::parse_linuxptp_version(""), None);
    }
}
