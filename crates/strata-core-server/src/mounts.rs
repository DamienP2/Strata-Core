//! Les serveurs de stockage montés par le Core (un export NFS, un partage SMB qu'on demande de
//! monter) : chacun sous `/mnt/strata/<id>`, une place pour les espaces des applis comme un dossier
//! du serveur.
//!
//! Monter demande les droits root : le Core (sans droits) écrit la liste voulue dans
//! `/etc/strata/mounts.json` et relance `strata-mounts.service` (autorisé par polkit) ; ce service,
//! en root, lance `strata-core mounts-setup`, qui lit la liste (puis l'efface : elle porte les mots
//! de passe), vérifie chaque entrée, et tient une unité systemd par serveur
//! (`/etc/systemd/system/mnt-strata-<id>.mount`, activée pour les démarrages suivants) :
//!
//! - SMB 3 (`mount.cifs`, paquet `cifs-utils`) : utilisateur et mot de passe dans
//!   `/etc/strata-mounts/<id>.cred` (root, 0600), fichiers au compte du service (`uid`, `gid`) ;
//! - NFS v4 ou v3 (`mount.nfs`, paquet `nfs-common`), `hard` : une écriture attend le serveur plutôt
//!   que d'échouer ;
//! - `_netdev`, `nofail` : un NAS absent n'empêche jamais le serveur de démarrer.
//!
//! Les unités qui ne sont plus voulues sont démontées et retirées, leur fichier d'identifiants avec.
//! Le bilan (monté ou pourquoi pas, par serveur) reste dans `/run/strata-mounts.json`. Un montage qui
//! manque est réessayé toutes les minutes (`keep_up`, au rythme de `storehealth`).
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Où les serveurs sont montés.
pub const ROOT: &str = "/mnt/strata";
const REQUEST: &str = "/etc/strata/mounts.json";
const OUTCOME: &str = "/run/strata-mounts.json";
/// Les identifiants SMB (root seul).
const CREDS: &str = "/etc/strata-mounts";
const SYSTEMD: &str = "/etc/systemd/system";
const SERVICE: &str = "/etc/systemd/system/strata-mounts.service";

/// Le service `strata-mounts` (posé par l'installateur), lancé à la demande.
pub const UNIT: &str = "[Unit]\n\
Description=Strata: mounts the storage servers (SMB, NFS)\n\
After=network-online.target\n\
Wants=network-online.target\n\
\n\
[Service]\n\
Type=oneshot\n\
ExecStart=/usr/lib/strata/strata-media-setup mounts-setup\n";

/// Le point de montage d'un serveur.
pub fn point(id: &str) -> PathBuf {
    Path::new(ROOT).join(id)
}

fn unit_name(id: &str) -> String {
    format!("mnt-strata-{id}.mount")
}

/// Monté maintenant, d'après `/proc/self/mounts` (sans toucher au partage).
pub fn is_mounted(id: &str, mounts: &str) -> bool {
    let at = point(id);
    mounts.lines().any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() > 2 && Path::new(&crate::disks::unescape(f[1])) == at && matches!(f[2], "cifs" | "smb3" | "nfs" | "nfs4")
    })
}

/// Un serveur à monter, tel que le Core le demande au service root.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Wanted {
    pub id: String,
    /// `smb` ou `nfs`.
    pub kind: String,
    pub host: String,
    /// 0 : celui du protocole.
    pub port: u16,
    /// SMB : le partage.
    pub share: String,
    /// NFS : l'export.
    pub path: String,
    pub user: String,
    pub password: String,
    /// NFS : `4` ou `3`.
    pub version: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Request {
    mounts: Vec<Wanted>,
}

/// Le bilan du service : par serveur, None s'il est monté, sinon pourquoi.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Outcome {
    pub error: Option<String>,
    pub mounts: BTreeMap<String, Option<String>>,
}

