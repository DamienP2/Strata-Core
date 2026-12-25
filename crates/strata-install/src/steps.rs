//! Ce que fait l'installateur, étape par étape : installer, mettre à jour, réparer, désinstaller.
//! Avec un dossier racine (`--root`), les fichiers vont sous ce dossier et les commandes du système
//! sont seulement écrites au journal (essai à blanc) ; le Core, lui, est vraiment lancé.
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::{
    paths::{self, under},
    release,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Install,
    Update,
    Repair,
    /// Seulement les fichiers du système de la version de cet installateur (après une mise à jour
    /// du Core depuis l'interface) : ni le Core en place, ni sa relance.
    SystemFiles,
    Uninstall {
        purge: bool,
    },
}

/// Ce qui est demandé (par l'écran ou par les options).
#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    /// Le nom d'usage (« Régie A »), le nom DNS, le fuseau.
    pub name: String,
    pub dns_name: String,
    pub timezone: String,
    /// Les applis : dépôts GitHub (`owner/repo`) ou archives ; activées une fois installées.
    pub apps: Vec<String>,
    /// Le pilote Blackmagic : son archive (ou son paquet .deb).
    pub desktop_video: Option<PathBuf>,
    /// La bibliothèque NDI, sortie du SDK et sa licence acceptée.
    pub ndi: Option<PathBuf>,
    /// Le pilote NVIDIA (pour NVENC/NVDEC), et les paquets VA-API (Intel, AMD).
    pub nvidia: bool,
    pub vaapi: Vec<String>,
    /// Ouvrir les ports du cockpit dans le pare-feu (ufw actif).
    pub firewall: bool,
    /// Une Intel E8xx est là ; « Préparer le DPDK » choisi (IOMMU dans GRUB, paquet DDP).
    pub e810: bool,
    pub dpdk: bool,
    /// Le compte administrateur : nom, mot de passe.
    pub admin: Option<(String, String)>,
    /// L'archive du Core (serveur sans internet) ; sinon la release (`version`, la dernière sinon).
    pub package: Option<PathBuf>,
    pub version: Option<String>,
    pub repo: String,
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            action: Action::Install,
            name: String::new(),
            dns_name: String::new(),
            timezone: "Europe/Paris".into(),
            apps: Vec::new(),
            desktop_video: None,
            ndi: None,
            nvidia: false,
            vaapi: Vec::new(),
            firewall: true,
            e810: false,
            dpdk: false,
            admin: None,
            package: None,
            version: None,
            repo: paths::REPO.into(),
        }
    }
}

/// Où et comment agir.
pub struct Ctx {
    pub root: PathBuf,
    log: Mutex<Option<std::fs::File>>,
    /// Le Core vérifié (dans un dossier à root seul) qui donne les services, au lieu de
    /// /opt/strata/bin (au compte du service) : `--system-files`.
    units_from: Mutex<Option<PathBuf>>,
    /// La version du Core posé ou vérifié : écrite avec les fichiers du système.
    version: Mutex<Option<String>>,
}

impl Ctx {
    pub fn new(root: &Path) -> Ctx {
        let log_path = under(root, paths::LOG);
        if let Some(d) = log_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).ok();
        Ctx::with_log(root, log)
    }

    fn with_log(root: &Path, log: Option<std::fs::File>) -> Ctx {
        Ctx { root: root.to_path_buf(), log: Mutex::new(log), units_from: Mutex::new(None), version: Mutex::new(None) }
    }

    /// Un essai à blanc (sous un autre dossier racine).
    pub fn dry(&self) -> bool {
        self.root != Path::new("/")
    }

    pub fn p(&self, path: &str) -> PathBuf {
        under(&self.root, path)
    }

    pub fn log(&self, line: &str) {
        if let Some(f) = self.log.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{} {line}", now());
        }
    }

    /// Une commande du système (écrite au journal ; pas lancée lors d'un essai à blanc).
    pub fn run(&self, prog: &str, args: &[&str]) -> Result<String, String> {
        self.run_input(prog, args, None)
    }

    /// Une commande longue (apt, pilotes) : son avancement montré au fil de l'eau (`say`).
    pub fn run_live(&self, prog: &str, args: &[&str], say: &dyn Fn(String)) -> Result<String, String> {
        use std::io::BufRead;
        let line = format!("$ {prog} {}", args.join(" "));
        if self.dry() {
            self.log(&format!("{line}   (essai à blanc : non lancée)"));
            return Ok(String::new());
        }
        self.log(&line);
        let mut child = Command::new(prog)
            .args(args)
            .env("DEBIAN_FRONTEND", "noninteractive")
            .env("NEEDRESTART_MODE", "l")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{prog}: {e}"))?;
        let err = child.stderr.take().map(|e| {
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = std::io::Read::read_to_string(&mut { e }, &mut s);
                s
            })
        });
        let mut last = String::new();
        if let Some(out) = child.stdout.take() {
            for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                self.log(&format!("  {l}"));
                if let Some(p) = progress_of(&l) {
                    say(p);
                }
                if !l.trim().is_empty() {
                    last = l;
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let stderr = err.and_then(|h| h.join().ok()).unwrap_or_default();
        for l in stderr.lines() {
            self.log(&format!("  {l}"));
        }
        if status.success() {
            Ok(last)
        } else {
            let why = stderr.lines().chain(std::iter::once(last.as_str())).rfind(|l| !l.trim().is_empty()).unwrap_or("failed").to_string();
            Err(format!("{prog}: {why}"))
        }
    }

    pub fn run_input(&self, prog: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let line = format!("$ {prog} {}", args.join(" "));
        if self.dry() {
            self.log(&format!("{line}   (essai à blanc : non lancée)"));
            return Ok(String::new());
        }
        self.log(&line);
        exec(self, prog, args, input)
    }

    /// Le Core lui-même (`strata-core …`), sous le compte du service, sur son dossier de données.
    pub fn core(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let bin = self.p(paths::BIN);
        let data = self.p(paths::DATA);
        let mut all: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        all.push("--data-dir".into());
        all.push(data.display().to_string());
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        if self.dry() {
            self.log(&format!("$ {} {}", bin.display(), all.join(" ")));
            return exec(self, &bin.display().to_string(), &all, input);
        }
        // Le Core tourne sous son compte : le dossier des données doit être à lui avant qu'il y
        // écrive (créé ici par root à la première installation), et à lui seul (0700) dès le
        // premier fichier : secrets, journaux.
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&data).map_err(|e| format!("cannot create {}: {e}", data.display()))?;
            std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("cannot protect {}: {e}", data.display()))?;
        }
        self.chown(paths::DATA, false)?;
        let mut with_user = vec!["-u", paths::USER, "--", paths::BIN];
        with_user.extend(all);
        self.log(&format!("$ runuser {}", with_user.join(" ")));
        exec(self, "runuser", &with_user, input)
    }

    /// Une commande du Core qui ne touche pas aux données (`strata-core ptp4l-unit`).
    pub fn core_plain(&self, args: &[&str]) -> Result<String, String> {
        // Le Core de la release, vérifié, dans un dossier à root seul : lancé tel quel.
        if let Some(bin) = self.units_from.lock().unwrap().clone() {
            return exec(self, &bin.display().to_string(), args, None);
        }
        if self.dry() {
            return exec(self, &self.p(paths::BIN).display().to_string(), args, None);
        }
        // Le programme est au compte du service : root ne le lance pas lui-même.
        let mut with_user = vec!["-u", paths::USER, "--", paths::BIN];
        with_user.extend(args);
        exec(self, "runuser", &with_user, None)
    }

    /// Écrit un fichier (ses dossiers créés), avec ses droits ; sans suivre un lien posé à sa
    /// place (voir [`put_file`]).
    pub fn write(&self, path: &str, content: &str, mode: u32) -> Result<(), String> {
        let p = self.p(path);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
        }
        put_file(&p, mode, |f| f.write_all(content.as_bytes()))?;
        self.log(&format!("wrote {}", p.display()));
        Ok(())
    }

    /// Donne un fichier ou un dossier au compte du service.
    pub fn chown(&self, path: &str, recursive: bool) -> Result<(), String> {
        let owner = format!("{u}:{u}", u = paths::USER);
        let p = self.p(path).display().to_string();
        if recursive {
            self.run("chown", &["-R", &owner, &p]).map(|_| ())
        } else {
            self.run("chown", &[&owner, &p]).map(|_| ())
        }
    }
}

/// Écrit `dst` d'un coup, sans jamais suivre de lien : un fichier neuf (`create_new` refuse ce qui
/// est déjà là, lien compris) à côté, rempli par `fill`, puis renommé par-dessus (un lien posé à
/// la place de `dst` est remplacé, pas suivi). Un programme qui a l'ancien en mémoire le garde
/// (pas de SIGBUS).
fn put_file(dst: &Path, mode: u32, fill: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dst.with_file_name(format!(".{name}.{}.new", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let r = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp).and_then(|mut f| {
        fill(&mut f)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        std::fs::rename(&tmp, dst)
    });
    r.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot write {}: {e}", dst.display())
    })
}

/// Une copie de `src` posée en `dst` (voir [`put_file`]).
fn put_copy(src: &Path, dst: &Path, mode: u32) -> Result<(), String> {
    put_file(dst, mode, |f| std::io::copy(&mut std::fs::File::open(src)?, f).map(|_| ()))
}

/// Un dossier temporaire effacé quoi qu'il arrive (réussite, erreur).
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// apt-get attend jusqu'à 10 minutes qu'un autre apt (mises à jour automatiques) ait fini.
fn apt<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec!["-o", "DPkg::Lock::Timeout=600"];
    v.extend_from_slice(args);
    v
}

fn exec(ctx: &Ctx, prog: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new(prog);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    cmd.env("DEBIAN_FRONTEND", "noninteractive").env("NEEDRESTART_MODE", "l").env("LC_ALL", "C").env("RUST_BACKTRACE", "0");
    let mut child = cmd.spawn().map_err(|e| format!("{prog}: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    for l in stdout.lines().chain(stderr.lines()) {
        ctx.log(&format!("  {l}"));
    }
    if out.status.success() {
        Ok(stdout)
    } else {
        if let Some(e) = core_error(&stderr) {
            return Err(e);
        }
        let last = stderr.lines().chain(stdout.lines()).rfind(|l| !l.trim().is_empty()).unwrap_or("failed").to_string();
        Err(format!("{prog}: {last}"))
    }
}

/// Une ligne d'apt (ou de DKMS) dite en clair, pour l'avancement d'une étape.
fn progress_of(l: &str) -> Option<String> {
    let pkg = |rest: &str| rest.split_whitespace().next().unwrap_or_default().split(':').next().unwrap_or_default().to_string();
    if l.starts_with("Get:") {
        // « Get:12 http://archive.ubuntu.com/ubuntu noble/restricted amd64 nvidia-driver-580 amd64 … »
        let w: Vec<&str> = l.split_whitespace().collect();
        return w.get(4).map(|p| format!("téléchargement : {p}"));
    }
    if let Some(r) = l.strip_prefix("Unpacking ") {
        return Some(format!("décompression : {}", pkg(r)));
    }
    if let Some(r) = l.strip_prefix("Setting up ") {
        return Some(format!("installation : {}", pkg(r)));
    }
    if l.contains("Building initial module") || l.contains("Building module") || l.starts_with("Building for ") {
        return Some("compilation du module du noyau (quelques minutes)…".into());
    }
    if l.starts_with("update-initramfs") || l.contains("Generating /boot/initrd") {
        return Some("préparation du démarrage (initramfs)…".into());
    }
    None
}

/// L'erreur du Core : « Error: … », puis ses causes (« Caused by: »), sur une ligne.
fn core_error(stderr: &str) -> Option<String> {
    let e = stderr.lines().find_map(|l| l.strip_prefix("Error: "))?;
    let causes: Vec<&str> = stderr
        .lines()
        .skip_while(|l| !l.starts_with("Caused by:"))
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        // « 0: … », « 1: … » quand il y en a plusieurs.
        .map(|l| l.split_once(": ").filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit())).map_or(l, |(_, r)| r))
        .collect();
    Some(if causes.is_empty() { e.to_string() } else { format!("{e}: {}", causes.join(": ")) })
}

fn now() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("[{s}]")
}

// ---------- Les fichiers du système ----------

