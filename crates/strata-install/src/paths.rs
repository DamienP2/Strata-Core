//! Où l'installateur pose les choses. Avec `--root`, tout va sous ce dossier (essai à blanc).
use std::path::{Path, PathBuf};

/// Le programme du Core, et son dossier (au compte du service : le Core se met à jour lui-même).
pub const BIN_DIR: &str = "/opt/strata/bin";
pub const BIN: &str = "/opt/strata/bin/strata-core";
/// Les bibliothèques livrées avec le Core (MXL).
pub const LIB_DIR: &str = "/opt/strata/lib";
/// La commande `strata-core` pour les administrateurs.
pub const LINK: &str = "/usr/local/bin/strata-core";
pub const DATA: &str = "/var/lib/strata-core";
/// Le compte du service.
pub const USER: &str = "strata";
pub const UNIT: &str = "/etc/systemd/system/strata-core.service";
pub const PTP_UNIT: &str = "/etc/systemd/system/strata-ptp4l.service";
pub const PHC2SYS_UNIT: &str = "/etc/systemd/system/strata-phc2sys.service";
/// Une copie du Core à root, que seul `strata-media` (root) lance : root n'exécute jamais un
/// binaire que le compte du service peut remplacer.
pub const HELPER_DIR: &str = "/usr/lib/strata";
pub const MEDIA_HELPER: &str = "/usr/lib/strata/strata-media-setup";
/// Hugepages et ports DPDK pour le ST 2110 (en root, relancé par le Core).
pub const MEDIA_UNIT: &str = "/etc/systemd/system/strata-media.service";
/// MTL Manager, pour le ST 2110 en AF_XDP (en root, démarré et arrêté par le Core) : son
/// programme et son programme XDP, à root (pris dans l'archive du Core, jamais sous /opt/strata).
pub const MTL_MANAGER_UNIT: &str = "/etc/systemd/system/strata-mtl-manager.service";
pub const MTL_MANAGER_DIR: &str = "/usr/lib/strata/mtl-manager";
/// Les programmes XDP de libxdp (paquet libxdp1), que MTL Manager trouve par des liens dans son
/// dossier `bpf/` (le service le lui donne : il ne cherche alors que là).
pub const LIBXDP_OBJECTS: &str = "/usr/lib/x86_64-linux-gnu/bpf";
/// Les adresses IP des interfaces (en root, relancé par le Core).
pub const NET_UNIT: &str = "/etc/systemd/system/strata-net.service";
/// Agrandir un volume de données (en root, relancé par le Core : Ce serveur › Disques).
pub const DISKS_UNIT: &str = "/etc/systemd/system/strata-disks.service";
pub const FOLDERS_UNIT: &str = "/etc/systemd/system/strata-folders.service";
/// Monter les serveurs de stockage SMB et NFS (en root, relancé par le Core : Production ›
/// Serveurs de stockage), et leurs identifiants (root seul).
pub const MOUNTS_UNIT: &str = "/etc/systemd/system/strata-mounts.service";
pub const MOUNTS_CREDS: &str = "/etc/strata-mounts";
/// Le pilote NVIDIA et le noyau mis à jour ensemble, puis le redémarrage (en root, démarré par le
/// Core : Réglages › Mises à jour › Système). Son bilan et son journal, gardés au redémarrage.
pub const SYSUPDATE_UNIT: &str = "/etc/systemd/system/strata-sysupdate.service";
pub const SYSUPDATE_OUTCOME: &str = "/var/log/strata-sysupdate.json";
pub const SYSUPDATE_LOG: &str = "/var/log/strata-sysupdate.log";
/// Le bilan et le journal des fichiers du système reposés par ce service après une mise à jour du
/// Core depuis l'interface (`strata-install --system-files`).
pub const SYSFILES_OUTCOME: &str = "/var/log/strata-sysfiles.json";
pub const SYSFILES_LOG: &str = "/var/log/strata-sysfiles.log";
/// La version des fichiers du système posés (écrite par root) : jamais de retour en arrière, et le
/// Core sait s'il doit demander les siens.
pub const SYSFILES_VERSION: &str = "/usr/lib/strata/system-files.version";
/// Le compte du service relance chrony et ptp4l (Matériel › Horloge).
pub const POLKIT: &str = "/etc/polkit-1/rules.d/50-strata-core.rules";
/// Les réglages que le Core écrit pour le système.
pub const ETC: &str = "/etc/strata";
pub const CHRONY: &str = "/etc/chrony/conf.d/strata.conf";
/// Le fichier principal de chrony de Strata (sans les serveurs NTP d'Ubuntu), lu par chronyd
/// avec `-f` (ajouté à DAEMON_OPTS dans `/etc/default/chrony`).
pub const CHRONY_MAIN: &str = "/etc/chrony/strata-main.conf";
pub const DEFAULT_CHRONY: &str = "/etc/default/chrony";
pub const SYSCTL: &str = "/etc/sysctl.d/60-strata.conf";
/// Le RDMA d'Intel (`irdma`) écarté : Strata ne s'en sert pas.
pub const NO_IRDMA: &str = "/etc/modprobe.d/strata-no-irdma.conf";
/// L'horloge de l'hôte (`ptp_kvm`) chargée au démarrage, dans une VM KVM.
pub const PTP_KVM: &str = "/etc/modules-load.d/strata-ptp-kvm.conf";
/// Le pilote NVIDIA et le noyau exclus des mises à jour automatiques.
pub const NO_AUTO_GPU: &str = "/etc/apt/apt.conf.d/51strata-no-auto-gpu";
pub const LOG: &str = "/var/log/strata-install.log";
/// Le dépôt des releases du Core (et de l'installateur).
pub const REPO: &str = "DamienP2/Strata-Core";
/// Le port du cockpit.
pub const PORT: u16 = 80;

/// Un chemin du système, sous `root` (« / » : le vrai).
pub fn under(root: &Path, p: &str) -> PathBuf {
    if root == Path::new("/") {
        PathBuf::from(p)
    } else {
        root.join(p.trim_start_matches('/'))
    }
}
