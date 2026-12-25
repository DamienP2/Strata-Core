//! Les disques du serveur (Ce serveur › Disques) : chaque volume monté qui tient des données, sa
//! place et ce qui la prend (le Core, chaque appli), le disque physique dessous et la place qu'il
//! a encore sans s'en servir (l'espace libre d'un groupe LVM, la fin du disque hors partition).
//!
//! Étendre un volume demande les droits root : le Core (sans droits) écrit ce qu'il veut dans
//! `/etc/strata/disks.json` et relance `strata-disks.service` (autorisé par polkit) ; ce service,
//! en root, lance `strata-core disks-setup`, qui agrandit la partition (growpart), le volume
//! physique et le volume logique LVM avec son système de fichiers (lvextend -r), ou la partition et
//! son système de fichiers (resize2fs, xfs_growfs), et laisse son bilan dans `/run/strata-disks.json`.
//! Garde-fous du côté root : seul un volume monté qui tient des données est touché, et il ne fait
//! que grandir.
use axum::{extract::State, routing::get, routing::post, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    state::Shared,
};

/// Les systèmes de fichiers qui tiennent des données (pas /proc, tmpfs, squashfs, overlay…).
const DATA_FS: &[&str] = &["ext4", "ext3", "ext2", "xfs", "btrfs", "zfs", "f2fs", "jfs", "nfs", "nfs4", "cifs", "smb3", "fuseblk", "exfat", "ntfs3", "vfat"];
/// Des points de montage qui ne sont jamais une place pour des données.
/// Les serveurs de stockage montés par le Core (`/mnt/strata`) sont des serveurs, pas des volumes :
/// leur place est lue par `storehealth`, sans figer une page sur un partage qui ne répond plus.
const SKIP: &[&str] = &["/boot", "/snap", "/proc", "/sys", "/dev", "/run", "/var/lib/docker", "/var/snap", "/tmp", "/mnt/strata"];
/// Le moins qui vaille d'étendre un volume.
const MIN_GROW: u64 = 1 << 30;

const REQUEST: &str = "/etc/strata/disks.json";
const OUTCOME: &str = "/run/strata-disks.json";

/// Le service `strata-disks` (posé par l'installateur), lancé à la demande.
pub const UNIT: &str = "[Unit]\n\
Description=Strata: extends a data volume of the server\n\
\n\
[Service]\n\
Type=oneshot\n\
ExecStart=/usr/lib/strata/strata-media-setup disks-setup\n";

/// "/mnt/Mon\\040Disque" dans /proc/mounts → "/mnt/Mon Disque".
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Taille et place libre (pour un compte sans droits) d'un système de fichiers.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            return None;
        }
    }
    let c = std::ffi::CString::new(p.to_string_lossy().as_bytes()).ok()?;
    // SAFETY: statvfs remplit la structure donnée ; le chemin est une chaîne C valide.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some((st.f_blocks as u64 * st.f_frsize as u64, st.f_bavail as u64 * st.f_frsize as u64))
}

/// La même, sans s'accumuler sur un partage figé : Err s'il ne répond pas en 2 s, ou si sa lecture
/// d'avant n'est pas revenue.
pub fn space_quick(path: &Path) -> Result<Option<(u64, u64)>, &'static str> {
    static BUSY: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
    {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if busy.iter().any(|p| p == path) {
            return Err("no answer");
        }
        busy.push(path.to_path_buf());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let p = path.to_path_buf();
    std::thread::spawn(move || {
        let r = space(&p);
        BUSY.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| *x != p);
        let _ = tx.send(r);
    });
    rx.recv_timeout(Duration::from_secs(2)).map_err(|_| "no answer")
}

/// Les volumes montés qui tiennent des données : (point de montage, périphérique, système de
/// fichiers), un par périphérique (le chemin le plus court s'il est monté deux fois).
pub fn mounts(text: &str) -> Vec<(String, String, String)> {
    let mut seen: Vec<(String, String, String)> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(dev), Some(mount), Some(fs)) = (f.first(), f.get(1), f.get(2)) else { continue };
        let mount = unescape(mount);
        if !DATA_FS.contains(fs) || SKIP.iter().any(|s| mount == *s || mount.starts_with(&format!("{s}/"))) {
            continue;
        }
        match seen.iter_mut().find(|(d, _, _)| d == dev) {
            Some(e) if mount.len() < e.1.len() => e.1 = mount,
            Some(_) => {}
            None => seen.push((dev.to_string(), mount, fs.to_string())),
        }
    }
    let mut out: Vec<(String, String, String)> = seen.into_iter().map(|(d, m, f)| (m, d, f)).collect();
    out.sort();
    out
}

