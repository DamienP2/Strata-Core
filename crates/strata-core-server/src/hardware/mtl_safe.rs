//! Le mode sûr de MTL en DPDK : cadencement des envois par le processeur (TSC) et 8 files
//! d'envoi au plus. Certaines cartes (une Intel E810 passée à une VM) refusent les files ou
//! l'horloge que MTL prend d'habitude (« Failed to add lan txq », « ptp_init fail -5 ») ; DPDK ne
//! s'initialise qu'une fois par processus, le Core redémarre donc dans ce mode, noté dans
//! `mtl-safe.json` (données du Core) jusqu'à ce qu'on le quitte ou que les ports média changent.
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use super::{st2110io::Queues, HardwareConfig, MediaIo};

/// Les files d'envoi au plus, par port, en mode sûr.
pub const TXQ: u16 = 8;

/// Un échec de MTL dans ce délai après le départ du Core le redémarre en mode sûr (MTL s'ouvre au
/// départ en DPDK, pour le PTP) ; plus tard, des sorties peuvent tourner : il attend le prochain.
pub const RESTART_WINDOW: Duration = Duration::from_secs(180);

/// Le mode sûr noté : pourquoi, depuis quand (secondes Unix), sur quels ports média.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Flag {
    pub reason: String,
    pub since: u64,
    #[serde(default)]
    pub ports: Vec<String>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("mtl-safe.json")
}

pub fn read(data_dir: &Path) -> Option<Flag> {
    strata_core::files::read_json(&path(data_dir))
}

pub fn write(data_dir: &Path, flag: &Flag) -> std::io::Result<()> {
    strata_core::files::write_json(&path(data_dir), flag, false)
}

/// Retire le mode sûr ; `true` s'il était noté.
pub fn clear(data_dir: &Path) -> bool {
    std::fs::remove_file(path(data_dir)).is_ok()
}

/// Les ports média réglés (A, B).
pub fn ports_of(cfg: &HardwareConfig) -> Vec<String> {
    [&cfg.network.media1, &cfg.network.media2].into_iter().filter(|p| !p.is_empty()).cloned().collect()
}

/// Le mode sûr vaut-il encore : en DPDK, sur les mêmes ports média.
pub fn kept(flag: &Flag, cfg: &HardwareConfig) -> bool {
    cfg.network.media_io == MediaIo::Dpdk && flag.ports == ports_of(cfg)
}

/// Ce que fait un échec de MTL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnFailure {
    /// Rien de plus (pas en DPDK, ou déjà en mode sûr : pas de boucle).
    Nothing,
    /// Mode sûr noté, le Core redémarre tout de suite.
    Restart,
    /// Mode sûr noté, pris au prochain redémarrage du Core (des sorties tournent peut-être).
    NextRestart,
}

pub fn on_failure(dpdk: bool, safe: bool, uptime: Duration) -> OnFailure {
    if !dpdk || safe {
        OnFailure::Nothing
    } else if uptime < RESTART_WINDOW {
        OnFailure::Restart
    } else {
        OnFailure::NextRestart
    }
}

/// Le plafond des files d'envoi, comme le shim le prend : STRATA_MTL_TXQ (> 0) d'abord, sinon
/// celui du mode sûr.
pub fn tx_cap(env: Option<&str>, safe: bool) -> Option<u16> {
    match env.and_then(|v| v.trim().parse::<u16>().ok()).filter(|n| *n > 0) {
        Some(n) => Some(n),
        None => safe.then_some(TXQ),
    }
}

/// Les files de chaque port, celles d'envoi plafonnées à `cap`.
pub fn capped(queues: &[Queues], cap: Option<u16>) -> Vec<Queues> {
    queues.iter().map(|q| Queues { tx: cap.map_or(q.tx, |c| q.tx.min(c)), rx: q.rx }).collect()
}

/// Maintenant, en secondes Unix.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(io: MediaIo, a: &str, b: &str) -> HardwareConfig {
        let mut c = HardwareConfig::default();
        c.network.media_io = io;
        c.network.media1 = a.into();
        c.network.media2 = b.into();
        c
    }

    #[test]
    fn the_flag_is_written_read_and_cleared() {
        let dir = std::env::temp_dir().join(format!("strata-mtl-safe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir), None);
        let f = Flag { reason: "Failed to add lan txq".into(), since: 1, ports: vec!["enp1s0f0np0".into()] };
        write(&dir, &f).unwrap();
        assert_eq!(read(&dir), Some(f));
        assert!(clear(&dir));
        assert!(!clear(&dir));
        assert_eq!(read(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_flag_holds_in_dpdk_on_the_same_ports_only() {
        let f = Flag { reason: String::new(), since: 0, ports: vec!["enp1s0f0np0".into()] };
        assert!(kept(&f, &cfg(MediaIo::Dpdk, "enp1s0f0np0", "")));
        assert!(!kept(&f, &cfg(MediaIo::Kernel, "enp1s0f0np0", "")));
        assert!(!kept(&f, &cfg(MediaIo::Off, "enp1s0f0np0", "")));
        assert!(!kept(&f, &cfg(MediaIo::Dpdk, "enp1s0f1np1", "")));
        assert!(!kept(&f, &cfg(MediaIo::Dpdk, "enp1s0f0np0", "enp1s0f1np1")));
    }

    #[test]
    fn a_failure_restarts_only_early_in_dpdk_and_once() {
        let early = Duration::from_secs(30);
        let late = Duration::from_secs(600);
        assert_eq!(on_failure(true, false, early), OnFailure::Restart);
        assert_eq!(on_failure(true, false, late), OnFailure::NextRestart);
        // Déjà en mode sûr : pas de boucle.
        assert_eq!(on_failure(true, true, early), OnFailure::Nothing);
        assert_eq!(on_failure(false, false, early), OnFailure::Nothing);
    }

    #[test]
    fn send_queues_are_capped() {
        assert_eq!(tx_cap(None, false), None);
        assert_eq!(tx_cap(None, true), Some(TXQ));
        assert_eq!(tx_cap(Some("4"), false), Some(4));
        assert_eq!(tx_cap(Some("4"), true), Some(4));
        assert_eq!(tx_cap(Some("0"), true), Some(TXQ));
        assert_eq!(tx_cap(Some("x"), false), None);
        let q = [Queues { tx: 32, rx: 48 }, Queues { tx: 4, rx: 32 }];
        assert_eq!(capped(&q, Some(8)), vec![Queues { tx: 8, rx: 48 }, Queues { tx: 4, rx: 32 }]);
        assert_eq!(capped(&q, None), q.to_vec());
    }
}