fn core_unit() -> String {
    format!(
        "[Unit]\n\
         Description=Strata Core\n\
         # Les serveurs de stockage montés (remote-fs) d'abord : les espaces des plugins y sont.\n\
         After=network-online.target remote-fs.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         User={user}\n\
         Group={user}\n\
         SupplementaryGroups=video render\n\
         # Le dossier partagé des images (MXL) au compte du service, même créé par root (sudo).\n\
         ExecStartPre=+/usr/bin/install -d -o {user} -g {user} -m 0755 /dev/shm/mxl\n\
         # L'historique des flux MXL : 500 ms (au lieu de 200), pour toute instance ouverte sur le\n\
         # domaine. Le Core le réécrit lui-même à son démarrage (strata_mxl::HISTORY_MS).\n\
         ExecStartPre=+/bin/sh -c \"test -s /dev/shm/mxl/options.json || echo '{{\\\"urn:x-mxl:option:history_duration/v1.0\\\": 500000000}}' > /dev/shm/mxl/options.json\"\n\
         ExecStartPre=+/usr/bin/chown -R {user}:{user} /dev/shm/mxl\n\
         ExecStart={bin} run --bind 0.0.0.0:{port} --data-dir {data}\n\
         Restart=always\n\
         RestartSec=2\n\
         SuccessExitStatus=75\n\
         # Ses fichiers (journaux, réglages, applis) : à lui seul.\n\
         UMask=0077\n\
         # Les ports 80 et 443 (cockpit), 161 (SNMP) ; le ST 2110 par MTL : sockets brutes et\n\
         # AF_XDP (NET_RAW, NET_ADMIN, BPF), mémoire verrouillée (IPC_LOCK), priorités (SYS_NICE).\n\
         AmbientCapabilities=CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_NET_ADMIN CAP_BPF CAP_IPC_LOCK CAP_SYS_NICE\n\
         CapabilityBoundingSet=CAP_NET_BIND_SERVICE CAP_NET_RAW CAP_NET_ADMIN CAP_BPF CAP_IPC_LOCK CAP_SYS_NICE\n\
         LimitMEMLOCK=infinity\n\
         # Les fils de cadence (entrées et sorties SDI, NDI, ST 2110, mires) en temps réel\n\
         # (SCHED_FIFO 8 à 12 ; ceux des plugins jusqu'à 5).\n\
         LimitRTPRIO=20\n\
         # SIGTERM au Core, qui arrête ses applis ; SIGKILL au reste après le délai.\n\
         KillMode=mixed\n\
         TimeoutStopSec=20\n\
         LimitNOFILE=65536\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        user = paths::USER,
        bin = paths::BIN,
        port = paths::PORT,
        data = paths::DATA,
    )
}

const POLKIT_RULE: &str = "// Strata Core : le compte du service relance chrony et ptp4l (Matériel › Horloge), et\n\
// strata-media (hugepages et ports DPDK du ST 2110), strata-mtl-manager (MTL Manager, ST 2110 en\n\
// AF_XDP), strata-net (adresses IP, Matériel › Réseau),\n\
// strata-disks (agrandir un volume de données, Ce serveur › Disques), strata-folders (les dossiers\n\
// des applis sur un volume de données), strata-mounts (monter les serveurs de stockage SMB et NFS) ;\n\
// et démarre strata-sysupdate (pilote NVIDIA et noyau mis à\n\
// jour ensemble, puis redémarrage ; fichiers du système d'une nouvelle version du Core : Réglages ›\n\
// Mises à jour), sans pouvoir l'arrêter en route.\n\
polkit.addRule(function (action, subject) {\n\
  if (action.id == \"org.freedesktop.systemd1.manage-units\" && subject.user == \"strata\") {\n\
    var unit = action.lookup(\"unit\");\n\
    var verb = action.lookup(\"verb\");\n\
    var ok = verb == \"start\" || verb == \"stop\" || verb == \"restart\";\n\
    if (ok && (unit == \"chrony.service\" || unit == \"strata-ptp4l.service\" || unit == \"strata-phc2sys.service\" ||\n\
        unit == \"strata-media.service\" || unit == \"strata-mtl-manager.service\" ||\n\
        unit == \"strata-net.service\" || unit == \"strata-net-revert.timer\" || unit == \"strata-net-revert.service\" ||\n\
        unit == \"strata-disks.service\" || unit == \"strata-folders.service\" || unit == \"strata-mounts.service\")) return polkit.Result.YES;\n\
    if (verb == \"start\" && unit == \"strata-sysupdate.service\") return polkit.Result.YES;\n\
  }\n\
});\n";

/// Des tampons réseau larges : les flux UDP (ST 2110, NDI, SRT) arrivent en rafales.
const SYSCTL_CONF: &str = "# Strata : tampons réseau pour les flux UDP / RTP / SRT\n\
net.core.rmem_max = 33554432\n\
net.core.rmem_default = 1048576\n\
net.core.wmem_max = 33554432\n\
net.core.netdev_max_backlog = 16384\n";

/// Ce dont MTL et DPDK (livrés avec le Core, ST 2110) ont besoin sur le système.
// zstd : décompresser le paquet DDP des Intel E810 pour DPDK (Ubuntu le livre compressé).
const MTL_PKGS: [&str; 6] = ["libnuma1", "libjson-c5", "libxdp1", "libbpf1", "libelf1t64", "zstd"];

/// Les paquets du système dont le Core a besoin : l'heure (chrony, ptp4l), ethtool, polkit,
/// ffmpeg (les flux réseau) et ce qu'il faut à MTL (ST 2110).
fn system_pkgs(ndi: bool) -> Vec<String> {
    // smbclient, curl et ssh-keyscan : les serveurs de stockage (SMB, FTP, WebDAV, SFTP) ;
    // cifs-utils et nfs-common : ceux que le Core monte (SMB, NFS).
    // nodejs : le moteur JavaScript que yt-dlp demande pour YouTube.
    // cloud-guest-utils (growpart) et lvm2 : agrandir un volume de données (Ce serveur › Disques).
    let mut pkgs = vec![
        "chrony",
        "linuxptp",
        "ethtool",
        "polkitd",
        "ffmpeg",
        "smbclient",
        "cifs-utils",
        "nfs-common",
        "curl",
        "openssh-client",
        "nodejs",
        "cloud-guest-utils",
        "lvm2",
    ];
    pkgs.extend(MTL_PKGS);
    if ndi {
        pkgs.push("avahi-daemon");
    }
    pkgs.into_iter().map(String::from).collect()
}

/// Le dépôt « universe » d'Ubuntu (ffmpeg, linuxptp y sont) : ajouté aux sources s'il n'y est pas.
fn enable_universe(ctx: &Ctx) -> Result<bool, String> {
    let deb822 = ctx.p("/etc/apt/sources.list.d/ubuntu.sources");
    if let Ok(text) = std::fs::read_to_string(&deb822) {
        if text.lines().filter(|l| l.starts_with("Components:")).all(|l| l.split_whitespace().any(|c| c == "universe")) {
            return Ok(false);
        }
        let fixed: Vec<String> = text
            .lines()
            .map(|l| if l.starts_with("Components:") && !l.split_whitespace().any(|c| c == "universe") { format!("{l} universe") } else { l.to_string() })
            .collect();
        ctx.write("/etc/apt/sources.list.d/ubuntu.sources", &(fixed.join("\n") + "\n"), 0o644)?;
        return Ok(true);
    }
    // L'ancienne forme (sources.list).
    ctx.run("add-apt-repository", &["-y", "universe"]).map(|_| true)
}

/// Installe les paquets du système, puis vérifie que ffmpeg répond.
fn system_packages(ctx: &Ctx, pkgs: &[String], say: &dyn Fn(String)) -> Result<String, String> {
    say("mise à jour de la liste des paquets…".into());
    ctx.run("apt-get", &apt(&["update", "-q"]))?;
    if !ctx.dry() {
        let candidate =
            Command::new("apt-cache").args(["policy", "ffmpeg"]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        if !candidate.contains("Candidate:") || candidate.contains("Candidate: (none)") {
            say("ajout du dépôt universe d'Ubuntu (ffmpeg)…".into());
            if enable_universe(ctx)? {
                ctx.run("apt-get", &apt(&["update", "-q"]))?;
            }
        }
    }
    let mut args = apt(&["install", "-y", "-q"]);
    args.extend(pkgs.iter().map(String::as_str));
    ctx.run_live("apt-get", &args, say)?;
    if !ctx.dry() {
        let ok = Command::new("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        if !ok {
            return Err("ffmpeg does not run after its installation (apt-get install ffmpeg)".into());
        }
    }
    Ok(pkgs.join(", "))
}

/// Les outils de montage des serveurs de stockage (SMB : `mount.cifs`, NFS : `mount.nfs`), s'ils
/// manquent : un serveur installé avant que le Core les monte lui-même.
fn mount_packages(ctx: &Ctx, say: &dyn Fn(String)) -> Result<String, String> {
    let has = |bin: &str| ["/sbin", "/usr/sbin"].iter().any(|d| ctx.p(&format!("{d}/{bin}")).exists());
    let missing: Vec<&str> = [("mount.cifs", "cifs-utils"), ("mount.nfs", "nfs-common")].into_iter().filter(|(b, _)| !has(b)).map(|(_, p)| p).collect();
    if missing.is_empty() || ctx.dry() {
        return Ok("déjà là".into());
    }
    say("mise à jour de la liste des paquets…".into());
    ctx.run("apt-get", &apt(&["update", "-q"]))?;
    let mut args = apt(&["install", "-y", "-q"]);
    args.extend(missing.iter().copied());
    ctx.run_live("apt-get", &args, say)?;
    Ok(missing.join(", "))
}

/// yt-dlp (les directs YouTube du Core) : le programme autonome dans le dossier de données, que le
/// Core garde à jour chaque jour.
fn ytdlp(ctx: &Ctx, say: &dyn Fn(String)) -> Result<String, String> {
    say("téléchargement de yt-dlp…".into());
    let dir = format!("{}/bin", paths::DATA);
    let dst = format!("{dir}/yt-dlp");
    ctx.run("mkdir", &["-p", &ctx.p(&dir).display().to_string()])?;
    let out = ctx.p(&dst).display().to_string();
    ctx.run("curl", &["-fsSL", "--retry", "3", "-o", &out, "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"])?;
    ctx.run("chmod", &["755", &out])?;
    Ok(dst)
}

// ---------- Les étapes ----------

/// Ce que fait une étape : `say` donne l'avancement ; le résultat dit ce qui a été fait.
pub type StepFn = dyn Fn(&Ctx, &dyn Fn(String)) -> Result<String, String> + Send;

/// Une étape : son nom, facultative ou non (un échec n'arrête pas les suivantes), et ce qu'elle fait.
pub struct Step {
    pub label: String,
    pub optional: bool,
    pub run: Box<StepFn>,
}

fn step(label: impl Into<String>, optional: bool, run: impl Fn(&Ctx, &dyn Fn(String)) -> Result<String, String> + Send + 'static) -> Step {
    Step { label: label.into(), optional, run: Box::new(run) }
}

/// Le nom court d'une appli donnée : `strata-cut` pour `DamienP2/strata-cut`, le nom du fichier
/// pour une archive.
fn app_label(src: &str) -> String {
    let last = src.trim_end_matches('/').rsplit('/').next().unwrap_or(src);
    format!("Appli {}", last.split("-linux-").next().unwrap_or(last))
}

fn mb(n: u64) -> String {
    format!("{:.1} Mo", n as f64 / 1e6)
}

/// Ce que répond `<bin> --version`. Un autre programme lancé au même instant peut garder une copie du
/// fichier tout juste écrit, que Linux refuse alors de lancer (« Text file busy ») : on réessaie.
fn version_of(bin: &Path) -> std::io::Result<std::process::Output> {
    let mut tries = 0;
    loop {
        match Command::new(bin).arg("--version").output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 40 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            r => return r,
        }
    }
}