/// Le point de montage qui tient `dir` (le plus long qui le commence).
pub fn mount_of(dir: &Path) -> String {
    let mut p = dir.to_path_buf();
    while !p.exists() && p.pop() {}
    let p = p.canonicalize().unwrap_or(p);
    let Ok(text) = std::fs::read_to_string("/proc/self/mounts") else { return "/".into() };
    text.lines().filter_map(|l| l.split_whitespace().nth(1).map(unescape)).filter(|m| p.starts_with(m)).max_by_key(|m| m.len()).unwrap_or_else(|| "/".into())
}

fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

/// Ce qu'il y a sous un point de montage : le disque physique, sa taille, et la place qu'il n'utilise
/// pas encore (espace libre du groupe LVM, fin du disque hors partition).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Physical {
    /// Le disque (`sda`, `nvme0n1`).
    pub disk: String,
    pub size: u64,
    /// Le volume logique LVM (`/dev/mapper/vg-data`), s'il en est un.
    pub lv: Option<String>,
    /// La partition sous le volume (le volume physique LVM, ou la partition montée).
    pub partition: Option<String>,
    /// Son numéro sur le disque, et si c'est la dernière (growpart ne peut agrandir qu'elle).
    pub part_number: Option<u32>,
    pub last_partition: bool,
    pub lvm_free: u64,
    pub unpartitioned: u64,
    /// Ce qu'étendre donnerait.
    pub growable: u64,
}

fn physical_in(lsblk: &Value, mount: &str) -> Option<Physical> {
    fn find<'a>(nodes: &'a [Value], mount: &str, chain: &mut Vec<&'a Value>) -> bool {
        for n in nodes {
            chain.push(n);
            let here = n["mountpoints"].as_array().is_some_and(|m| m.iter().any(|x| x.as_str() == Some(mount))) || n["mountpoint"].as_str() == Some(mount);
            if here || n["children"].as_array().is_some_and(|c| find(c, mount, chain)) {
                return true;
            }
            chain.pop();
        }
        false
    }
    let mut chain = Vec::new();
    if !find(lsblk["blockdevices"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), mount, &mut chain) {
        return None;
    }
    let disk = chain[0];
    let node = chain[chain.len() - 1];
    let size = num(&disk["size"]);
    let kids = |n: &Value, t: &str| n["children"].as_array().map(|c| c.iter().filter(|x| x["type"] == t).map(|x| num(&x["size"])).sum::<u64>()).unwrap_or(0);
    let lvm = node["type"] == "lvm" && chain.len() >= 2;
    // La partition : celle sous le volume logique (son volume physique), ou celle montée.
    let part = chain.iter().rev().find(|n| n["type"] == "part").copied();
    let parts: Vec<&Value> = disk["children"].as_array().map(|c| c.iter().filter(|x| x["type"] == "part").collect()).unwrap_or_default();
    let used = parts.iter().map(|p| num(&p["size"])).sum::<u64>();
    // Un disque sans table (le volume physique ou le système de fichiers sur tout le disque) : rien hors partition.
    let unpartitioned = if parts.is_empty() { 0 } else { size.saturating_sub(used) };
    let lvm_free = if lvm { num(&chain[chain.len() - 2]["size"]).saturating_sub(kids(chain[chain.len() - 2], "lvm")) } else { 0 };
    let last = part.is_some_and(|p| parts.last().is_some_and(|l| l["name"] == p["name"]));
    // Son numéro : les chiffres de la fin de son nom (`sda3` → 3, `nvme0n1p2` → 2).
    let part_number = part.and_then(|p| p["name"].as_str()).and_then(|n| {
        let digits: String = n.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
        digits.parse().ok()
    });
    // La fin du disque ne sert que si elle suit la partition qui porte le volume.
    let tail = if last { unpartitioned } else { 0 };
    let growable = if lvm {
        lvm_free + tail
    } else if part.is_some() {
        tail
    } else {
        0
    };
    Some(Physical {
        disk: disk["name"].as_str().unwrap_or("").to_string(),
        size,
        lv: lvm.then(|| format!("/dev/mapper/{}", node["name"].as_str().unwrap_or(""))),
        partition: part.and_then(|p| p["name"].as_str()).map(|n| format!("/dev/{n}")),
        part_number,
        last_partition: last,
        lvm_free,
        unpartitioned,
        growable,
    })
}