/// Ce que le Core demande : les serveurs SMB à monter et les serveurs NFS.
pub fn wanted(data_dir: &Path) -> Vec<Wanted> {
    crate::storage::load(data_dir)
        .into_iter()
        .filter(|t| t.mounts())
        .map(|t| Wanted {
            id: t.id,
            kind: t.kind,
            host: t.host,
            port: t.port,
            share: t.share,
            path: t.path,
            user: t.user,
            password: t.password,
            version: t.version,
        })
        .collect()
}

/// Le dernier bilan, et quand le Core a demandé pour la dernière fois.
static LAST: Mutex<Option<Outcome>> = Mutex::new(None);
static TRIED: Mutex<Option<Instant>> = Mutex::new(None);
static SYNC: Mutex<()> = Mutex::new(());

/// Pourquoi ce serveur n'est pas monté, d'après le dernier bilan.
pub fn error_of(id: &str) -> Option<String> {
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let last = last.or_else(|| std::fs::read_to_string(OUTCOME).ok().and_then(|t| serde_json::from_str(&t).ok()))?;
    last.mounts.get(id).cloned().flatten().or(last.error)
}

/// Des unités de montage de Strata posées sur ce serveur.
fn units_present() -> bool {
    std::fs::read_dir(SYSTEMD).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("mnt-strata-")))
}

/// Demande au service root de monter ce qui est voulu, et de démonter le reste. Bloquant (une minute
/// ou deux au plus) ; un seul à la fois.
pub fn sync(data_dir: &Path) -> Result<(), String> {
    let _one = SYNC.lock().unwrap_or_else(|e| e.into_inner());
    *TRIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let want = wanted(data_dir);
    if want.is_empty() && !units_present() {
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Outcome::default());
        return Ok(());
    }
    let keep = |error: String| {
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Outcome { error: Some(error.clone()), mounts: BTreeMap::new() });
        Err(error)
    };
    if !Path::new(SERVICE).exists() {
        return keep("run the installer again: it sets up the mounts of the storage servers".into());
    }
    let _ = std::fs::remove_file(OUTCOME);
    // Les mots de passe : au seul compte du service, effacés par le service une fois lus.
    let req = Request { mounts: want };
    if let Err(e) = strata_core::files::write_json(Path::new(REQUEST), &req, true) {
        return keep(format!("cannot write {REQUEST}: {e}"));
    }
    let failed = crate::hardware::clock::run_for("systemctl", &["restart", "strata-mounts"], Duration::from_secs(240));
    let outcome: Option<Outcome> = std::fs::read_to_string(OUTCOME).ok().and_then(|t| serde_json::from_str(&t).ok());
    let _ = std::fs::remove_file(REQUEST);
    match outcome {
        Some(o) => {
            let err = o.error.clone();
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
            err.map_or(Ok(()), Err)
        }
        None => keep(format!("strata-mounts: {}", failed.unwrap_or_else(|| "no outcome".into()))),
    }
}

/// Après un changement des serveurs de stockage : monter, démonter, en tâche de fond.
pub fn sync_later(s: &crate::state::Shared) {
    let data = s.data_dir.clone();
    let s = s.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(e) = sync(&data) {
            tracing::warn!("montages : {e}");
        }
        s.revs.bump("storage");
    });
}

/// Un montage voulu qui manque (le NAS était éteint, le réseau coupé) : redemandé, une fois par
/// minute au plus.
pub fn keep_up(s: &crate::state::Shared) {
    let recent = TRIED.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < Duration::from_secs(60));
    if recent {
        return;
    }
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let want = wanted(&s.data_dir);
    // Au démarrage du Core : le bilan d'avant (des unités sans serveur voulu, à retirer).
    let first = TRIED.lock().unwrap_or_else(|e| e.into_inner()).is_none();
    if want.iter().any(|w| !is_mounted(&w.id, &mounts)) || (first && want.is_empty() && units_present()) {
        sync_later(s);
    }
}

// ---------- Côté root ----------