/// Pose le Core : depuis l'archive donnée, sinon la release ; l'ancien gardé (`.previous`).
fn put_core(ctx: &Ctx, plan: &Plan, say: &dyn Fn(String)) -> Result<String, String> {
    // Root ne lance ni ne copie un fichier que le compte du service peut remplacer : l'archive et
    // le nouveau Core restent dans un dossier à root seul (0700), effacé même en cas d'échec.
    // Sous /usr/lib/strata (à root) plutôt que /tmp, qui peut être monté noexec.
    let helper_dir = ctx.p(paths::HELPER_DIR);
    std::fs::create_dir_all(&helper_dir).map_err(|e| format!("cannot create {}: {e}", helper_dir.display()))?;
    let tmp = TmpDir(crate::checks::private_dir(&helper_dir, ".strata-install")?);
    let archive = match &plan.package {
        Some(p) => p.clone(),
        None => {
            release::fetch_core(&plan.repo, plan.version.as_deref(), &tmp.0, &|done, total| {
                say(if total > 0 { format!("{} / {}", mb(done), mb(total)) } else { mb(done) })
            })?
            .1
        }
    };
    let bin = ctx.p(paths::BIN);
    std::fs::create_dir_all(bin.parent().unwrap()).map_err(|e| e.to_string())?;
    let new = tmp.0.join("strata-core");
    release::extract_core(&archive, &new)?;
    // Il doit démarrer avant de remplacer l'ancien.
    let v = version_of(&new).map_err(|e| format!("the new Core does not start: {e}"))?;
    let shown = String::from_utf8_lossy(&v.stdout).split_whitespace().last().unwrap_or_default().to_string();
    if !v.status.success() || shown.is_empty() {
        return Err("the new Core does not start".into());
    }
    // L'ancien gardé par un lien dur (rien n'est lu ni suivi : un lien symbolique posé là resterait
    // un lien), puis le nouveau posé sans suivre de lien.
    let previous = bin.with_extension("previous");
    let _ = std::fs::remove_file(&previous);
    let _ = std::fs::hard_link(&bin, &previous);
    put_copy(&new, &bin, 0o755)?;
    // MXL (les flux vidéo partagés avec les applis), livrée dans l'archive du Core.
    // Le dossier existe toujours et est au compte du service : une mise à jour par le Core y pose
    // les bibliothèques de la version suivante.
    std::fs::create_dir_all(ctx.p(paths::LIB_DIR)).map_err(|e| e.to_string())?;
    release::extract_libs(&archive, &ctx.p(paths::LIB_DIR))?;
    ctx.chown(paths::LIB_DIR, true)?;
    let link = ctx.p(paths::LINK);
    if let Some(d) = link.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(paths::BIN, &link);
    ctx.chown(paths::BIN_DIR, true)?;
    // La copie à root vient du fichier essayé dans le dossier privé, pas de /opt/strata/bin.
    put_media_helper(ctx, &new)?;
    put_mtl_manager(ctx, &archive, &tmp.0)?;
    *ctx.version.lock().unwrap() = Some(shown.clone());
    ctx.log(&format!("Strata Core {shown} → {}", bin.display()));
    Ok(format!("Strata Core {shown}"))
}

/// La copie du Core que lance `strata-media` (root) : à root, 0755, dans un dossier à root.
/// `bin` est dans un dossier à root seul (jamais celui du compte du service).
fn put_media_helper(ctx: &Ctx, bin: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = ctx.p(paths::HELPER_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
    put_root_copy(ctx, bin, &ctx.p(paths::MEDIA_HELPER), 0o755)
}

/// Copie `src` (dans un dossier à root seul) à root vers `dst` : posée à côté, puis renommée (un
/// programme qui tourne garde l'ancienne).
fn put_root_copy(ctx: &Ctx, src: &Path, dst: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = dst.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    std::fs::copy(src, &tmp).map_err(|e| format!("cannot copy {} to {}: {e}", src.display(), tmp.display()))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    if !ctx.dry() {
        ctx.run("chown", &["root:root", &tmp.display().to_string()])?;
    }
    std::fs::rename(&tmp, dst).map_err(|e| format!("cannot replace {}: {e}", dst.display()))?;
    Ok(())
}

/// Les programmes XDP de libxdp dont MTL Manager a besoin (le répartiteur, celui des sockets AF_XDP).
const LIBXDP_PROGS: [&str; 3] = ["xdp-dispatcher.o", "xsk_def_xdp_prog.o", "xsk_def_xdp_prog_5.3.o"];

/// MTL Manager (ST 2110 en AF_XDP) : pris dans l'archive du Core (sortie dans `tmp`, un dossier à
/// root seul) et posé à root sous /usr/lib/strata/mtl-manager, jamais sous /opt/strata (au
/// compte du service) : root ne lance pas un programme que ce compte peut remplacer. Son programme
/// XDP dans `bpf/`, avec des liens vers ceux de libxdp (son service lui donne ce dossier). Un
/// manager qui tourne garde l'ancien jusqu'à son prochain démarrage (par le Core). Une archive sans
/// lui (ancienne, de développement) : rien de posé (false), le Core dira qu'il manque en AF_XDP.
fn put_mtl_manager(ctx: &Ctx, archive: &Path, tmp: &Path) -> Result<bool, String> {
    use std::os::unix::fs::PermissionsExt;
    let (bin, xdp) = (tmp.join("MtlManager"), tmp.join("mtl.xdp.o"));
    if !release::extract_file(archive, Path::new("mtl-manager/MtlManager"), &bin)? || !release::extract_file(archive, Path::new("mtl-manager/mtl.xdp.o"), &xdp)?
    {
        ctx.log("this archive holds no MTL Manager (ST 2110 by AF_XDP)");
        return Ok(false);
    }
    let dir = ctx.p(paths::MTL_MANAGER_DIR);
    let bpf = dir.join("bpf");
    std::fs::create_dir_all(&bpf).map_err(|e| format!("cannot create {}: {e}", bpf.display()))?;
    for d in [&dir, &bpf] {
        let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755));
    }
    put_root_copy(ctx, &bin, &dir.join("MtlManager"), 0o755)?;
    put_root_copy(ctx, &xdp, &bpf.join("mtl.xdp.o"), 0o644)?;
    for name in LIBXDP_PROGS {
        let link = bpf.join(name);
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(format!("{}/{name}", paths::LIBXDP_OBJECTS), &link).map_err(|e| format!("cannot link {}: {e}", link.display()))?;
    }
    ctx.log(&format!("MTL Manager → {}", dir.display()));
    Ok(true)
}

fn service_user(ctx: &Ctx) -> Result<String, String> {
    let exists = !ctx.dry() && Command::new("id").args(["-u", paths::USER]).output().is_ok_and(|o| o.status.success());
    if exists {
        // Les GPU et les cartes : groupes video et render.
        let _ = ctx.run("usermod", &["-aG", "video,render", paths::USER]);
        return Ok(format!("compte « {} »", paths::USER));
    }
    ctx.run("useradd", &["--system", "--no-create-home", "--home-dir", paths::DATA, "--shell", "/usr/sbin/nologin", "--groups", "video,render", paths::USER])?;
    Ok(format!("compte « {} » créé", paths::USER))
}

/// Les fichiers du système : service, ptp4l, polkit, réglages que le Core écrit, tampons réseau.
fn system_files(ctx: &Ctx) -> Result<String, String> {
    for d in [paths::DATA, paths::ETC, paths::LIB_DIR] {
        std::fs::create_dir_all(ctx.p(d)).map_err(|e| format!("cannot create {d}: {e}"))?;
        ctx.chown(d, d != paths::ETC)?;
    }
    // Les données (secrets, journaux avec les adresses des flux) : au seul compte du service.
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(ctx.p(paths::DATA), std::fs::Permissions::from_mode(0o700));
    }
    ctx.write(paths::UNIT, &core_unit(), 0o644)?;
    // Un Core abîmé (à réinstaller) ne doit pas empêcher de remettre le reste en place.
    let mut warn = String::new();
    match ctx.core_plain(&["ptp4l-unit"]) {
        Ok(ptp) if !ptp.trim().is_empty() => ctx.write(paths::PTP_UNIT, &ptp, 0o644)?,
        Ok(_) => {}
        Err(e) => {
            ctx.log(&format!("warning: strata-core ptp4l-unit: {e} ({} kept as is)", paths::PTP_UNIT));
            warn = format!(" ; ! service ptp4l non réécrit ({e})");
        }
    }
    // Un Core plus ancien n'a pas ce service : chrony lit alors l'horloge de la carte.
    let phc2sys = ctx.core_plain(&["phc2sys-unit"]).unwrap_or_default();
    if !phc2sys.trim().is_empty() {
        ctx.write(paths::PHC2SYS_UNIT, &phc2sys, 0o644)?;
    }
    ctx.write(paths::POLKIT, POLKIT_RULE, 0o644)?;
    // Un Core plus ancien n'a pas ce service.
    let media = ctx.core_plain(&["media-unit"]).unwrap_or_default();
    if !media.trim().is_empty() {
        ctx.write(paths::MEDIA_UNIT, &media, 0o644)?;
        if ctx.dry() || ctx.p(paths::MEDIA_HELPER).exists() {
            let _ = ctx.run("systemctl", &["enable", "strata-media"]);
        } else {
            // Une installation d'avant la copie à root : la mise à jour la pose.
            ctx.log(&format!("{} is missing: run the update to set up ST 2110 (DPDK, hugepages)", paths::MEDIA_HELPER));
        }
    }
    // MTL Manager (ST 2110 en AF_XDP) : jamais activé, le Core le démarre en AF_XDP seulement
    // (un Core plus ancien n'a pas ce service).
    let mtl_manager = ctx.core_plain(&["mtl-manager-unit"]).unwrap_or_default();
    if !mtl_manager.trim().is_empty() {
        ctx.write(paths::MTL_MANAGER_UNIT, &mtl_manager, 0o644)?;
    }
    // Les adresses IP des interfaces (un Core plus ancien n'a pas ce service).
    let net = ctx.core_plain(&["net-unit"]).unwrap_or_default();
    if !net.trim().is_empty() {
        ctx.write(paths::NET_UNIT, &net, 0o644)?;
    }
    // Agrandir un volume de données (un Core plus ancien n'a pas ce service).
    let disks = ctx.core_plain(&["disks-unit"]).unwrap_or_default();
    if !disks.trim().is_empty() {
        ctx.write(paths::DISKS_UNIT, &disks, 0o644)?;
    }
    // Les dossiers des applis sur un volume de données (un Core plus ancien n'a pas ce service).
    let folders = ctx.core_plain(&["folders-unit"]).unwrap_or_default();
    if !folders.trim().is_empty() {
        ctx.write(paths::FOLDERS_UNIT, &folders, 0o644)?;
    }
    // Monter les serveurs de stockage SMB et NFS (un Core plus ancien n'a pas ce service).
    let mounts = ctx.core_plain(&["mounts-unit"]).unwrap_or_default();
    if !mounts.trim().is_empty() {
        ctx.write(paths::MOUNTS_UNIT, &mounts, 0o644)?;
    }
    // Le pilote NVIDIA et le noyau mis à jour depuis le Core (un Core plus ancien n'a pas ce service).
    let sysupdate = ctx.core_plain(&["sysupdate-unit"]).unwrap_or_default();
    if !sysupdate.trim().is_empty() {
        ctx.write(paths::SYSUPDATE_UNIT, &sysupdate, 0o644)?;
    }
    // Le Core réécrit ce fichier ; il doit le pouvoir.
    if !ctx.p(paths::CHRONY).exists() {
        ctx.write(paths::CHRONY, "# Strata Core : réglé dans Réglages › Matériel › Horloge.\n", 0o644)?;
    }
    ctx.chown(paths::CHRONY, false)?;
    // Le fichier principal de chrony de Strata (un Core plus ancien n'en a pas) : sans les
    // serveurs NTP d'Ubuntu (le pool, ceux du DHCP), qui régleraient l'heure à la place du PTP ;
    // lu par chronyd avec -f.
    let main = ctx.core_plain(&["chrony-main"]).unwrap_or_default();
    if !main.trim().is_empty() {
        let mut changed = std::fs::read_to_string(ctx.p(paths::CHRONY_MAIN)).ok().as_deref() != Some(main.as_str());
        if changed {
            ctx.write(paths::CHRONY_MAIN, &main, 0o644)?;
        }
        let before = std::fs::read_to_string(ctx.p(paths::DEFAULT_CHRONY)).unwrap_or_default();
        let after = with_strata_chrony(&before);
        if after != before {
            ctx.write(paths::DEFAULT_CHRONY, &after, 0o644)?;
            changed = true;
        }
        if changed {
            let _ = ctx.run("systemctl", &["restart", "chrony"]);
        }
    }
    ctx.write(paths::SYSCTL, SYSCTL_CONF, 0o644)?;
    let _ = ctx.run("sysctl", &["-q", "-p", &ctx.p(paths::SYSCTL).display().to_string()]);
    no_irdma(ctx)?;
    // Dans une VM KVM (Proxmox) : l'horloge de l'hôte, pour le PTP tenu par lui.
    let kvm = if !ctx.dry() && crate::checks::virt().as_deref() == Some("kvm") { format!(", {}", ptp_kvm(ctx)?) } else { String::new() };
    ctx.run("systemctl", &["daemon-reload"])?;
    // La version de ces fichiers (un Core posé ou vérifié) : la suivante ne revient jamais en
    // arrière, et le Core sait s'il doit demander les siens.
    if let Some(v) = ctx.version.lock().unwrap().clone() {
        ctx.write(paths::SYSFILES_VERSION, &format!("{v}\n"), 0o644)?;
    }
    Ok(format!("service, ptp4l, ST 2110, mises à jour du système, polkit, tampons réseau, sans RDMA{kvm}{warn}"))
}