fn lsblk() -> Option<Value> {
    // Un disque qui ne répond plus ne doit pas figer la page (relu toutes les 5 s).
    let out = crate::cmd::run("lsblk", &["-b", "-J", "-o", "NAME,TYPE,SIZE,FSTYPE,MOUNTPOINTS"], std::time::Duration::from_secs(5)).ok()?;
    serde_json::from_str(&out.stdout).ok()
}

/// La taille d'un dossier (ses fichiers, sous-dossiers compris ; les liens ne sont pas suivis).
pub fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// Ce que prennent le Core et chaque appli, mesuré en tâche de fond (un dossier d'enregistrements
/// se mesure en secondes) : la dernière mesure, refaite toutes les 2 minutes au plus.
type Measured = (Option<Instant>, HashMap<String, u64>, bool);

#[derive(Default)]
pub struct Usage {
    last: Arc<Mutex<Measured>>,
}

impl Usage {
    /// Les tailles connues (`core`, et l'id de chaque appli) ; une mesure repart si elle date.
    pub fn sizes(&self, data_dir: &Path) -> HashMap<String, u64> {
        let mut g = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let stale = g.0.is_none_or(|t| t.elapsed() > Duration::from_secs(120));
        if stale && !g.2 {
            g.2 = true;
            let data = data_dir.to_path_buf();
            let last = self.last.clone();
            std::thread::spawn(move || {
                let mut m = HashMap::new();
                let apps = data.join("app-data");
                if let Ok(rd) = std::fs::read_dir(&apps) {
                    for e in rd.flatten() {
                        m.insert(e.file_name().to_string_lossy().into_owned(), dir_size(&e.path()));
                    }
                }
                let all = dir_size(&data);
                let apps_total: u64 = m.values().sum();
                m.insert("core".into(), all.saturating_sub(apps_total));
                *last.lock().unwrap_or_else(|e| e.into_inner()) = (Some(Instant::now()), m, false);
            });
        }
        g.1.clone()
    }
}

/// Les disques et ce qui les prend.
fn view(s: &Shared) -> Value {
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let blk = lsblk().unwrap_or(Value::Null);
    let sizes = s.disk_usage.sizes(&s.data_dir);
    let data_mount = mount_of(&s.data_dir);
    let apps_mount = mount_of(&s.data_dir.join("app-data"));
    let names: HashMap<String, String> = s.apps.list().into_iter().map(|a| (a.manifest.id.clone(), a.manifest.name.clone())).collect();
    // Les dossiers que le Core a donnés aux applis (Réglages › une appli › Fichiers).
    let spaces = crate::appconf::all_spaces(s);
    let in_data: u64 =
        spaces.iter().filter(|x| x["dir"].as_str().is_some_and(|d| Path::new(d).starts_with(&s.data_dir))).filter_map(|x| x["bytes"].as_u64()).sum();
    let disks: Vec<Value> = mounts(&text)
        .into_iter()
        .filter_map(|(mount, device, fs)| {
            let (total, free) = space_quick(Path::new(&mount)).ok().flatten()?;
            if total < MIN_GROW {
                return None;
            }
            // Ce que le Core et ses applis prennent ici.
            let mut users: Vec<Value> = Vec::new();
            if mount == data_mount {
                users.push(json!({"id": "core", "name": "Strata Core", "bytes": sizes.get("core").copied().unwrap_or(0).saturating_sub(in_data)}));
            }
            if mount == apps_mount {
                let mut apps: Vec<(&String, &u64)> = sizes.iter().filter(|(k, _)| k.as_str() != "core").collect();
                apps.sort_by(|a, b| b.1.cmp(a.1));
                for (id, bytes) in apps {
                    users.push(json!({"id": id, "name": names.get(id).cloned().unwrap_or_else(|| id.clone()), "bytes": bytes}));
                }
            }
            for x in spaces.iter().filter(|x| x["mount"] == mount.as_str()) {
                users.push(json!({"id": format!("{}/{}", x["app"].as_str().unwrap_or(""), x["space"].as_str().unwrap_or("")), "app": x["app"], "name": format!("{} · {}", x["appName"].as_str().unwrap_or(""), x["name"].as_str().unwrap_or("")), "bytes": x["bytes"].as_u64().unwrap_or(0)}));
            }
            Some(json!({
                "mount": mount, "device": device, "fs": fs, "total": total, "free": free,
                "data": mount == data_mount,
                "users": users,
                "physical": physical_in(&blk, &mount),
            }))
        })
        .collect();
    // Les places qu'on peut donner aux espaces (les mêmes que dans la page de chaque appli) et leurs
    // réglages : changés ici, enregistrés par `PUT /api/disks/spaces`.
    let (volumes, servers) = crate::appconf::places(s);
    json!({
        "disks": disks, "spaces": spaces, "storage": crate::appconf::all_storage(s), "volumes": volumes, "servers": servers,
        "canExtend": Path::new("/etc/systemd/system/strata-disks.service").exists(),
        "thresholds": crate::alerts::thresholds(s),
    })
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/disks", get(list)).route("/api/disks/extend", post(extend))
}

