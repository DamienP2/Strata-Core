//! Le PTP de l'hôte, dans une VM (SR-IOV) : une VF ne tient pas le PTP. L'hôte le tient (ptp4l et
//! phc2sys sur sa carte, l'heure de son système en UTC) et la VM lit son horloge par le module
//! `ptp_kvm` (`/dev/ptp_kvm`). chrony la suit (`refclock PHC`) ; ni ptp4l ni phc2sys dans la VM ;
//! MTL prend l'heure du système (TAI). Seul chrony (root) lit l'horloge : le Core n'y touche pas.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::HardwareConfig;

/// La valeur du rôle PTP (Système › Réseau) : l'heure de l'hôte, par ptp_kvm.
pub const KVM: &str = "kvm";
/// Le lien que udev (systemd) pose vers l'horloge de l'hôte.
pub const LINK: &str = "/dev/ptp_kvm";
/// Le nom de cette horloge (`/sys/class/ptp/ptpN/clock_name`).
const NAME: &str = "KVM virtual PTP";

/// Les réglages veulent le PTP de l'hôte.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Le rôle PTP est l'hôte (ptp_kvm).
pub fn chosen(cfg: &HardwareConfig) -> bool {
    cfg.network.ptp.trim() == KVM
}

/// D'après les réglages enregistrés.
pub fn configure(cfg: &HardwareConfig) {
    WANTED.store(chosen(cfg), Ordering::Relaxed);
}

/// Le PTP est celui de l'hôte (réglages enregistrés).
pub fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// L'horloge de l'hôte vue de la VM, sous `root` : `/dev/ptp_kvm`, sinon le `/dev/ptpN` nommé
/// « KVM virtual PTP » ; None : pas de ptp_kvm (pas une VM KVM, module non chargé).
pub fn device_in(root: &Path) -> Option<String> {
    if root.join(LINK.trim_start_matches('/')).exists() {
        return Some(LINK.into());
    }
    let mut v: Vec<String> = std::fs::read_dir(root.join("sys/class/ptp"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| std::fs::read_to_string(e.path().join("clock_name")).is_ok_and(|n| n.trim() == NAME))
        .map(|e| format!("/dev/{}", e.file_name().to_string_lossy()))
        .collect();
    v.sort();
    v.into_iter().next()
}

fn root() -> PathBuf {
    std::env::var_os("STRATA_SYSTEM_ROOT").filter(|r| !r.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// L'horloge de l'hôte, si ptp_kvm est là.
pub fn device() -> Option<String> {
    device_in(&root())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_clock_is_found() {
        let dir = std::env::temp_dir().join(format!("strata-ptpkvm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sys/class/ptp/ptp0")).unwrap();
        std::fs::write(dir.join("sys/class/ptp/ptp0/clock_name"), "ice-0000:01:00.0-clk\n").unwrap();
        // Pas de ptp_kvm : rien.
        assert_eq!(device_in(&dir), None);
        // Le module chargé, sans le lien de udev : son /dev/ptpN.
        std::fs::create_dir_all(dir.join("sys/class/ptp/ptp1")).unwrap();
        std::fs::write(dir.join("sys/class/ptp/ptp1/clock_name"), "KVM virtual PTP\n").unwrap();
        assert_eq!(device_in(&dir).as_deref(), Some("/dev/ptp1"));
        // Le lien d'abord.
        std::fs::create_dir_all(dir.join("dev")).unwrap();
        std::fs::write(dir.join("dev/ptp_kvm"), "").unwrap();
        assert_eq!(device_in(&dir).as_deref(), Some(LINK));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_role_says_kvm() {
        let mut c = HardwareConfig::default();
        assert!(!chosen(&c));
        c.network.ptp = " kvm ".into();
        assert!(chosen(&c));
        c.network.ptp = "enp6s16".into();
        assert!(!chosen(&c));
    }
}