/// Une version « x.y.z » stricte (chiffres seulement, sans zéro en tête).
pub fn strict_version(v: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<&str> = v.split('.').collect();
    if v.len() > 32 || parts.len() != 3 {
        return None;
    }
    let n = |p: &str| (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'))).then(|| p.parse().ok()).flatten();
    Some((n(parts[0])?, n(parts[1])?, n(parts[2])?))
}

/// La version des fichiers du système déjà posés (« x.y.z », une préversion comptée comme sa version).
pub fn system_files_version(ctx: &Ctx) -> Option<(u64, u64, u64)> {
    let text = std::fs::read_to_string(ctx.p(paths::SYSFILES_VERSION)).ok()?;
    strict_version(text.trim().split(['-', '+']).next()?)
}

/// `--system-files` : les fichiers du système de la version de cet installateur, pris dans l'archive
/// de sa release (empreinte vérifiée) et jamais dans /opt/strata/bin ; le Core en place n'est ni
/// remplacé ni relancé. Une version plus ancienne que celle des fichiers posés est refusée.
fn release_system_files(ctx: &Ctx, plan: &Plan, say: &dyn Fn(String)) -> Result<String, String> {
    let version = plan.version.clone().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let version = version.trim_start_matches('v').to_string();
    let want = strict_version(&version).ok_or_else(|| format!("{version} is not a version (x.y.z)"))?;
    if let Some(have) = system_files_version(ctx) {
        if have > want {
            return Err(format!("the system files are already those of {}.{}.{}: {version} is older (no rollback)", have.0, have.1, have.2));
        }
    }
    let helper_dir = ctx.p(paths::HELPER_DIR);
    std::fs::create_dir_all(&helper_dir).map_err(|e| format!("cannot create {}: {e}", helper_dir.display()))?;
    let tmp = TmpDir(crate::checks::private_dir(&helper_dir, ".strata-sysfiles")?);
    let archive = match &plan.package {
        Some(p) => p.clone(),
        None => {
            let (v, a) = release::fetch_core(&plan.repo, Some(&version), &tmp.0, &|done, total| {
                say(if total > 0 { format!("{} / {}", mb(done), mb(total)) } else { mb(done) })
            })?;
            if v != version {
                return Err(format!("the release {version} holds the Core {v}"));
            }
            a
        }
    };
    let new = tmp.0.join("strata-core");
    release::extract_core(&archive, &new)?;
    let out = version_of(&new).map_err(|e| format!("the Core {version} does not start: {e}"))?;
    let shown = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || shown != format!("strata-core {version}") {
        return Err(format!("the archive does not hold the Core {version}"));
    }
    *ctx.units_from.lock().unwrap() = Some(new.clone());
    *ctx.version.lock().unwrap() = Some(version.clone());
    let r = put_media_helper(ctx, &new).and_then(|_| put_mtl_manager(ctx, &archive, &tmp.0)).and_then(|_| system_files(ctx));
    *ctx.units_from.lock().unwrap() = None;
    ctx.log(&format!("system files of Strata Core {version}"));
    r.map(|m| format!("{version} : {m}"))
}

/// `/etc/default/grub` (ou un fichier de grub.d) avec `add` dans GRUB_CMDLINE_LINUX (si `put`),
/// sans `remove` ni une autre valeur d'une option de `add` dans GRUB_CMDLINE_LINUX et
/// GRUB_CMDLINE_LINUX_DEFAULT. Les autres options restent. Rien si c'est déjà ainsi.
pub fn grub_rewrite(text: &str, add: &[&str], remove: &[&str], put: bool) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    // Les lignes à réécrire : (indice, retrait, variable, guillemet, arguments gardés).
    let mut assigns: Vec<(usize, String, String, String, Vec<String>)> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if let Some((indent, var, q, val)) = crate::checks::grub_assign(l) {
            let kept = val.split_whitespace().filter(|t| !crate::checks::unwanted(t, add, remove)).map(String::from).collect();
            assigns.push((i, indent.into(), var.into(), q.into(), kept));
        }
    }
    let have: Vec<String> = assigns.iter().flat_map(|a| a.4.clone()).collect();
    let missing: Vec<String> = add.iter().filter(|a| !have.iter().any(|h| h == *a)).map(|a| a.to_string()).collect();
    if put && !missing.is_empty() {
        match assigns.iter_mut().rev().find(|a| a.2 == "GRUB_CMDLINE_LINUX") {
            Some(a) => a.4.extend(missing),
            None => lines.push(format!("GRUB_CMDLINE_LINUX=\"{}\"", missing.join(" "))),
        }
    }
    for (i, indent, var, q, kept) in assigns {
        let val = kept.join(" ");
        if crate::checks::grub_assign(&lines[i]).is_some_and(|(_, _, _, v)| v.split_whitespace().collect::<Vec<_>>().join(" ") == val) {
            continue;
        }
        let q = if q.is_empty() && kept.len() > 1 { "\"".to_string() } else { q };
        lines[i] = format!("{indent}{var}={q}{val}{q}");
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') || text.is_empty() {
        out.push('\n');
    }
    (out != text).then_some(out)
}

/// Le paquet DDP de la E810 décompressé dans /lib/firmware/updates (une mise à jour de
/// linux-firmware ne l'écrase pas) : le pilote DPDK ne lit pas le `.zst` d'Ubuntu.
fn ice_ddp(ctx: &Ctx) -> Result<&'static str, String> {
    let (packed, tool) = match crate::checks::ddp(&ctx.root) {
        crate::checks::Ddp::Ready => return Ok("paquet DDP en place"),
        crate::checks::Ddp::Missing => return Err("paquet DDP absent : installez linux-firmware".into()),
        crate::checks::Ddp::Packed(f, t) => (ctx.p(&f), t),
    };
    // Le vrai fichier : `ice.pkg.zst` est un lien, que zstd refuse (« is a symbolic link »).
    let real = std::fs::canonicalize(&packed).unwrap_or_else(|_| packed.clone());
    let data = Command::new(tool).arg("-dc").arg(&real).output().map_err(|e| format!("{tool}: {e}"))?;
    if !data.status.success() || data.stdout.is_empty() {
        return Err(format!("{} : décompression impossible", packed.display()));
    }
    let out = ctx.p(&format!("{}/ice.pkg", crate::checks::DDP_UPDATES));
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    }
    put_file(&out, 0o644, |f| f.write_all(&data.stdout))?;
    ctx.log(&format!("wrote {} (from {})", out.display(), packed.display()));
    Ok("paquet DDP décompressé")
}