/// Un nom de serveur sûr pour une ligne de montage : lettres, chiffres, `.`, `-`, `:` et `[]` (IPv6).
fn host_ok(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && !h.starts_with('-') && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]_".contains(c))
}

/// Une entrée acceptable, vérifiée par root (la liste vient du compte du service).
pub fn check(w: &Wanted) -> Result<(), String> {
    if w.id.is_empty() || w.id.len() > 32 || !w.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return Err(format!("{:?}: not a storage server id", w.id));
    }
    if !host_ok(&w.host) {
        return Err("the server's name or address is not valid".into());
    }
    let clean = |v: &str| !v.chars().any(|c| c.is_control() || c == '\\' || c == '%' || c == '"');
    match w.kind.as_str() {
        "smb" => {
            if w.share.trim().is_empty() || w.share.len() > 255 || w.share != w.share.trim() || !clean(&w.share) || w.share.contains('/') {
                return Err("the share is not valid".into());
            }
            if [&w.user, &w.password].iter().any(|v| v.chars().any(char::is_control)) || w.user.contains('=') {
                return Err("the user or the password is not valid".into());
            }
        }
        "nfs" => {
            if !w.path.starts_with('/')
                || w.path.len() > 1024
                || !clean(&w.path)
                || w.path.chars().any(char::is_whitespace)
                || w.path.split('/').any(|p| p == "..")
            {
                return Err("the export is not valid".into());
            }
            if !matches!(w.version.as_str(), "3" | "4") {
                return Err("the NFS version is 3 or 4".into());
            }
        }
        _ => return Err("only SMB and NFS are mounted".into()),
    }
    Ok(())
}

/// Le fichier d'identifiants d'un partage SMB (`DOMAINE\utilisateur` donne le domaine) ; None :
/// en invité.
pub fn cred_text(w: &Wanted) -> Option<String> {
    if w.kind != "smb" || w.user.is_empty() {
        return None;
    }
    let (domain, user) = w.user.split_once('\\').map_or((None, w.user.as_str()), |(d, u)| (Some(d), u));
    let mut t = format!("username={user}\npassword={}\n", w.password);
    if let Some(d) = domain.filter(|d| !d.is_empty()) {
        t.push_str(&format!("domain={d}\n"));
    }
    Some(t)
}

/// L'unité de montage d'un serveur (`uid`, `gid` : le compte du service).
pub fn unit_text(w: &Wanted, uid: u32, gid: u32) -> Result<String, String> {
    check(w)?;
    let host = if w.host.contains(':') && !w.host.starts_with('[') { format!("[{}]", w.host) } else { w.host.clone() };
    let (what, kind, mut opts) = match w.kind.as_str() {
        "smb" => {
            let auth = if cred_text(w).is_some() { format!("credentials={CREDS}/{}.cred", w.id) } else { "guest".to_string() };
            let opts = vec![
                auth,
                format!("uid={uid}"),
                format!("gid={gid}"),
                "forceuid".into(),
                "forcegid".into(),
                "file_mode=0660".into(),
                "dir_mode=0770".into(),
                "vers=3".into(),
                "iocharset=utf8".into(),
            ];
            (format!("//{}/{}", w.host.trim_start_matches('[').trim_end_matches(']'), w.share), "cifs", opts)
        }
        _ => {
            let opts = vec![format!("vers={}", w.version), "hard".into(), "proto=tcp".into(), "timeo=600".into(), "retrans=2".into(), "noatime".into()];
            (format!("{host}:{}", w.path), "nfs", opts)
        }
    };
    let default_port = if kind == "cifs" { 445 } else { 2049 };
    if w.port > 0 && w.port != default_port {
        opts.push(format!("port={}", w.port));
    }
    opts.extend(["_netdev".to_string(), "nofail".to_string()]);
    // `%` ouvre un spécificateur de systemd ; refusé plus haut, doublé par sûreté.
    let what = what.replace('%', "%%");
    Ok(format!(
        "# Strata Core : le serveur de stockage {id} (Production › Serveurs de stockage). Réécrit par le Core.\n\
         [Unit]\n\
         Description=Strata: storage server {id}\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Mount]\n\
         What={what}\n\
         Where={where_}\n\
         Type={kind}\n\
         Options={opts}\n\
         TimeoutSec=30\n\
         ForceUnmount=yes\n\
         LazyUnmount=yes\n\
         \n\
         [Install]\n\
         WantedBy=remote-fs.target\n",
        id = w.id,
        where_ = point(&w.id).display(),
        opts = opts.join(","),
    ))
}

