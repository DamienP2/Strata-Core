//! La vitesse d'un serveur de stockage (Production › Serveurs de stockage) : un fichier temporaire
//! écrit puis relu là-bas, puis effacé. Un dossier du serveur, ou un serveur monté par le Core (SMB,
//! NFS), est mesuré par son dossier sur ce serveur, en accès direct (O_DIRECT,
//! sinon une écriture synchronisée et le cache vidé avant de relire), chaque sens borné dans le
//! temps : la vitesse est celle de ce qui a passé. Les autres protocoles envoient puis rapatrient
//! le fichier par leur outil, chaque sens borné aussi.
//!
//! Le dernier résultat de chaque serveur est gardé (`<données>/storage-speed.json`). Un seul essai à
//! la fois par serveur.
use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    routing::post,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::{
    api::{bad, require, ApiResult},
    auth::CurrentUser,
    logs::now_ms,
    state::Shared,
    storage::{self, Target, Transfer},
};

/// La taille visée d'un essai.
const SIZE: u64 = 1 << 30;
/// Sur un serveur distant (le fichier est d'abord fait ici).
const REMOTE_SIZE: u64 = 256 << 20;
/// Le moins qui donne une mesure qui vaille quelque chose.
const MIN_SIZE: u64 = 64 << 20;
/// Les blocs écrits et lus (un multiple de la taille des secteurs, pour l'accès direct).
const CHUNK: usize = 8 << 20;
/// Le temps laissé à chaque sens d'un dossier du serveur (au-delà, mesuré sur ce qui a passé).
const LOCAL_LIMIT: Duration = Duration::from_secs(30);
/// Le temps laissé à chaque sens d'un serveur distant.
const REMOTE_LIMIT: Duration = Duration::from_secs(120);

/// Le dernier essai d'un serveur.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Speed {
    /// Mo/s (base 1000, comme les disques).
    pub write: f64,
    pub read: f64,
    /// Octets écrits puis relus.
    pub bytes: u64,
    /// Quand (ms depuis 1970).
    pub at: u64,
    /// Sans passer par le cache (accès direct).
    pub direct: bool,
    /// Le dossier de ce serveur où il a été mesuré (un dossier du serveur, un montage) ; vide :
    /// par le protocole (un envoi puis un rapatriement).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
}

/// Un espace qui écrit sans pause (`local`) va sur ce serveur si son débit d'écriture, mesuré par
/// son dossier sur ce serveur, atteint `need` (Mo/s).
pub fn enough(t: &Target, speed: Option<&Speed>, need: f64) -> Result<(), String> {
    let dir = t.local_dir().ok_or_else(|| format!("{}: not mounted on this server", t.name))?;
    let measured = speed.filter(|s| Path::new(&s.path) == dir || (s.path.is_empty() && t.kind == "dir"));
    let Some(sp) = measured else {
        return Err(format!("{}: write speed not measured (Speed, in Storage servers)", t.name));
    };
    if sp.write < need {
        return Err(format!("{}: {} MB/s written, {} MB/s needed", t.name, sp.write.round(), need.round()));
    }
    Ok(())
}

fn path_of(data_dir: &Path) -> PathBuf {
    data_dir.join("storage-speed.json")
}

/// Les derniers essais, par serveur.
pub fn all(data_dir: &Path) -> BTreeMap<String, Speed> {
    strata_core::files::read_json(&path_of(data_dir)).unwrap_or_default()
}

static WRITE: Mutex<()> = Mutex::new(());

fn keep(data_dir: &Path, id: &str, v: Option<Speed>) {
    let _w = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = all(data_dir);
    match v {
        Some(v) => m.insert(id.to_string(), v),
        None => m.remove(id),
    };
    if let Err(e) = strata_core::files::write_json(&path_of(data_dir), &m, true) {
        tracing::warn!("débit du stockage : {e}");
    }
}

/// Le serveur effacé : son essai part avec lui.
pub fn forget(data_dir: &Path, id: &str) {
    if all(data_dir).contains_key(id) {
        keep(data_dir, id, None);
    }
}

/// Les serveurs dont un essai est en cours.
static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn running(id: &str) -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(id))
}

/// Tient la place d'un essai ; la rend en partant.
struct Busy(String);

impl Busy {
    fn take(id: &str) -> Option<Busy> {
        let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(HashSet::new).insert(id.to_string()).then(|| Busy(id.to_string()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        if let Some(s) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            s.remove(&self.0);
        }
    }
}

/// Un fichier ôté quand il part.
struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Mo/s.
fn rate(bytes: u64, d: Duration) -> f64 {
    let s = d.as_secs_f64();
    if s <= 0.0 {
        0.0
    } else {
        (bytes as f64 / 1e6 / s * 10.0).round() / 10.0
    }
}

/// La taille d'un essai : `want`, ou moins s'il y a peu de place (un quart de la place libre au
/// plus), en blocs entiers ; None : trop peu de place.
fn size_for(want: u64, free: Option<u64>) -> Option<u64> {
    let n = free.map_or(want, |f| want.min(f / 4));
    let n = n / CHUNK as u64 * CHUNK as u64;
    (n >= MIN_SIZE).then_some(n)
}

/// Une page alignée pour l'accès direct.
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Page([u8; 4096]);

/// Un bloc aligné, rempli d'octets sans motif (un disque qui compresse ne triche pas).
fn chunk() -> Vec<Page> {
    let mut v = vec![Page([0; 4096]); CHUNK / 4096];
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15 ^ now_ms() as u64;
    for p in v.iter_mut() {
        for b in p.0.as_chunks_mut::<8>().0 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x.to_le_bytes();
        }
    }
    v
}