async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(blocking(move || view(&s)).await?))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub mount: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub error: Option<String>,
    pub mount: String,
    /// Sa taille avant et après (octets).
    pub before: u64,
    pub after: u64,
}

async fn extend(CurrentUser(me): CurrentUser, Json(b): Json<Request>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = me.username.clone();
    let out = blocking(move || -> Result<Outcome, String> {
        if !Path::new("/etc/systemd/system/strata-disks.service").exists() {
            return Err("run the installer again (it sets up the service that extends the disks)".into());
        }
        let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        if !mounts(&text).iter().any(|(m, _, _)| *m == b.mount) {
            return Err("not a data volume of this server".into());
        }
        let p = lsblk().and_then(|v| physical_in(&v, &b.mount)).ok_or("this volume's disk cannot be read")?;
        if p.growable < MIN_GROW {
            return Err("no free space to give to this volume".into());
        }
        let _ = std::fs::remove_file(OUTCOME);
        std::fs::write(REQUEST, serde_json::to_string_pretty(&b).unwrap_or_default()).map_err(|e| format!("cannot write {REQUEST}: {e}"))?;
        // Agrandir une partition et un système de fichiers prend un moment.
        let failed = crate::hardware::clock::run_for("systemctl", &["restart", "strata-disks"], Duration::from_secs(600));
        let outcome: Option<Outcome> = std::fs::read_to_string(OUTCOME).ok().and_then(|t| serde_json::from_str(&t).ok());
        match (outcome, failed) {
            (Some(o), _) if o.ok => Ok(o),
            (Some(o), _) => Err(o.error.unwrap_or("the volume could not be extended".into())),
            (None, Some(e)) => Err(format!("strata-disks: {e}")),
            (None, None) => Err("strata-disks gave no outcome".into()),
        }
    })
    .await?
    .map_err(bad)?;
    tracing::warn!("{} agrandi par {who} : {} Go → {} Go", out.mount, out.before / 1_000_000_000, out.after / 1_000_000_000);
    Ok(Json(json!({ "total": out.after })))
}

// ---------- Côté root : `strata-core disks-setup` ----------

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
    Err(format!("{program}: {}", if last.is_empty() { format!("exit {}", out.status) } else { last }))
}

/// Agrandit le volume demandé dans `/etc/strata/disks.json` ; écrit le bilan.
pub fn setup() -> Result<(), String> {
    let r: Request = std::fs::read_to_string(REQUEST).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let before = space(Path::new(&r.mount)).map(|(t, _)| t).unwrap_or(0);
    let result = grow(&r.mount);
    let after = space(Path::new(&r.mount)).map(|(t, _)| t).unwrap_or(0);
    let o = Outcome { ok: result.is_ok(), error: result.clone().err(), mount: r.mount.clone(), before, after };
    let _ = std::fs::write(OUTCOME, serde_json::to_string_pretty(&o).unwrap_or_default());
    result
}