/// Le programme de montage manque : le paquet à installer.
fn helper_missing(kind: &str) -> Option<&'static str> {
    let (bin, pkg) = if kind == "smb" { ("mount.cifs", "cifs-utils") } else { ("mount.nfs", "nfs-common") };
    (!["/sbin", "/usr/sbin", "/bin", "/usr/bin"].iter().any(|d| Path::new(d).join(bin).exists())).then_some(pkg)
}

fn systemctl(args: &[&str], secs: u64) -> Result<(), String> {
    match crate::cmd::run("systemctl", args, Duration::from_secs(secs)) {
        Ok(d) if d.ok => Ok(()),
        Ok(d) => Err(d.stderr.trim().lines().last().unwrap_or("failed").to_string()),
        Err(crate::cmd::Fail::Spawn(e)) => Err(e),
        Err(crate::cmd::Fail::Timeout) => Err("no answer from the server (address, port or firewall)".into()),
    }
}

/// Ce que le noyau a dit d'un montage raté (« mount error(13): Permission denied »).
fn why_not(id: &str) -> String {
    let log = crate::cmd::output("journalctl", &["-u", &unit_name(id), "-n", "8", "-o", "cat", "--no-pager"], Duration::from_secs(10)).unwrap_or_default();
    let line = log
        .lines()
        .rev()
        .find(|l| l.contains("error") || l.contains("denied") || l.contains("refused") || l.contains("timed out") || l.contains("No such"))
        .or_else(|| log.lines().rev().find(|l| !l.trim().is_empty() && !l.contains("Mounting") && !l.contains("Failed to mount")));
    let l = line.unwrap_or("").to_lowercase();
    if l.contains("permission denied") || l.contains("error(13)") || l.contains("access denied") {
        "the server refuses the user or the password".into()
    } else if l.contains("no such file") || l.contains("error(2)") || l.contains("bad_network_name") {
        "this share or export does not exist on the server".into()
    } else if l.contains("timed out") || l.contains("refused") || l.contains("unreachable") || l.contains("error(112)") || l.contains("error(115)") {
        "no answer from the server (address, port or firewall)".into()
    } else if let Some(l) = line.map(str::trim).filter(|l| !l.is_empty()) {
        l.chars().take(160).collect()
    } else {
        "not mounted".into()
    }
}

/// Lit la demande sans suivre de lien, puis l'efface.
fn read_request() -> Result<Request, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(REQUEST).map_err(|e| format!("{REQUEST}: {e}"))?;
    if !f.metadata().is_ok_and(|m| m.is_file() && m.len() < 1 << 20) {
        return Err(format!("{REQUEST}: not a plain file"));
    }
    let mut text = String::new();
    f.read_to_string(&mut text).map_err(|e| format!("{REQUEST}: {e}"))?;
    let _ = std::fs::remove_file(REQUEST);
    serde_json::from_str(&text).map_err(|e| format!("{REQUEST}: {e}"))
}

/// Un dossier à root seul, jamais un lien.
fn root_dir(p: &str, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if std::fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()) {
        return Err(format!("{p}: not a folder"));
    }
    std::fs::create_dir_all(p).map_err(|e| format!("{p}: {e}"))?;
    std::os::unix::fs::chown(p, Some(0), Some(0)).map_err(|e| format!("{p}: {e}"))?;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("{p}: {e}"))
}