fn bytes_of(v: &[Page]) -> &[u8] {
    // SAFETY: `Page` n'est que des octets (repr(C), sans remplissage) ; la tranche couvre le vecteur.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), std::mem::size_of_val(v)) }
}

fn bytes_of_mut(v: &mut [Page]) -> &mut [u8] {
    // SAFETY: comme `bytes_of`, en écriture.
    unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr().cast::<u8>(), std::mem::size_of_val(v)) }
}

/// Ouvre en accès direct si le système de fichiers le permet : (fichier, direct).
fn open(path: &Path, write: bool) -> std::io::Result<(std::fs::File, bool)> {
    let opts = |direct: bool| {
        let mut o = std::fs::OpenOptions::new();
        if write {
            o.write(true).create_new(true).mode(0o600);
        } else {
            o.read(true);
        }
        if direct {
            o.custom_flags(libc::O_DIRECT);
        }
        o
    };
    match opts(true).open(path) {
        Ok(f) => Ok((f, true)),
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {
            if write {
                let _ = std::fs::remove_file(path);
            }
            Ok((opts(false).open(path)?, false))
        }
        Err(e) => Err(e),
    }
}

/// Écrit puis relit un fichier dans `dir` (un dossier de ce serveur) : (écriture, lecture, octets,
/// direct).
pub fn local(dir: &Path, want: u64, limit: Duration) -> Result<Speed, String> {
    if !dir.is_dir() {
        return Err("this folder does not exist on the server".into());
    }
    let free = crate::disks::space(dir).map(|(_, f)| f);
    let size = size_for(want, free).ok_or("not enough space there for a test")?;
    let path = dir.join(format!(".strata-speed-{}.tmp", strata_core::new_id()));
    let no_space = |e: std::io::Error| {
        if e.raw_os_error() == Some(libc::ENOSPC) {
            "the server has no space left".to_string()
        } else {
            format!("cannot write there: {e}")
        }
    };
    let (mut f, direct) = open(&path, true).map_err(no_space)?;
    let _gone = Gone(path.clone());
    let mut buf = chunk();
    let started = Instant::now();
    let mut written = 0u64;
    while written < size && started.elapsed() < limit {
        f.write_all(bytes_of(&buf)).map_err(no_space)?;
        written += CHUNK as u64;
    }
    f.sync_all().map_err(no_space)?;
    let write = rate(written, started.elapsed());
    if !direct {
        // Ce qui vient d'être écrit ne doit pas être relu depuis la mémoire.
        use std::os::fd::AsRawFd;
        // SAFETY: le descripteur est celui du fichier ouvert ; l'appel ne fait que conseiller le noyau.
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    drop(f);
    let (mut f, _) = open(&path, false).map_err(|e| format!("cannot read there: {e}"))?;
    let started = Instant::now();
    let mut read = 0u64;
    while read < written && started.elapsed() < limit {
        let n = f.read(bytes_of_mut(&mut buf)).map_err(|e| format!("cannot read there: {e}"))?;
        if n == 0 {
            break;
        }
        read += n as u64;
    }
    let read_rate = rate(read, started.elapsed());
    Ok(Speed { write, read: read_rate, bytes: written, at: now_ms() as u64, direct, path: dir.display().to_string() })
}

/// Un serveur distant : le fichier fait ici, envoyé, rapatrié (jeté en arrivant), puis effacé là-bas.
async fn remote(t: &Target, data_dir: &Path) -> Result<Speed, String> {
    let tr = Transfer::new(t, data_dir);
    let there = tokio::time::timeout(Duration::from_secs(30), tr.space()).await.ok().and_then(|r| r.ok()).flatten().map(|(free, _)| free);
    let here = crate::disks::space(data_dir).map(|(_, f)| f);
    let size = size_for(REMOTE_SIZE, there).and_then(|n| size_for(n, here)).ok_or("not enough space for a test")?;
    tokio::fs::create_dir_all(&tr.temp).await.map_err(|e| e.to_string())?;
    let name = format!(".strata-speed-{}.tmp", strata_core::new_id());
    let local = tr.temp.join(&name);
    let _gone = Gone(local.clone());
    let l2 = local.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        let buf = chunk();
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&l2)?;
        for _ in 0..size / CHUNK as u64 {
            f.write_all(bytes_of(&buf))?;
        }
        f.sync_all()
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("cannot make the test file: {e}"))?;
    let base = tr.base();
    let started = Instant::now();
    let put = tokio::time::timeout(REMOTE_LIMIT, tr.put(&local, &base, &name)).await;
    let write = rate(size, started.elapsed());
    let failed = match put {
        Err(_) => Some("the server is too slow: not written in two minutes".to_string()),
        Ok(Err(e)) => Some(e),
        Ok(Ok(())) => None,
    };
    if let Some(e) = failed {
        let _ = tr.remove(&base, &name).await;
        return Err(e);
    }
    let started = Instant::now();
    let got = tokio::time::timeout(REMOTE_LIMIT, tr.get(&base, &name, Path::new("/dev/null"))).await;
    let read = rate(size, started.elapsed());
    let _ = tr.remove(&base, &name).await;
    match got {
        Err(_) => Err("the server is too slow: not read in two minutes".into()),
        Ok(Err(e)) => Err(e),
        Ok(Ok(())) => Ok(Speed { write, read, bytes: size, at: now_ms() as u64, direct: false, path: String::new() }),
    }
}