fn grow(mount: &str) -> Result<(), String> {
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let Some((_, device, fs)) = mounts(&text).into_iter().find(|(m, _, _)| m == mount) else {
        return Err(format!("{mount} is not a data volume of this server"));
    };
    let p = lsblk().and_then(|v| physical_in(&v, mount)).ok_or("this volume's disk cannot be read")?;
    if p.growable < MIN_GROW {
        return Err("no free space to give to this volume".into());
    }
    // La fin du disque : la dernière partition (celle du volume) la prend.
    if p.last_partition && p.unpartitioned >= MIN_GROW {
        if let Some(n) = p.part_number {
            run("growpart", &[&format!("/dev/{}", p.disk), &n.to_string()])?;
        }
    }
    match (&p.lv, &p.partition) {
        (Some(lv), part) => {
            if let Some(part) = part {
                run("pvresize", &[part])?;
            }
            run("lvextend", &["-r", "-l", "+100%FREE", lv])
        }
        (None, Some(_)) => match fs.as_str() {
            "xfs" => run("xfs_growfs", &[mount]),
            "ext2" | "ext3" | "ext4" => run("resize2fs", &[&device]),
            "btrfs" => run("btrfs", &["filesystem", "resize", "max", mount]),
            other => Err(format!("{other}: this file system is not extended here")),
        },
        (None, None) => Err("this volume is not on a partition".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_mounts() {
        let t = "sysfs /sys sysfs rw 0 0\n/dev/sda2 / ext4 rw 0 0\n/dev/mapper/vg-data /srv/Mes\\040Disques xfs rw 0 0\n/dev/sda1 /boot ext4 rw 0 0\ntmpfs /run tmpfs rw 0 0\n/dev/sda2 /var/snap/x ext4 rw 0 0\n";
        let m = mounts(t);
        assert_eq!(m, vec![("/".into(), "/dev/sda2".into(), "ext4".into()), ("/srv/Mes Disques".into(), "/dev/mapper/vg-data".into(), "xfs".into())]);
    }

    #[test]
    fn lvm_on_the_last_partition() {
        let v = json!({"blockdevices": [{"name": "sda", "type": "disk", "size": 500_000_000_000u64, "children": [
            {"name": "sda1", "type": "part", "size": 1_000_000_000u64, "mountpoints": ["/boot"]},
            {"name": "sda3", "type": "part", "size": 300_000_000_000u64, "children": [
                {"name": "vg-root", "type": "lvm", "size": 100_000_000_000u64, "mountpoints": ["/"]}
            ]}
        ]}]});
        let p = physical_in(&v, "/").unwrap();
        assert_eq!(p.disk, "sda");
        assert_eq!(p.lv.as_deref(), Some("/dev/mapper/vg-root"));
        assert_eq!(p.partition.as_deref(), Some("/dev/sda3"));
        assert_eq!(p.part_number, Some(3));
        assert!(p.last_partition);
        assert_eq!(p.lvm_free, 200_000_000_000);
        assert_eq!(p.unpartitioned, 199_000_000_000);
        assert_eq!(p.growable, 399_000_000_000);
        // /boot : une partition qui n'est pas la dernière, rien à gagner.
        let b = physical_in(&v, "/boot").unwrap();
        assert_eq!((b.growable, b.last_partition, b.lv.is_none()), (0, false, true));
        assert!(physical_in(&v, "/nowhere").is_none());
    }

    #[test]
    fn nvme_partition_numbers() {
        let v = json!({"blockdevices": [{"name": "nvme0n1", "type": "disk", "size": 2_000_000_000_000u64, "children": [
            {"name": "nvme0n1p2", "type": "part", "size": 1_000_000_000_000u64, "mountpoints": ["/data"]}
        ]}]});
        let p = physical_in(&v, "/data").unwrap();
        assert_eq!((p.part_number, p.last_partition, p.growable), (Some(2), true, 1_000_000_000_000));
    }
}