/// Côté root (`strata-core mounts-setup`) : tient les unités de montage d'après la demande.
pub fn setup() -> Result<(), String> {
    let mut out = Outcome::default();
    let result = setup_into(&mut out);
    out.error = result.clone().err();
    let _ = std::fs::write(OUTCOME, serde_json::to_string_pretty(&out).unwrap_or_default());
    result
}

fn setup_into(out: &mut Outcome) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let req = read_request()?;
    let owner = std::fs::metadata("/etc/strata").map_err(|e| format!("/etc/strata: {e}"))?;
    let (uid, gid) = (owner.uid(), owner.gid());
    root_dir(CREDS, 0o700)?;
    root_dir(ROOT, 0o755)?;
    // Ce qui n'est plus voulu : démonté, retiré.
    let keep: Vec<String> = req.mounts.iter().map(|w| unit_name(&w.id)).collect();
    if let Ok(d) = std::fs::read_dir(SYSTEMD) {
        for e in d.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_prefix("mnt-strata-").and_then(|n| n.strip_suffix(".mount")) else { continue };
            if keep.contains(&name) || id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
                continue;
            }
            let _ = systemctl(&["disable", "--now", &name], 60);
            let at = point(id);
            let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
            if is_mounted(id, &mounts) {
                let _ = crate::cmd::run("umount", &["-l", &at.display().to_string()], Duration::from_secs(30));
            }
            let _ = std::fs::remove_file(e.path());
            let _ = std::fs::remove_file(Path::new(CREDS).join(format!("{id}.cred")));
            let _ = std::fs::remove_dir(&at);
        }
    }
    let _ = systemctl(&["daemon-reload"], 60);
    // Ce qui est voulu : l'unité (réécrite si elle change), les identifiants, le montage.
    let mut changed = Vec::new();
    for w in &req.mounts {
        let unit = match unit_text(w, uid, gid) {
            Ok(u) => u,
            Err(e) => {
                out.mounts.insert(w.id.clone(), Some(e));
                continue;
            }
        };
        if let Some(pkg) = helper_missing(&w.kind) {
            out.mounts.insert(w.id.clone(), Some(format!("{pkg} is not installed on the server: run the installer again (Repair)")));
            continue;
        }
        let cred = Path::new(CREDS).join(format!("{}.cred", w.id));
        let cred_changed = match cred_text(w) {
            Some(c) => {
                let differs = std::fs::read_to_string(&cred).ok().as_deref() != Some(c.as_str());
                if differs {
                    strata_core::files::write_atomic(&cred, c.as_bytes(), true).map_err(|e| format!("{}: {e}", cred.display()))?;
                }
                differs
            }
            None => std::fs::remove_file(&cred).is_ok(),
        };
        let path = Path::new(SYSTEMD).join(unit_name(&w.id));
        let unit_changed = std::fs::read_to_string(&path).ok().as_deref() != Some(unit.as_str());
        if unit_changed {
            strata_core::files::write_atomic(&path, unit.as_bytes(), false).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let _ = std::fs::create_dir_all(point(&w.id));
        if unit_changed || cred_changed {
            changed.push(w.id.clone());
        }
    }
    let _ = systemctl(&["daemon-reload"], 60);
    let refused: Vec<String> = out.mounts.keys().cloned().collect();
    for w in req.mounts.iter().filter(|w| !refused.contains(&w.id)) {
        let name = unit_name(&w.id);
        let _ = systemctl(&["enable", &name], 30);
        let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        let r = if changed.contains(&w.id) && is_mounted(&w.id, &mounts) {
            systemctl(&["restart", &name], 60)
        } else if !is_mounted(&w.id, &mounts) {
            systemctl(&["start", &name], 60)
        } else {
            Ok(())
        };
        let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        let err = if is_mounted(&w.id, &mounts) {
            None
        } else {
            Some(match r {
                Err(e) if e.contains("no answer") => e,
                _ => why_not(&w.id),
            })
        };
        out.mounts.insert(w.id.clone(), err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smb() -> Wanted {
        Wanted {
            id: "a1b2c3d4e5f6".into(),
            kind: "smb".into(),
            host: "nas-regie".into(),
            share: "Médias Régie".into(),
            user: "REGIE\\strata".into(),
            password: "p@ss word".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_smb_share_gets_its_unit_and_its_credentials() {
        let u = unit_text(&smb(), 998, 997).unwrap();
        assert!(u.contains("What=//nas-regie/Médias Régie\n"));
        assert!(u.contains("Where=/mnt/strata/a1b2c3d4e5f6\n"));
        assert!(u.contains("Type=cifs\n"));
        assert!(u.contains(
            "Options=credentials=/etc/strata-mounts/a1b2c3d4e5f6.cred,uid=998,gid=997,forceuid,forcegid,file_mode=0660,dir_mode=0770,vers=3,iocharset=utf8,_netdev,nofail\n"
        ));
        assert!(u.contains("WantedBy=remote-fs.target"));
        assert!(!u.contains("p@ss"), "the password stays in the credentials file");
        assert_eq!(cred_text(&smb()).unwrap(), "username=strata\npassword=p@ss word\ndomain=REGIE\n");
        // En invité, un autre port.
        let g = Wanted { user: String::new(), port: 1445, ..smb() };
        assert!(cred_text(&g).is_none());
        assert!(unit_text(&g, 1, 1).unwrap().contains("Options=guest,uid=1,"));
        assert!(unit_text(&g, 1, 1).unwrap().contains(",port=1445,_netdev,nofail"));
    }

    #[test]
    fn a_nfs_export_is_mounted_hard() {
        let w =
            Wanted { id: "ff00".into(), kind: "nfs".into(), host: "10.0.0.5".into(), path: "/volume1/media".into(), version: "3".into(), ..Default::default() };
        let u = unit_text(&w, 998, 997).unwrap();
        assert!(u.contains("What=10.0.0.5:/volume1/media\n"));
        assert!(u.contains("Type=nfs\n"));
        assert!(u.contains("Options=vers=3,hard,proto=tcp,timeo=600,retrans=2,noatime,_netdev,nofail\n"));
        let v6 = Wanted { host: "fd00::5".into(), version: "4".into(), ..w.clone() };
        assert!(unit_text(&v6, 1, 1).unwrap().contains("What=[fd00::5]:/volume1/media\n"));
        assert!(cred_text(&w).is_none());
    }

    #[test]
    fn root_refuses_what_could_break_a_unit() {
        let bad = [
            Wanted { id: "../etc".into(), ..smb() },
            Wanted { id: "A1".into(), ..smb() },
            Wanted { host: "nas\nExecStart=/bin/sh".into(), ..smb() },
            Wanted { host: "-o".into(), ..smb() },
            Wanted { share: "a\nb".into(), ..smb() },
            Wanted { share: "a/../b".into(), ..smb() },
            Wanted { share: "%h".into(), ..smb() },
            Wanted { password: "x\nusername=root".into(), ..smb() },
            Wanted { kind: "sftp".into(), ..smb() },
            Wanted { kind: "nfs".into(), path: "relative".into(), version: "4".into(), ..smb() },
            Wanted { kind: "nfs".into(), path: "/a/../etc".into(), version: "4".into(), ..smb() },
            Wanted { kind: "nfs".into(), path: "/a".into(), version: "2".into(), ..smb() },
        ];
        for w in bad {
            assert!(unit_text(&w, 1, 1).is_err(), "{w:?}");
        }
    }

    #[test]
    fn mounted_is_read_from_the_mount_table() {
        let m = "//nas/x /mnt/strata/ab cifs rw 0 0\n10.0.0.5:/v /mnt/strata/cd nfs4 rw 0 0\n/dev/sda1 /mnt/strata/ef ext4 rw 0 0\n";
        assert!(is_mounted("ab", m));
        assert!(is_mounted("cd", m));
        assert!(!is_mounted("ef", m), "not a network share");
        assert!(!is_mounted("gh", m));
    }
}