/// Essaie un serveur et garde le résultat.
pub async fn run(s: &Shared, id: &str) -> Result<Speed, String> {
    let t = storage::find(&s.data_dir, id).ok_or("no such storage server")?;
    let _busy = Busy::take(id).ok_or("a test is already under way on this server")?;
    // Un dossier de ce serveur (un dossier du serveur, un partage monté) : par ce dossier, comme
    // l'écrira un espace d'appli.
    let speed = if let Some(dir) = t.local_dir().filter(|_| t.kind == "dir" || storage::mount_fault(&t).is_none()) {
        storage::mounted(&t)?;
        tokio::task::spawn_blocking(move || local(&dir, SIZE, LOCAL_LIMIT)).await.map_err(|e| e.to_string())??
    } else {
        remote(&t, &s.data_dir).await?
    };
    keep(&s.data_dir, id, Some(speed.clone()));
    Ok(speed)
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/storage/{id}/speed", post(api))
}

async fn api(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if storage::find(&s.data_dir, &id).is_none() {
        return Err((StatusCode::NOT_FOUND, "no such storage server".into()));
    }
    let speed = run(&s, &id).await.map_err(bad)?;
    tracing::info!("{} mesure le débit du serveur de stockage {id} : {} Mo/s en écriture, {} Mo/s en lecture", me.username, speed.write, speed.read);
    Ok(Json(json!(speed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size_for(SIZE, None), Some(SIZE));
        assert_eq!(size_for(SIZE, Some(100 << 30)), Some(SIZE));
        // Peu de place : un quart, en blocs entiers.
        assert_eq!(size_for(SIZE, Some(1 << 30)), Some(256 << 20));
        assert_eq!(size_for(SIZE, Some(100 << 20)), None);
        assert_eq!(rate(100_000_000, Duration::from_secs(2)), 50.0);
    }

    #[test]
    fn a_local_space_needs_a_measured_write_speed() {
        let nas =
            Target { id: "ab12".into(), name: "NAS".into(), kind: "nfs".into(), host: "nas".into(), path: "/v".into(), mount: true, ..Default::default() };
        let at = |path: &str, write: f64| Speed { write, read: write, bytes: 1, at: 1, direct: true, path: path.into() };
        assert!(enough(&nas, None, 100.0).unwrap_err().contains("not measured"));
        // Mesuré par le protocole, ou ailleurs : pas ce qu'écrira l'espace.
        assert!(enough(&nas, Some(&at("", 900.0)), 100.0).is_err());
        assert!(enough(&nas, Some(&at("/mnt/strata/ab12", 80.0)), 100.0).unwrap_err().contains("80 MB/s written, 100 MB/s needed"));
        assert!(enough(&nas, Some(&at("/mnt/strata/ab12", 450.0)), 100.0).is_ok());
        // Un dossier du serveur mesuré avant que le chemin soit gardé.
        let dir = Target { name: "D".into(), kind: "dir".into(), path: "/mnt/nas".into(), ..Default::default() };
        assert!(enough(&dir, Some(&at("", 300.0)), 100.0).is_ok());
        // SFTP : jamais.
        let sftp = Target { name: "S".into(), kind: "sftp".into(), host: "h".into(), ..Default::default() };
        assert!(enough(&sftp, Some(&at("", 900.0)), 1.0).is_err());
    }

    #[test]
    fn one_test_at_a_time() {
        let a = Busy::take("nas").unwrap();
        assert!(running("nas"));
        assert!(Busy::take("nas").is_none());
        drop(a);
        assert!(!running("nas"));
        assert!(Busy::take("nas").is_some());
    }

    #[test]
    fn a_folder_is_written_then_read_then_cleaned() {
        let dir = std::env::temp_dir().join(format!("strata-speed-{}", strata_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let free = crate::disks::space(&dir).map(|(_, f)| f).unwrap_or(0);
        if free / 4 >= MIN_SIZE {
            let s = local(&dir, MIN_SIZE, Duration::from_secs(20)).unwrap();
            assert_eq!(s.bytes, MIN_SIZE);
            assert!(s.write > 0.0 && s.read > 0.0);
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the test file is removed");
        }
        assert!(local(&dir.join("missing"), MIN_SIZE, Duration::from_secs(1)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