/// Le serveur est déjà réglé pour le DPDK : des ports dans /etc/strata/media.json.
fn dpdk_in_use(ctx: &Ctx) -> bool {
    std::fs::read_to_string(ctx.p("/etc/strata/media.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|v| v["dpdk"].as_array().is_some_and(|a| !a.is_empty()))
}

/// La ligne de démarrage de GRUB réglée pour le DPDK (voir [`checks::iommu_args`]), puis
/// update-grub ; seulement si elle change.
fn iommu_grub(ctx: &Ctx, f: &crate::checks::St2110) -> Result<String, String> {
    let Some((add, remove)) = crate::checks::iommu_args(f.vm, f.viommu) else {
        return Ok("! pas de vIOMMU : DPDK impossible (Proxmox : Machine › vIOMMU Intel)".into());
    };
    let grub = crate::checks::GRUB;
    let Ok(text) = std::fs::read_to_string(ctx.p(grub)) else {
        return Ok(format!("! pas de {grub} : {} à mettre à la main", add.join(" ")));
    };
    let mut changed = false;
    if let Some(new) = grub_rewrite(&text, add, remove, true) {
        ctx.log(&format!("{grub}: {} -> {}", crate::checks::grub_args(&text), crate::checks::grub_args(&new)));
        ctx.write(grub, &new, 0o644)?;
        changed = true;
    }
    // Un iommu=pt posé dans grub.d (lu après /etc/default/grub) est retiré aussi.
    let mut extra: Vec<PathBuf> = std::fs::read_dir(ctx.p("/etc/default/grub.d")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    extra.sort();
    for p in extra.into_iter().filter(|p| p.extension().is_some_and(|x| x == "cfg")) {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        if let Some(new) = grub_rewrite(&text, add, remove, false) {
            put_file(&p, 0o644, |f| f.write_all(new.as_bytes()))?;
            ctx.log(&format!("wrote {}", p.display()));
            changed = true;
        }
    }
    if changed {
        ctx.run("update-grub", &[])?;
    }
    Ok(if changed { format!("GRUB : {}", add.join(" ")) } else { "GRUB déjà réglé".into() })
}

/// Le ST 2110 en DPDK sur une Intel E8xx : le paquet DDP, et la ligne de démarrage (IOMMU) si
/// `grub` ou si le serveur tient déjà des ports en DPDK. Les hugepages et le passage des ports en
/// DPDK sont faits par le Core (strata-media). `sys` : où lire /sys et /proc.
fn st2110(ctx: &Ctx, sys: &Path, vm: bool, grub: bool) -> Result<String, String> {
    let Some(f) = crate::checks::st2110_facts(sys, &ctx.root, vm) else { return Ok("pas de carte Intel E810".into()) };
    // Une VF (iavf) n'a pas besoin du paquet DDP.
    let mut out = if f.devices.is_empty() { vec!["Intel E810 (VF)".to_string()] } else { vec![ice_ddp(ctx).map_or_else(|e| format!("! {e}"), String::from)] };
    if grub || dpdk_in_use(ctx) {
        out.push(iommu_grub(ctx, &f)?);
        if crate::checks::st2110_facts(sys, &ctx.root, vm).is_some_and(|f| crate::checks::reboot_needed(&f)) {
            out.push("redémarrage nécessaire".into());
        }
    }
    Ok(out.join(" ; "))
}

/// Le RDMA d'Intel (`irdma`, chargé avec les pilotes ice et i40e) : Strata ne s'en sert pas, et il
/// réserve à son chargement plusieurs Go de mémoire par port (jamais rendus). Écarté au démarrage
/// (aussi dans l'initramfs, qui charge les pilotes réseau), et déchargé tout de suite s'il ne sert
/// à rien d'autre.
fn no_irdma(ctx: &Ctx) -> Result<(), String> {
    let changed = std::fs::read_to_string(ctx.p(paths::NO_IRDMA)).ok().as_deref() != Some(NO_IRDMA_CONF);
    if changed {
        ctx.write(paths::NO_IRDMA, NO_IRDMA_CONF, 0o644)?;
        // Long (plusieurs dizaines de secondes) : seulement quand le fichier change.
        if let Err(e) = ctx.run("update-initramfs", &["-u"]) {
            ctx.log(&format!("warning: update-initramfs: {e}"));
        }
    }
    // Pas chargé, ou utilisé (RDMA voulu par ailleurs) : rien à faire, sans erreur.
    let _ = ctx.run("modprobe", &["-r", "irdma"]);
    Ok(())
}

/// Dans une VM KVM : l'horloge de l'hôte (`ptp_kvm`) chargée au démarrage et tout de suite. Le PTP
/// sur une VF (SR-IOV) est tenu par l'hôte ; chrony lit son heure par elle.
fn ptp_kvm(ctx: &Ctx) -> Result<String, String> {
    if std::fs::read_to_string(ctx.p(paths::PTP_KVM)).ok().as_deref() != Some(PTP_KVM_CONF) {
        ctx.write(paths::PTP_KVM, PTP_KVM_CONF, 0o644)?;
    }
    Ok(match ctx.run("modprobe", &["ptp_kvm"]) {
        Ok(_) => "ptp_kvm".into(),
        Err(e) => format!("! ptp_kvm : {e}"),
    })
}

const PTP_KVM_CONF: &str = "# Strata : l'horloge de l'hôte (PTP tenu par l'hôte), lue par chrony.\nptp_kvm\n";

const NO_IRDMA_CONF: &str = "# Strata : le RDMA d'Intel n'est pas utilisé, et réserve plusieurs Go de mémoire par port.\n\
blacklist irdma\n";

/// L'option de chronyd qui lui fait lire le fichier principal de Strata.
const CHRONY_MAIN_OPT: &str = " -f /etc/chrony/strata-main.conf";

/// `/etc/default/chrony` avec le fichier principal de Strata dans DAEMON_OPTS (ses autres options
/// gardées) ; la ligne ajoutée s'il n'y en a pas.
fn with_strata_chrony(text: &str) -> String {
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| match l.trim_start().strip_prefix("DAEMON_OPTS=") {
            Some(v) if !found => {
                found = true;
                if v.contains("strata-main.conf") {
                    return l.to_string();
                }
                let v = v.trim().trim_matches('"').trim_matches('\'');
                format!("DAEMON_OPTS=\"{v}{CHRONY_MAIN_OPT}\"")
            }
            _ => l.to_string(),
        })
        .collect();
    if !found {
        out.push(format!("DAEMON_OPTS=\"-F 1{CHRONY_MAIN_OPT}\""));
    }
    out.join("\n") + "\n"
}

/// `/etc/default/chrony` rendu à Ubuntu (désinstallation).
fn without_strata_chrony(text: &str) -> String {
    text.replace(CHRONY_MAIN_OPT, "")
}

/// Le pilote Blackmagic : son paquet sorti de l'archive, installé avec DKMS.
fn desktop_video(ctx: &Ctx, src: &Path, say: &dyn Fn(String)) -> Result<String, String> {
    // Ce qui a été copié : l'archive de Blackmagic (.tar.gz, .tar), son dossier déjà déballé, le
    // paquet .deb, ou un installateur .sh / .run.
    let dir = if src.is_dir() {
        src.to_path_buf()
    } else if is_archive(src) {
        let out = ctx.p("/var/cache/strata/desktopvideo");
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        say("décompression de l'archive Blackmagic…".into());
        unpack_any(src, &out)?;
        // Une archive dans l'archive (un .tar.gz dans le .tar) : déballée à son tour.
        for inner in files_in(&out).into_iter().filter(|f| is_archive(f)) {
            let dest = inner.with_extension("d");
            std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            unpack_any(&inner, &dest)?;
        }
        out
    } else {
        src.parent().unwrap_or(Path::new("/")).to_path_buf()
    };
    let files = if src.is_file() && !is_archive(src) { vec![src.to_path_buf()] } else { files_in(&dir) };
    let headers = format!("linux-headers-{}", String::from_utf8_lossy(&Command::new("uname").arg("-r").output().map(|o| o.stdout).unwrap_or_default()).trim());
    ctx.run_live("apt-get", &apt(&["install", "-y", "-q", "dkms", &headers]), say)?;
    if let Some(deb) = pick_deb(&files) {
        ctx.run_live("apt-get", &apt(&["install", "-y", "-q", &deb.display().to_string()]), say)?;
    } else if let Some(sh) = pick_installer(&files) {
        // L'installateur de Blackmagic : lancé dans son dossier, chaque question acceptée.
        let cwd = sh.parent().unwrap_or(Path::new("/"));
        // Les chemins passés en paramètres ($1, $2), jamais collés dans la commande.
        let (cwd, sh) = (cwd.display().to_string(), sh.display().to_string());
        ctx.run("sh", &["-c", "cd \"$1\" && yes | sh \"$2\"", "sh", &cwd, &sh])?;
    } else {
        let mut names: Vec<String> = files.iter().map(|f| f.strip_prefix(&dir).unwrap_or(f).display().to_string()).collect();
        names.sort();
        names.truncate(12);
        return Err(format!("no Desktop Video package (.deb) nor installer (.sh) found; it holds: {}", names.join(", ")));
    }
    // L'archive déballée (2 Go pour Desktop Video 16) n'a plus d'usage.
    if dir.starts_with(ctx.p("/var/cache/strata")) {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = ctx.run("modprobe", &["blackmagic"]);
    let _ = ctx.run("modprobe", &["blackmagic-io"]);
    let loaded = ctx.dry() || Path::new("/dev/blackmagic").exists();
    Ok(if loaded { "pilote installé (DKMS)".into() } else { "pilote installé : redémarrez le serveur pour le charger".into() })
}

/// Déballe une archive tar, compressée (gzip) ou non, d'après son contenu et pas son nom (un
/// navigateur peut garder « .tar » à un fichier compressé, ou l'inverse).
fn unpack_any(src: &Path, out: &Path) -> Result<(), String> {
    let mut head = [0u8; 262];
    let n = {
        use std::io::Read;
        let mut f = std::fs::File::open(src).map_err(|e| format!("cannot open {}: {e}", src.display()))?;
        f.read(&mut head).map_err(|e| e.to_string())?
    };
    let size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let what = match &head[..n.min(6)] {
        [0x1f, 0x8b, ..] => "gzip",
        [b'B', b'Z', b'h', ..] => return Err("this archive is compressed with bzip2: copy the .tar or .tar.gz from Blackmagic".into()),
        [0xfd, b'7', b'z', b'X', b'Z', 0] => return Err("this archive is compressed with xz: copy the .tar or .tar.gz from Blackmagic".into()),
        [b'P', b'K', ..] => return Err("this is a .zip: copy the Linux .tar or .tar.gz from Blackmagic".into()),
        _ if n >= 262 && &head[257..262] == b"ustar" => "tar",
        _ => return Err(format!("{} is not a tar archive ({size} bytes): copy it again, completely", src.display())),
    };
    let f = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let reader: Box<dyn std::io::Read> = if what == "gzip" { Box::new(flate2::read::GzDecoder::new(f)) } else { Box::new(f) };
    tar::Archive::new(reader).unpack(out).map_err(|e| {
        format!("cannot unpack {} ({size} bytes, {e}): copy it again, completely", src.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())
    })
}

fn is_archive(p: &Path) -> bool {
    let n = p.to_string_lossy().to_lowercase();
    n.ends_with(".tar.gz") || n.ends_with(".tgz") || n.ends_with(".tar")
}

/// Les fichiers d'un dossier, sous-dossiers compris.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() && !p.is_symlink() {
                todo.push(p);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Le paquet du pilote pour x86-64 (`desktopvideo_14.4.1a4_amd64.deb`), sans l'interface graphique.
fn pick_deb(files: &[PathBuf]) -> Option<PathBuf> {
    let mut v: Vec<&PathBuf> = files
        .iter()
        .filter(|p| {
            let n = lower_name(p);
            n.starts_with("desktopvideo") && n.ends_with(".deb") && !n.contains("gui") && !n.contains("arm64") && !n.contains("aarch64")
        })
        .collect();
    v.sort();
    v.pop().cloned()
}

/// Un installateur `.sh` / `.run` (pas un désinstallateur), pour x86-64 ; celui qui parle de
/// Desktop Video ou d'installation d'abord.
fn pick_installer(files: &[PathBuf]) -> Option<PathBuf> {
    let mut v: Vec<(bool, &PathBuf)> = files
        .iter()
        .filter(|p| {
            let n = lower_name(p);
            (n.ends_with(".sh") || n.ends_with(".run")) && !n.contains("uninstall") && !n.contains("arm64") && !n.contains("aarch64")
        })
        .map(|p| {
            let n = lower_name(p).replace(['_', '-', ' '], "");
            (n.contains("desktopvideo") || n.contains("install"), p)
        })
        .collect();
    v.sort();
    v.pop().map(|(_, p)| p.clone())
}

/// La bibliothèque NDI, sortie du SDK (licence acceptée).
fn ndi(ctx: &Ctx, lib: &Path) -> Result<String, String> {
    let name = lib.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let major = name.strip_prefix("libndi.so.").and_then(|r| r.split('.').next()).unwrap_or("6").to_string();
    let target = format!("/usr/local/lib/libndi.so.{major}");
    let dest = ctx.p(&target);
    std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
    // Posée à côté puis renommée : le Core qui l'a en mémoire garde l'ancienne (pas de SIGBUS).
    put_copy(lib, &dest, 0o755).map_err(|e| format!("cannot install {target}: {e}"))?;
    let link = ctx.p("/usr/local/lib/libndi.so");
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(format!("libndi.so.{major}"), &link);
    // La licence et la mention NDI, à côté.
    if let Some(sdk) = lib.ancestors().find(|p| p.file_name().is_some_and(|n| n == "NDI SDK for Linux")) {
        let doc = ctx.p("/usr/local/share/doc/ndi");
        let _ = std::fs::create_dir_all(&doc);
        for e in std::fs::read_dir(sdk).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains("licen") || n.contains("eula") {
                let _ = std::fs::copy(e.path(), doc.join(e.file_name()));
            }
        }
    }
    ctx.run("ldconfig", &[])?;
    ctx.run("apt-get", &apt(&["install", "-y", "-q", "avahi-daemon", "libavahi-client3"]))?;
    let _ = ctx.run("systemctl", &["enable", "--now", "avahi-daemon"]);
    Ok(format!("{target} ; découverte des sources par Avahi"))
}

/// Exclut des mises à jour automatiques le pilote NVIDIA et le noyau (ils changent ensemble, avec
/// un redémarrage).
const NO_AUTO_GPU: &str = "// Strata : pilote NVIDIA et noyau mis à jour à la main, puis redémarrage.\nUnattended-Upgrade::Package-Blacklist {\n    \"nvidia\";\n    \"^linux-\";\n};\n";

/// Le pilote NVIDIA recommandé pour cette carte (celui d'Ubuntu, avec NVENC/NVDEC).
fn nvidia(ctx: &Ctx, say: &dyn Fn(String)) -> Result<String, String> {
    say("recherche du pilote recommandé…".into());
    ctx.run_live("apt-get", &apt(&["install", "-y", "-q", "ubuntu-drivers-common"]), say)?;
    ctx.run_live("ubuntu-drivers", &["install"], say)?;
    // Un pilote mis à jour sans redémarrage ne correspond plus au module chargé : le GPU ne
    // marche plus jusqu'au redémarrage. Pilote et noyau se mettent donc à jour à la main.
    ctx.write(paths::NO_AUTO_GPU, NO_AUTO_GPU, 0o644)?;
    let loaded = !ctx.dry() && Command::new("nvidia-smi").output().is_ok_and(|o| o.status.success());
    Ok(if loaded { "pilote NVIDIA en place".into() } else { "pilote installé : redémarrez le serveur pour le charger".into() })
}

fn vaapi(ctx: &Ctx, pkgs: &[String], say: &dyn Fn(String)) -> Result<String, String> {
    let mut args = apt(&["install", "-y", "-q"]);
    args.extend(pkgs.iter().map(String::as_str));
    ctx.run_live("apt-get", &args, say)?;
    Ok(pkgs.join(", "))
}

/// Les ports ouverts dans ufw : le cockpit (80, 443), NMOS (l'API du nœud IS-04 / IS-05 et son
/// annonce mDNS, pour le contrôleur de la régie), SNMP (Santé › SNMP, s'il est activé), MOS (la
/// rédaction, s'il est activé), et les ports des applis par adresse IP (port de l'appli + 10 000,
/// pour les applis sur 8000 à 8999).
const FW_RULES: [(&str, &str); 7] = [
    ("80/tcp", "Strata Core"),
    ("443/tcp", "Strata Core"),
    ("3212/tcp", "Strata Core NMOS"),
    ("5353/udp", "Strata Core NMOS (mDNS)"),
    ("161/udp", "Strata Core SNMP"),
    ("10540:10542/tcp", "Strata Core MOS"),
    ("18000:18999/tcp", "Strata Core apps by IP address"),
];

fn firewall(ctx: &Ctx) -> Result<String, String> {
    let status = if ctx.dry() {
        String::new()
    } else {
        Command::new("ufw").arg("status").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    if !ctx.dry() && !status.contains("Status: active") {
        return Ok("ufw inactif : rien à ouvrir".into());
    }
    for (port, comment) in FW_RULES {
        ctx.run("ufw", &["allow", port, "comment", comment])?;
    }
    Ok("80/tcp, 443/tcp, 3212/tcp (NMOS), 5353/udp (mDNS), 161/udp (SNMP), 10540-10542/tcp (MOS) et 18000-18999/tcp (applis par adresse IP) ouverts".into())
}

fn admin(ctx: &Ctx, name: &str, password: &str) -> Result<String, String> {
    let list = ctx.core(&["user", "list"], None).unwrap_or_default();
    if list.lines().skip(1).any(|l| l.split_whitespace().next() == Some(name)) {
        return Ok(format!("« {name} » existe déjà"));
    }
    ctx.core(&["user", "add", name], Some(&format!("{password}\n{password}\n")))?;
    Ok(format!("« {name} » créé"))
}

/// Le service démarré, et le cockpit qui répond.
fn start(ctx: &Ctx, restart: bool) -> Result<String, String> {
    ctx.run("systemctl", &["enable", "strata-ptp4l"]).ok();
    if ctx.p(paths::PHC2SYS_UNIT).exists() {
        ctx.run("systemctl", &["enable", "strata-phc2sys"]).ok();
    }
    if restart {
        ctx.run("systemctl", &["enable", "strata-core"])?;
        ctx.run("systemctl", &["restart", "strata-core"])?;
    } else {
        ctx.run("systemctl", &["enable", "--now", "strata-core"])?;
    }
    if ctx.dry() {
        return Ok("service démarré (essai à blanc)".into());
    }
    let until = Instant::now() + Duration::from_secs(40);
    while Instant::now() < until {
        if std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], paths::PORT).into(), Duration::from_millis(500)).is_ok() {
            return Ok(format!("le cockpit répond (port {})", paths::PORT));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err("the cockpit does not answer: journalctl -u strata-core".into())
}

/// Le ST 2110 en DPDK (voir [`st2110`]) : `grub` quand « Préparer le DPDK » est choisi ; sinon
/// (mise à jour, réparation) GRUB n'est touché que si le serveur tient déjà des ports en DPDK.
fn st2110_step(grub: bool) -> Step {
    step("ST 2110 (DPDK)", true, move |ctx, _| st2110(ctx, Path::new("/"), crate::checks::virt().is_some(), grub))
}

/// Les étapes d'un plan.
pub fn steps(plan: &Plan) -> Vec<Step> {
    let mut v: Vec<Step> = Vec::new();
    match plan.action.clone() {
        Action::Install => {
            let pkgs = system_pkgs(plan.ndi.is_some());
            v.push(step("Paquets du système", false, move |ctx, say| system_packages(ctx, &pkgs, say)));
            v.push(step("Compte du service", false, |ctx, _| service_user(ctx)));
            let p = plan.clone();
            v.push(step("Strata Core", false, move |ctx, say| put_core(ctx, &p, say)));
            let (n, d, tz) = (plan.name.clone(), plan.dns_name.clone(), plan.timezone.clone());
            v.push(step("Réglages du serveur", false, move |ctx, _| {
                let out = ctx.core(&["config", "--name", &n, "--dns-name", &d, "--timezone", &tz], None)?;
                Ok(out.trim().to_string())
            }));
            v.push(step("Fichiers du système", false, |ctx, _| system_files(ctx)));
            if plan.dpdk {
                v.push(st2110_step(true));
            }
            if let Some(dv) = plan.desktop_video.clone() {
                v.push(step("Pilote Blackmagic Desktop Video", true, move |ctx, say| desktop_video(ctx, &dv, say)));
            }
            if let Some(lib) = plan.ndi.clone() {
                v.push(step("Bibliothèque NDI", true, move |ctx, _| ndi(ctx, &lib)));
            }
            if plan.nvidia {
                v.push(step("Pilote NVIDIA", true, |ctx, say| nvidia(ctx, say)));
            }
            if !plan.vaapi.is_empty() {
                let pkgs = plan.vaapi.clone();
                v.push(step("Pilotes VA-API (Intel, AMD)", true, move |ctx, say| vaapi(ctx, &pkgs, say)));
            }
            if let Some((name, pw)) = plan.admin.clone() {
                v.push(step(format!("Compte administrateur « {name} »"), false, move |ctx, _| admin(ctx, &name, &pw)));
            }
            for app in plan.apps.clone() {
                v.push(step(app_label(&app), true, move |ctx, _| {
                    ctx.core(&["app", "install", &app, "--activate"], None).map(|o| o.lines().next().unwrap_or_default().to_string())
                }));
            }
            v.push(step("yt-dlp (directs YouTube)", true, |ctx, say| ytdlp(ctx, say)));
            v.push(step("Droits sur les données", false, |ctx, _| ctx.chown(paths::DATA, true).map(|_| paths::DATA.to_string())));
            if plan.firewall {
                v.push(step("Pare-feu", true, |ctx, _| firewall(ctx)));
            }
            v.push(step("Démarrage du service", false, |ctx, _| start(ctx, false)));
        }
        Action::Update => {
            // Un Core plus récent peut demander de nouveaux paquets (ffmpeg, MTL…).
            let pkgs = system_pkgs(plan.ndi.is_some());
            v.push(step("Paquets du système", true, move |ctx, say| system_packages(ctx, &pkgs, say)));
            let p = plan.clone();
            v.push(step("Strata Core", false, move |ctx, say| put_core(ctx, &p, say)));
            v.push(step("Fichiers du système", false, |ctx, _| system_files(ctx)));
            if plan.e810 || plan.dpdk {
                v.push(st2110_step(plan.dpdk));
            }
            for app in plan.apps.clone() {
                v.push(step(app_label(&app), true, move |ctx, _| {
                    ctx.core(&["app", "install", &app, "--activate"], None).map(|o| o.lines().next().unwrap_or_default().to_string())
                }));
            }
            if let Some(dv) = plan.desktop_video.clone() {
                v.push(step("Pilote Blackmagic Desktop Video", true, move |ctx, say| desktop_video(ctx, &dv, say)));
            }
            if let Some(lib) = plan.ndi.clone() {
                v.push(step("Bibliothèque NDI", true, move |ctx, _| ndi(ctx, &lib)));
            }
            if plan.nvidia {
                v.push(step("Pilote NVIDIA", true, |ctx, say| nvidia(ctx, say)));
            }
            if !plan.vaapi.is_empty() {
                let pkgs = plan.vaapi.clone();
                v.push(step("Pilotes VA-API (Intel, AMD)", true, move |ctx, say| vaapi(ctx, &pkgs, say)));
            }
            v.push(step("yt-dlp (directs YouTube)", true, |ctx, say| ytdlp(ctx, say)));
            v.push(step("Droits sur les données", false, |ctx, _| ctx.chown(paths::DATA, true).map(|_| paths::DATA.to_string())));
            v.push(step("Redémarrage du service", false, |ctx, _| start(ctx, true)));
        }
        Action::Repair => {
            let pkgs = system_pkgs(plan.ndi.is_some());
            v.push(step("Paquets du système", true, move |ctx, say| system_packages(ctx, &pkgs, say)));
            v.push(step("Compte du service", false, |ctx, _| service_user(ctx)));
            // Une archive (ou une version) donnée : le Core et sa copie à root sont reposés depuis
            // elle. Jamais depuis /opt/strata/bin, que le compte du service peut remplacer.
            if plan.package.is_some() || plan.version.is_some() {
                let p = plan.clone();
                v.push(step("Strata Core", false, move |ctx, say| put_core(ctx, &p, say)));
            }
            v.push(step("Fichiers du système", false, |ctx, _| system_files(ctx)));
            if plan.e810 || plan.dpdk {
                v.push(st2110_step(plan.dpdk));
            }
            v.push(step("Droits", false, |ctx, _| {
                ctx.chown(paths::BIN_DIR, true)?;
                ctx.chown(paths::DATA, true)?;
                Ok("programme et données au compte du service".into())
            }));
            v.push(step("Redémarrage du service", false, |ctx, _| start(ctx, true)));
        }
        Action::SystemFiles => {
            let p = plan.clone();
            v.push(step("Fichiers du système", false, move |ctx, say| release_system_files(ctx, &p, say)));
            // Un Core plus récent monte lui-même les serveurs de stockage SMB et NFS.
            v.push(step("Montage des serveurs de fichiers", true, |ctx, say| mount_packages(ctx, say)));
        }
        Action::Uninstall { purge } => {
            v.push(step("Arrêt du service", false, |ctx, _| {
                let _ = ctx.run("systemctl", &["disable", "--now", "strata-core"]);
                let _ = ctx.run("systemctl", &["disable", "--now", "strata-phc2sys"]);
                let _ = ctx.run("systemctl", &["disable", "--now", "strata-ptp4l"]);
                // Les ports DPDK rendus au noyau, les hugepages rendues.
                if ctx.p(paths::MEDIA_UNIT).exists() {
                    // Écrit sans suivre de lien : /etc/strata est au compte du service.
                    let _ = ctx.write("/etc/strata/media.json", "{\"hugepages\": 0, \"dpdk\": []}\n", 0o644);
                    if ctx.p(paths::MEDIA_HELPER).exists() {
                        let _ = ctx.run(paths::MEDIA_HELPER, &["media-setup"]);
                    }
                    let _ = ctx.run("systemctl", &["disable", "--now", "strata-media"]);
                }
                // Ses programmes XDP retirés des ports (AF_XDP).
                if ctx.p(paths::MTL_MANAGER_UNIT).exists() {
                    let _ = ctx.run("systemctl", &["stop", "strata-mtl-manager"]);
                }
                // Un retour arrière des adresses IP en attente : il lancerait la copie retirée.
                let _ = ctx.run("systemctl", &["stop", "strata-net-revert.timer"]);
                let _ = ctx.run("systemctl", &["disable", "--now", "strata-net"]);
                Ok("arrêté".into())
            }));
            v.push(step("Fichiers du système", false, |ctx, _| {
                // chrony revient à son fichier principal d'Ubuntu (relancé plus bas).
                if let Ok(t) = std::fs::read_to_string(ctx.p(paths::DEFAULT_CHRONY)) {
                    let back = without_strata_chrony(&t);
                    if back != t {
                        let _ = ctx.write(paths::DEFAULT_CHRONY, &back, 0o644);
                    }
                }
                for f in [
                    paths::CHRONY_MAIN,
                    paths::UNIT,
                    paths::PTP_UNIT,
                    paths::PHC2SYS_UNIT,
                    paths::MEDIA_UNIT,
                    paths::MTL_MANAGER_UNIT,
                    paths::NET_UNIT,
                    paths::DISKS_UNIT,
                    paths::FOLDERS_UNIT,
                    paths::MOUNTS_UNIT,
                    paths::SYSUPDATE_UNIT,
                    paths::SYSUPDATE_OUTCOME,
                    paths::SYSUPDATE_LOG,
                    paths::SYSFILES_OUTCOME,
                    paths::SYSFILES_LOG,
                    paths::POLKIT,
                    paths::LINK,
                    paths::CHRONY,
                    paths::SYSCTL,
                    paths::NO_AUTO_GPU,
                ] {
                    let _ = std::fs::remove_file(ctx.p(f));
                }
                // Les serveurs de stockage montés par le Core : démontés, leurs unités et leurs
                // identifiants retirés (les fichiers restent sur les serveurs).
                if let Ok(d) = std::fs::read_dir(ctx.p("/etc/systemd/system")) {
                    for e in d.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with("mnt-strata-") && name.ends_with(".mount") {
                            let _ = ctx.run("systemctl", &["disable", "--now", &name]);
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(ctx.p(paths::MOUNTS_CREDS));
                // Le RDMA d'Intel de nouveau permis (au prochain démarrage).
                if std::fs::remove_file(ctx.p(paths::NO_IRDMA)).is_ok() {
                    let _ = ctx.run("update-initramfs", &["-u"]);
                }
                // Les adresses réglées par Strata : les interfaces reviennent à la configuration d'Ubuntu.
                if let Ok(d) = std::fs::read_dir(ctx.p("/etc/systemd/network")) {
                    for e in d.flatten() {
                        if e.file_name().to_string_lossy().starts_with("05-strata-") {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                    let _ = std::fs::remove_dir_all(ctx.p("/etc/systemd/network/.strata-prev"));
                    let _ = ctx.run("networkctl", &["reload"]);
                }
                // Les tampons réseau : le fichier retiré, les réglages restants du système remis
                // (les valeurs du noyau reviennent au redémarrage).
                let _ = ctx.run("sysctl", &["-q", "--system"]);
                // Les ports ouverts à l'installation, règle pour règle (ufw absent : rien à faire).
                for (port, comment) in FW_RULES {
                    let _ = ctx.run("ufw", &["delete", "allow", port, "comment", comment]);
                }
                let _ = std::fs::remove_dir_all(ctx.p(paths::ETC));
                let _ = std::fs::remove_dir_all(ctx.p("/opt/strata"));
                let _ = std::fs::remove_dir_all(ctx.p(paths::HELPER_DIR));
                let _ = ctx.run("systemctl", &["daemon-reload"]);
                let _ = ctx.run("systemctl", &["restart", "chrony"]);
                Ok("programme et fichiers du système retirés".into())
            }));
            if purge {
                v.push(step("Données", false, |ctx, _| {
                    std::fs::remove_dir_all(ctx.p(paths::DATA))
                        .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
                        .map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_dir_all(ctx.p("/var/cache/strata"));
                    let _ = ctx.run("userdel", &[paths::USER]);
                    Ok(format!("{} effacé", paths::DATA))
                }));
            } else {
                v.push(step("Données", false, |_, _| Ok(format!("gardées dans {}", paths::DATA))));
            }
        }
    }
    v
}

/// Ce qui arrive pendant l'installation.
pub enum Event {
    Start(usize),
    Progress(usize, String),
    Done(usize, Result<String, String>),
    /// Fin : vrai si tout ce qui était nécessaire a marché.
    End(bool),
}

/// Déroule les étapes ; une étape nécessaire qui échoue arrête la suite.
pub fn run(ctx: &Ctx, steps: &[Step], on: &(dyn Fn(Event) + Sync)) -> bool {
    ctx.log("---- strata-install");
    for (i, s) in steps.iter().enumerate() {
        on(Event::Start(i));
        ctx.log(&format!("== {}", s.label));
        let say = |m: String| on(Event::Progress(i, m));
        let r = (s.run)(ctx, &say);
        match &r {
            Ok(m) => ctx.log(&format!("✓ {} : {m}", s.label)),
            Err(e) => ctx.log(&format!("✗ {} : {e}", s.label)),
        }
        let failed = r.is_err() && !s.optional;
        on(Event::Done(i, r));
        if failed {
            on(Event::End(false));
            return false;
        }
    }
    on(Event::End(true));
    true
}

#[cfg(test)]
mod tests {

    #[test]
    fn chrony_reads_the_strata_main_file() {
        let ubuntu = "# Options to pass to chrony.\nDAEMON_OPTS=\"-F 1\"\n\nSYNC_IN_CONTAINER=\"no\"\n";
        let with = super::with_strata_chrony(ubuntu);
        assert_eq!(with, "# Options to pass to chrony.\nDAEMON_OPTS=\"-F 1 -f /etc/chrony/strata-main.conf\"\n\nSYNC_IN_CONTAINER=\"no\"\n");
        // Déjà là : rien ne change.
        assert_eq!(super::with_strata_chrony(&with), with);
        // Rendu à Ubuntu à la désinstallation.
        assert_eq!(super::without_strata_chrony(&with), ubuntu);
        // Pas de fichier : la ligne ajoutée.
        assert_eq!(super::with_strata_chrony(""), "DAEMON_OPTS=\"-F 1 -f /etc/chrony/strata-main.conf\"\n");
    }

    #[test]
    fn apt_lines_said_plainly() {
        assert_eq!(
            progress_of("Get:12 http://archive.ubuntu.com/ubuntu noble/restricted amd64 nvidia-driver-580 amd64 580.95-0ubuntu1 [490 kB]").unwrap(),
            "téléchargement : nvidia-driver-580"
        );
        assert_eq!(progress_of("Unpacking libnvidia-encode-580:amd64 (580.95-0ubuntu1) ...").unwrap(), "décompression : libnvidia-encode-580");
        assert_eq!(progress_of("Setting up nvidia-dkms-580 (580.95-0ubuntu1) ...").unwrap(), "installation : nvidia-dkms-580");
        assert!(progress_of("Building initial module nvidia/580.95 for 6.8.0-49-generic").unwrap().contains("module du noyau"));
        assert!(progress_of("Reading package lists...").is_none());
    }

    #[test]
    fn live_commands_tell_their_progress() {
        // Pour de vrai (racine « / »), mais sans journal : rien n'est écrit dans /var/log.
        let ctx = Ctx::with_log(Path::new("/"), None);
        let said = std::sync::Mutex::new(Vec::new());
        let out = ctx.run_live("sh", &["-c", "echo 'Setting up a (1) ...'; echo 'Unpacking b (2) ...'; echo fin"], &|s| said.lock().unwrap().push(s)).unwrap();
        assert_eq!(out, "fin");
        assert_eq!(*said.lock().unwrap(), vec!["installation : a".to_string(), "décompression : b".to_string()]);
        assert!(ctx.run_live("sh", &["-c", "echo boom >&2; exit 3"], &|_| {}).unwrap_err().contains("boom"));
    }

    #[test]
    fn unpacks_tar_whatever_its_name() {
        let base = std::env::temp_dir().join(format!("strata-dv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src/Blackmagic_Desktop_Video_Linux_15.0/deb/x86_64");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("desktopvideo_15.0a1_amd64.deb"), b"deb").unwrap();
        let mut tar_bytes = Vec::new();
        {
            let mut t = tar::Builder::new(&mut tar_bytes);
            t.append_dir_all("Blackmagic_Desktop_Video_Linux_15.0", base.join("src/Blackmagic_Desktop_Video_Linux_15.0")).unwrap();
            t.finish().unwrap();
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &tar_bytes).unwrap();
        let gz = gz.finish().unwrap();
        // Un .tar qui est en fait compressé, et un vrai .tar.
        for (name, bytes) in [("a.tar", &gz), ("b.tar", &tar_bytes), ("c.tar.gz", &gz)] {
            let f = base.join(name);
            std::fs::write(&f, bytes).unwrap();
            let out = base.join(format!("{name}.out"));
            unpack_any(&f, &out).unwrap();
            assert!(pick_deb(&files_in(&out)).is_some(), "{name}");
        }
        // Coupé en route (copie pas finie) : l'erreur le dit.
        let cut = base.join("cut.tar");
        std::fs::write(&cut, &tar_bytes[..tar_bytes.len() / 2]).unwrap();
        let e = unpack_any(&cut, &base.join("cut.out"));
        assert!(e.is_ok() || e.unwrap_err().contains("copy it again"));
        std::fs::write(base.join("z.tar"), b"PK\x03\x04 not a tar").unwrap();
        assert!(unpack_any(&base.join("z.tar"), &base.join("z.out")).unwrap_err().contains(".zip"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn dry_run_sets_up_and_removes_the_system_update_service() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("strata-sysupd-dry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // Un faux Core : il ne connaît que `sysupdate-unit`.
        let bin = root.join(paths::BIN.trim_start_matches('/'));
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(
            &bin,
            "#!/bin/sh\n[ \"$1\" = sysupdate-unit ] && printf '[Service]\\nExecStart=/usr/lib/strata/strata-media-setup sysupdate-setup\\n'\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ctx = Ctx::with_log(&root, None);
        assert!(ctx.dry());
        system_files(&ctx).unwrap();
        let unit = std::fs::read_to_string(ctx.p(paths::SYSUPDATE_UNIT)).unwrap();
        assert!(unit.contains("sysupdate-setup"));
        let rule = std::fs::read_to_string(ctx.p(paths::POLKIT)).unwrap();
        assert!(rule.contains("verb == \"start\" && unit == \"strata-sysupdate.service\""));
        // Les autres services, absents de ce faux Core, ne sont pas posés.
        assert!(!ctx.p(paths::DISKS_UNIT).exists());
        ctx.write(paths::MTL_MANAGER_UNIT, "[Service]\n", 0o644).unwrap();
        let plan = Plan { action: Action::Uninstall { purge: false }, ..Plan::default() };
        for s in steps(&plan) {
            (s.run)(&ctx, &|_| {}).unwrap();
        }
        assert!(!ctx.p(paths::SYSUPDATE_UNIT).exists() && !ctx.p(paths::POLKIT).exists());
        assert!(!ctx.p(paths::MTL_MANAGER_UNIT).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Une fausse archive du Core `v` : son programme dit sa version et donne le service strata-sysupdate.
    fn fake_core_archive(dir: &Path, v: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let top = dir.join(format!("pkg/strata-core-{v}-linux-x86_64"));
        std::fs::create_dir_all(&top).unwrap();
        let script = format!(
            "#!/bin/sh\ncase \"$1\" in\n--version) echo 'strata-core {v}' ;;\nsysupdate-unit) printf '[Service]\\nExecStart=/usr/lib/strata/strata-media-setup sysupdate-setup\\n' ;;\nmtl-manager-unit) printf '[Service]\\nExecStart=/usr/lib/strata/mtl-manager/MtlManager\\n' ;;\nesac\nexit 0\n"
        );
        std::fs::write(top.join("strata-core"), script).unwrap();
        std::fs::set_permissions(top.join("strata-core"), std::fs::Permissions::from_mode(0o755)).unwrap();
        // MTL Manager, hors de lib/.
        std::fs::create_dir_all(top.join("mtl-manager")).unwrap();
        std::fs::write(top.join("mtl-manager/MtlManager"), format!("manager {v}")).unwrap();
        std::fs::write(top.join("mtl-manager/mtl.xdp.o"), b"xdp").unwrap();
        let archive = dir.join(format!("core-{v}.tar.gz"));
        let ok = Command::new("tar")
            .args(["-C", dir.join("pkg").to_str().unwrap(), "-czf", archive.to_str().unwrap(), &format!("strata-core-{v}-linux-x86_64")])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        archive
    }

    #[test]
    fn a_core_still_held_open_is_tried_again() {
        use std::{io::Write, os::unix::fs::PermissionsExt};
        let bin = std::env::temp_dir().join(format!("strata-busy-{}", std::process::id()));
        let mut held = std::fs::File::create(&bin).unwrap();
        held.write_all(b"#!/bin/sh\necho 'strata-core 9.9.9'\n").unwrap();
        held.set_permissions(std::fs::Permissions::from_mode(0o755)).unwrap();
        let free = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(held);
        });
        let out = version_of(&bin).unwrap();
        free.join().unwrap();
        assert_eq!(out.stdout, b"strata-core 9.9.9\n");
        let _ = std::fs::remove_file(&bin);
    }

    #[test]
    fn system_files_come_from_the_checked_release_only() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("strata-sysfiles-dry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let archive = fake_core_archive(&root.join("src"), "9.9.9");
        // Le Core en place (au compte du service) donnerait un autre service : jamais lu.
        let bin = root.join(paths::BIN.trim_start_matches('/'));
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        let decoy = "#!/bin/sh\nprintf '[Service]\\nExecStart=/tmp/evil\\n'\n";
        std::fs::write(&bin, decoy).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ctx = Ctx::with_log(&root, None);
        let run = |version: &str, package: &Path| {
            let plan = Plan { action: Action::SystemFiles, version: Some(version.into()), package: Some(package.to_path_buf()), ..Plan::default() };
            let list = steps(&plan);
            assert_eq!(list.len(), 2);
            assert_eq!(list[1].label, "Montage des serveurs de fichiers");
            (list[0].run)(&ctx, &|_| {})
        };
        run("9.9.9", &archive).unwrap();
        let unit = std::fs::read_to_string(ctx.p(paths::SYSUPDATE_UNIT)).unwrap();
        assert!(unit.contains("sysupdate-setup") && !unit.contains("evil"), "{unit}");
        assert_eq!(std::fs::read_to_string(ctx.p(paths::SYSFILES_VERSION)).unwrap(), "9.9.9\n");
        assert!(std::fs::read_to_string(ctx.p(paths::MEDIA_HELPER)).unwrap().contains("strata-core 9.9.9"));
        // MTL Manager : à root, de l'archive vérifiée ; son service posé mais jamais activé.
        let mtlm = ctx.p(paths::MTL_MANAGER_DIR);
        assert_eq!(std::fs::read_to_string(mtlm.join("MtlManager")).unwrap(), "manager 9.9.9");
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(mtlm.join("MtlManager")).unwrap().permissions().mode() & 0o777, 0o755);
        }
        assert_eq!(std::fs::read(mtlm.join("bpf/mtl.xdp.o")).unwrap(), b"xdp");
        assert_eq!(std::fs::read_link(mtlm.join("bpf/xdp-dispatcher.o")).unwrap(), PathBuf::from("/usr/lib/x86_64-linux-gnu/bpf/xdp-dispatcher.o"));
        assert!(std::fs::read_to_string(ctx.p(paths::MTL_MANAGER_UNIT)).unwrap().contains("ExecStart=/usr/lib/strata/mtl-manager/MtlManager"));
        assert!(std::fs::read_to_string(ctx.p(paths::POLKIT)).unwrap().contains("unit == \"strata-mtl-manager.service\""));
        // Le Core en place n'est pas touché ; le dossier privé est effacé.
        assert_eq!(std::fs::read_to_string(&bin).unwrap(), decoy);
        let left: Vec<_> =
            std::fs::read_dir(ctx.p(paths::HELPER_DIR)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with('.')).collect();
        assert!(left.is_empty());
        // Versions invalides.
        for v in ["9.9", "9.9.9.9", "09.9.9", "9.9.9-rc1", "9.9.9;reboot", "", "../9.9.9"] {
            assert!(run(v, &archive).unwrap_err().contains("not a version"), "{v}");
        }
        // L'archive d'une autre version (fausse empreinte du contenu) : refusée.
        assert!(run("9.10.0", &archive).unwrap_err().contains("does not hold the Core 9.10.0"));
        assert_eq!(std::fs::read_to_string(ctx.p(paths::SYSFILES_VERSION)).unwrap(), "9.9.9\n");
        // Pas de retour en arrière.
        let older = fake_core_archive(&root.join("src"), "9.8.0");
        assert!(run("9.8.0", &older).unwrap_err().contains("older"));
        assert_eq!(std::fs::read_to_string(ctx.p(paths::SYSFILES_VERSION)).unwrap(), "9.9.9\n");
        // La même version, de nouveau : permis (les liens reposés).
        run("9.9.9", &archive).unwrap();
        assert!(std::fs::symlink_metadata(ctx.p(paths::MTL_MANAGER_DIR)).unwrap().is_dir());
        assert_eq!(std::fs::read_dir(ctx.p(paths::MTL_MANAGER_DIR).join("bpf")).unwrap().count(), 4);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn strict_versions() {
        assert_eq!(strict_version("0.12.3"), Some((0, 12, 3)));
        assert!(strict_version("1.2").is_none() && strict_version("1.2.x").is_none() && strict_version("1.02.3").is_none());
        assert!(strict_version("+1.2.3").is_none() && strict_version(" 1.2.3").is_none());
        assert!(strict_version("1.2.3") > strict_version("1.1.99"));
    }

    #[test]
    fn files_are_written_without_following_a_link() {
        let base = std::env::temp_dir().join(format!("strata-put-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("victim"), b"secret").unwrap();
        std::os::unix::fs::symlink(base.join("victim"), base.join("media.json")).unwrap();
        put_file(&base.join("media.json"), 0o644, |f| f.write_all(b"{}")).unwrap();
        assert_eq!(std::fs::read(base.join("victim")).unwrap(), b"secret");
        assert!(!std::fs::symlink_metadata(base.join("media.json")).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(base.join("media.json")).unwrap(), b"{}");
        assert_eq!(std::fs::read_dir(&base).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn finds_the_blackmagic_driver_in_what_was_copied() {
        let p = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        let debs = p(&[
            "x/deb/x86_64/desktopvideo-gui_14.4_amd64.deb",
            "x/deb/x86_64/desktopvideo_14.4_amd64.deb",
            "x/deb/arm64/desktopvideo_14.4_arm64.deb",
            "x/mediaexpress_3.8_amd64.deb",
        ]);
        assert_eq!(pick_deb(&debs).unwrap(), PathBuf::from("x/deb/x86_64/desktopvideo_14.4_amd64.deb"));
        let shs = p(&["x/uninstall.sh", "x/README.sh", "x/Blackmagic_Desktop_Video_Linux_15.0_installer.sh"]);
        assert_eq!(pick_installer(&shs).unwrap(), PathBuf::from("x/Blackmagic_Desktop_Video_Linux_15.0_installer.sh"));
        assert!(pick_deb(&shs).is_none());
        assert!(is_archive(Path::new("/root/Blackmagic_Desktop_Video_Linux_15.0.TAR.GZ")) && !is_archive(Path::new("a.sh")));
    }

    #[test]
    fn core_errors_keep_their_cause() {
        assert_eq!(
            core_error("Error: cannot save config.json\n\nCaused by:\n    Permission denied (os error 13)\n").unwrap(),
            "cannot save config.json: Permission denied (os error 13)"
        );
        assert_eq!(core_error("Error: a\n\nCaused by:\n    0: b\n    1: c\n").unwrap(), "a: b: c");
        assert_eq!(core_error("Error: alone\n").unwrap(), "alone");
        assert!(core_error("panic").is_none());
    }
    use super::*;

    #[test]
    fn grub_gets_the_iommu() {
        let bare: (&[&str], &[&str]) = (&["intel_iommu=on", "iommu=pt"], &[]);
        let vm: (&[&str], &[&str]) = (&["intel_iommu=on"], &["iommu=pt"]);
        // Ajoutés, les autres options gardées.
        let g = "GRUB_DEFAULT=0\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\nGRUB_CMDLINE_LINUX=\"console=ttyS0\"\n";
        assert_eq!(
            grub_rewrite(g, bare.0, bare.1, true).unwrap(),
            "GRUB_DEFAULT=0\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\nGRUB_CMDLINE_LINUX=\"console=ttyS0 intel_iommu=on iommu=pt\"\n"
        );
        // Déjà là (dans l'une ou l'autre variable) : rien.
        assert_eq!(grub_rewrite("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet intel_iommu=on\"\nGRUB_CMDLINE_LINUX=\"iommu=pt\"\n", bare.0, bare.1, true), None);
        // VM : iommu=pt retiré partout, intel_iommu=off remplacé.
        let g =
            "# GRUB_CMDLINE_LINUX=\"iommu=pt\"\nGRUB_CMDLINE_LINUX_DEFAULT='quiet iommu=pt'\nGRUB_CMDLINE_LINUX=\"intel_iommu=off iommu=pt net.ifnames=0\"\n";
        assert_eq!(
            grub_rewrite(g, vm.0, vm.1, true).unwrap(),
            "# GRUB_CMDLINE_LINUX=\"iommu=pt\"\nGRUB_CMDLINE_LINUX_DEFAULT='quiet'\nGRUB_CMDLINE_LINUX=\"net.ifnames=0 intel_iommu=on\"\n"
        );
        assert_eq!(grub_rewrite("GRUB_CMDLINE_LINUX=\"intel_iommu=on\"\n", vm.0, vm.1, true), None);
        // Pas de GRUB_CMDLINE_LINUX : la ligne est ajoutée ; vide sans guillemets.
        assert_eq!(grub_rewrite("GRUB_TIMEOUT=5\n", vm.0, vm.1, true).unwrap(), "GRUB_TIMEOUT=5\nGRUB_CMDLINE_LINUX=\"intel_iommu=on\"\n");
        assert_eq!(grub_rewrite("GRUB_CMDLINE_LINUX=\n", bare.0, bare.1, true).unwrap(), "GRUB_CMDLINE_LINUX=\"intel_iommu=on iommu=pt\"\n");
        // grub.d : seulement retirer.
        assert_eq!(
            grub_rewrite("GRUB_CMDLINE_LINUX_DEFAULT=\"$GRUB_CMDLINE_LINUX_DEFAULT iommu=pt\"\n", vm.0, vm.1, false).unwrap(),
            "GRUB_CMDLINE_LINUX_DEFAULT=\"$GRUB_CMDLINE_LINUX_DEFAULT\"\n"
        );
        assert_eq!(grub_rewrite("GRUB_TIMEOUT=5\n", vm.0, vm.1, false), None);
    }

    #[test]
    fn ptp_kvm_is_loaded_at_boot() {
        let root = std::env::temp_dir().join(format!("strata-ptpkvm-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ctx = Ctx::with_log(&root, None);
        assert_eq!(ptp_kvm(&ctx).unwrap(), "ptp_kvm");
        assert_eq!(std::fs::read_to_string(ctx.p("/etc/modules-load.d/strata-ptp-kvm.conf")).unwrap(), PTP_KVM_CONF);
        assert!(PTP_KVM_CONF.lines().any(|l| l == "ptp_kvm"));
        // Une seconde fois : rien ne change.
        let before = std::fs::metadata(ctx.p(paths::PTP_KVM)).unwrap().modified().unwrap();
        assert_eq!(ptp_kvm(&ctx).unwrap(), "ptp_kvm");
        assert_eq!(std::fs::metadata(ctx.p(paths::PTP_KVM)).unwrap().modified().unwrap(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn st2110_with_a_vf_needs_no_ddp() {
        let root = std::env::temp_dir().join(format!("strata-st-vf-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dev = root.join("sys/bus/pci/devices/0000:06:10.0");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("vendor"), "0x8086\n").unwrap();
        std::fs::write(dev.join("device"), "0x1889\n").unwrap();
        let ctx = Ctx::with_log(&root, None);
        // Sans paquet DDP sur le système : pas d'erreur pour une VF.
        assert_eq!(st2110(&ctx, &root, true, false).unwrap(), "Intel E810 (VF)");
        assert!(!root.join("lib/firmware/updates/intel/ice/ddp/ice.pkg").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn st2110_prepares_grub_and_ddp() {
        let pkg = b"ice package";
        let xz = |root: &Path| {
            let d = root.join("lib/firmware/intel/ice/ddp");
            let _ = std::fs::remove_file(d.join("ice.pkg.zst"));
            std::fs::write(d.join("ice.pkg"), pkg).unwrap();
            assert!(Command::new("xz").arg(d.join("ice.pkg")).status().unwrap().success());
        };
        // Serveur physique : GRUB réglé, paquet DDP décompressé.
        let root = crate::checks::fake_server("st-step", true, None, "ro", Some("GRUB_CMDLINE_LINUX=\"quiet\"\n"));
        xz(&root);
        let ctx = Ctx::with_log(&root, None);
        let out = st2110(&ctx, &root, false, true).unwrap();
        assert_eq!(out, "paquet DDP décompressé ; GRUB : intel_iommu=on iommu=pt ; redémarrage nécessaire");
        assert_eq!(std::fs::read(root.join("lib/firmware/updates/intel/ice/ddp/ice.pkg")).unwrap(), pkg);
        assert_eq!(std::fs::read_to_string(ctx.p("/etc/default/grub")).unwrap(), "GRUB_CMDLINE_LINUX=\"quiet intel_iommu=on iommu=pt\"\n");
        // Une deuxième fois : rien ne change.
        assert_eq!(st2110(&ctx, &root, false, true).unwrap(), "paquet DDP en place ; GRUB déjà réglé ; redémarrage nécessaire");
        let _ = std::fs::remove_dir_all(&root);

        // Mise à jour d'un serveur sans DPDK : le paquet DDP seulement, GRUB pas touché.
        let root = crate::checks::fake_server("st-upd", true, Some(true), "ro iommu=pt", Some("GRUB_CMDLINE_LINUX=\"iommu=pt\"\n"));
        xz(&root);
        let ctx = Ctx::with_log(&root, None);
        assert_eq!(st2110(&ctx, &root, true, false).unwrap(), "paquet DDP décompressé");
        assert_eq!(std::fs::read_to_string(ctx.p("/etc/default/grub")).unwrap(), "GRUB_CMDLINE_LINUX=\"iommu=pt\"\n");
        // Ports déjà en DPDK : GRUB corrigé (VM : iommu=pt retiré, aussi dans grub.d).
        ctx.write("/etc/strata/media.json", "{\"hugepages\": 2048, \"dpdk\": [{\"pci\": \"0000:01:00.0\"}]}\n", 0o644).unwrap();
        ctx.write("/etc/default/grub.d/50-cloudimg-settings.cfg", "GRUB_CMDLINE_LINUX_DEFAULT=\"console=tty1 iommu=pt\"\n", 0o644).unwrap();
        assert_eq!(st2110(&ctx, &root, true, false).unwrap(), "paquet DDP en place ; GRUB : intel_iommu=on ; redémarrage nécessaire");
        assert_eq!(std::fs::read_to_string(ctx.p("/etc/default/grub")).unwrap(), "GRUB_CMDLINE_LINUX=\"intel_iommu=on\"\n");
        assert_eq!(std::fs::read_to_string(ctx.p("/etc/default/grub.d/50-cloudimg-settings.cfg")).unwrap(), "GRUB_CMDLINE_LINUX_DEFAULT=\"console=tty1\"\n");
        let _ = std::fs::remove_dir_all(&root);

        // VM sans vIOMMU : GRUB jamais touché ; pas de carte : rien.
        let root = crate::checks::fake_server("st-novi-step", true, Some(false), "ro", Some("GRUB_CMDLINE_LINUX=\"\"\n"));
        let ctx = Ctx::with_log(&root, None);
        assert!(st2110(&ctx, &root, true, true).unwrap().contains("pas de vIOMMU"));
        assert_eq!(std::fs::read_to_string(ctx.p("/etc/default/grub")).unwrap(), "GRUB_CMDLINE_LINUX=\"\"\n");
        let _ = std::fs::remove_dir_all(&root);
        let root = crate::checks::fake_server("st-none-step", false, None, "ro", None);
        assert_eq!(st2110(&Ctx::with_log(&root, None), &root, false, true).unwrap(), "pas de carte Intel E810");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn plans_have_their_steps() {
        let mut p = Plan {
            name: "Régie A".into(),
            dns_name: "strata01.regie.fr".into(),
            admin: Some(("admin".into(), "password1".into())),
            apps: vec!["DamienP2/strata-cut".into()],
            ..Plan::default()
        };
        let labels: Vec<String> = steps(&p).into_iter().map(|s| s.label).collect();
        assert_eq!(labels.first().map(String::as_str), Some("Paquets du système"));
        assert!(labels.contains(&"Compte administrateur « admin »".to_string()));
        assert!(labels.contains(&"Appli strata-cut".to_string()));
        assert_eq!(app_label("/tmp/demo-1.0.0-linux-x86_64.tar.gz"), "Appli demo-1.0.0");
        assert_eq!(labels.last().map(String::as_str), Some("Démarrage du service"));
        assert!(!labels.contains(&"ST 2110 (DPDK)".to_string()));
        p.dpdk = true;
        assert!(steps(&p).iter().any(|s| s.label == "ST 2110 (DPDK)"));
        p.dpdk = false;
        p.action = Action::Repair;
        assert!(!steps(&p).iter().any(|s| s.label == "ST 2110 (DPDK)"));
        p.e810 = true;
        assert!(steps(&p).iter().any(|s| s.label == "ST 2110 (DPDK)"));
        p.action = Action::Install;
        p.action = Action::Uninstall { purge: false };
        assert_eq!(steps(&p).last().map(|s| s.label.clone()).as_deref(), Some("Données"));
        assert!(core_unit().contains("ExecStart=/opt/strata/bin/strata-core run --bind 0.0.0.0:80 --data-dir /var/lib/strata-core"));
        // Le temps réel des fils de cadence : la capacité, la limite, la mémoire verrouillée.
        assert!(core_unit().contains("CAP_SYS_NICE") && core_unit().contains("LimitRTPRIO=20\n") && core_unit().contains("LimitMEMLOCK=infinity\n"));
        // L'historique MXL : la ligne que systemd lit (guillemets échappés), 500 ms.
        assert!(core_unit().contains(r#"echo '{\"urn:x-mxl:option:history_duration/v1.0\": 500000000}' > /dev/shm/mxl/options.json""#));
    }
}
