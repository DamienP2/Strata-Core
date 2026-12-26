//! Les mises à jour (Réglages › Ce serveur › Mises à jour) : chercher les nouvelles versions du Core
//! et des applis installées depuis GitHub (à la demande, et chaque jour si on le veut), et mettre à
//! jour le Core lui-même.
//!
//! Le Core se met à jour ainsi : la release la plus récente de son dépôt (hors préversions), son
//! archive téléchargée et son empreinte vérifiée ; le nouveau programme est écrit à côté de
//! l'actuel, lancé une fois (`--version`, qui doit dire la version attendue), puis mis à sa place,
//! l'ancien gardé (`strata-core.previous`) ; enfin le Core redémarre. Même chose depuis une archive
//! envoyée (serveur sans internet). Avant, l'interface prévient si une appli installée n'accepterait
//! pas la nouvelle version. Les applis, elles, se mettent à jour par `install.rs`, et seulement vers
//! une version qui accepte le Core en place.
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Query, State},
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use http_body_util::BodyExt;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};
use strata_core::manifest::accepts;

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    install::{self, Job, ReleaseFile, Step, TempFile},
    state::Shared,
};

/// Une appli qui n'accepterait pas la nouvelle version du Core.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Blocked {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Les versions du Core qu'elle accepte.
    pub needs: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct CoreCheck {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    pub newer: bool,
    pub blocked: Vec<Blocked>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppCheck {
    /// La version la plus récente qui accepte ce Core.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    pub newer: bool,
    /// Une version encore plus récente, qui n'accepte pas ce Core : montrée, pas installable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<BlockedApp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct BlockedApp {
    pub version: String,
    /// Ce qui manque à ce Core (« >=0.6.0 »).
    pub needs: String,
}

/// Le résultat de la dernière recherche.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// Quand (secondes Unix).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core: Option<CoreCheck>,
    pub apps: BTreeMap<String, AppCheck>,
}

impl Checked {
    /// Combien de mises à jour du Core et des plugins attendent.
    pub fn count(&self) -> usize {
        usize::from(self.core.as_ref().is_some_and(|c| c.newer)) + self.apps.values().filter(|a| a.newer).count()
    }

    /// Tout ce qui est à mettre à jour : le Core, les plugins, et le système (`system`, 1 si le
    /// pilote NVIDIA ou le noyau attendent) ; le seul compte que montrent les pages.
    pub fn total(&self, system: usize) -> usize {
        self.count() + system
    }
}

pub struct Updates {
    /// Le programme du Core (retenu au démarrage : remplacé, son chemin ne se relit plus).
    exe: Mutex<PathBuf>,
    checked: Mutex<Checked>,
    job: Mutex<Option<Job>>,
    checking: std::sync::Arc<tokio::sync::Mutex<()>>,
    /// La dernière recherche automatique.
    last_auto: Mutex<Option<Instant>>,
}

impl Updates {
    /// Une mise à jour du Core est en cours (téléchargement, vérification, remplacement).
    pub fn busy(&self) -> bool {
        self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|j| j.running())
    }
}

impl Default for Updates {
    fn default() -> Self {
        Updates {
            exe: Mutex::new(std::env::current_exe().unwrap_or_else(|_| PathBuf::from("strata-core"))),
            checked: Mutex::default(),
            job: Mutex::default(),
            checking: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            last_auto: Mutex::default(),
        }
    }
}

impl Updates {
    pub fn exe(&self) -> PathBuf {
        self.exe.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Un autre programme à remplacer (crochet des essais).
    #[doc(hidden)]
    pub fn set_exe(&self, path: PathBuf) {
        *self.exe.lock().unwrap_or_else(|e| e.into_inner()) = path;
    }

    pub fn checked(&self) -> Checked {
        self.checked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn job(&self) -> Option<Job> {
        self.job.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_job(&self, f: impl FnOnce(&mut Job)) {
        if let Some(j) = self.job.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            f(j);
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn core_version() -> Version {
    Version::parse(strata_core::VERSION).expect("the Core's version")
}

/// La release du Core la plus récente (hors brouillons et préversions) : celle dont la fiche
/// s'appelle `strata-core`.
fn pick_core(agent: &ureq::Agent, api: &str, repo: &str, key: &str) -> Result<(install::GhRelease, ReleaseFile), String> {
    let mut res = install::gh_get(agent, &format!("{api}/repos/{repo}/releases?per_page=30"), repo, key, "application/vnd.github+json")?;
    let bytes = res.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(|e| format!("GitHub's answer is unreadable: {e}"))?;
    let list: Vec<install::GhRelease> = serde_json::from_slice(&bytes).map_err(|e| format!("GitHub's answer is unreadable: {e}"))?;
    for r in list.into_iter().filter(|r| !r.draft && !r.prerelease) {
        let Some(a) = r.assets.iter().find(|a| a.name == "release.json") else { continue };
        let mut res = install::gh_get(agent, &install::asset_url(api, repo, a.id), repo, key, "application/octet-stream")?;
        let bytes = res.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| format!("cannot read release.json of {}: {e}", r.tag_name))?;
        let file: ReleaseFile = serde_json::from_slice(&bytes).map_err(|e| format!("release.json of {} is unreadable: {e}", r.tag_name))?;
        if file.name == "strata-core" {
            return Ok((r, file));
        }
    }
    Err(format!("{repo} has no release of the Core"))
}

/// Ce qui, dans une plage de versions, ne va pas à ce Core.
fn missing(req: &VersionReq) -> String {
    let l: Vec<String> = req.comparators.iter().filter(|c| !c.matches(&core_version())).map(|c| c.to_string()).collect();
    if l.is_empty() {
        req.to_string()
    } else {
        l.join(", ")
    }
}

/// Cherche les nouvelles versions du Core et des applis installées depuis GitHub.
pub fn check(s: &Shared) -> Checked {
    let agent = install::agent();
    let api = s.installer.api();
    let repo = s.config.load().updates.core_repo.clone();
    let apps = s.apps.list();
    let core = match pick_core(&agent, &api, &repo, &s.installer.core_key()) {
        Ok((_, file)) => {
            let newer = file.version > core_version();
            let blocked = if newer {
                apps.iter()
                    .filter(|a| !accepts(&a.manifest.requires.core, &file.version))
                    .map(|a| Blocked {
                        id: a.manifest.id.clone(),
                        name: a.manifest.name.clone(),
                        version: a.manifest.version.to_string(),
                        needs: a.manifest.requires.core.to_string(),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            CoreCheck { latest: Some(file.version.to_string()), newer, blocked, error: None }
        }
        Err(e) => CoreCheck { error: Some(e), ..CoreCheck::default() },
    };
    let mut out = BTreeMap::new();
    for (id, src) in s.installer.sources() {
        let Some(app) = apps.iter().find(|a| a.manifest.id == id) else { continue };
        let here = &app.manifest.version;
        let c = match install::look(&agent, &api, &src.repo, &s.installer.key_or_core(&src.key)) {
            Ok((None, None)) => AppCheck { error: Some(format!("{} has no Strata release", src.repo)), ..AppCheck::default() },
            Ok((found, refused)) => {
                let file = found.map(|x| x.1);
                AppCheck {
                    newer: file.as_ref().is_some_and(|f| f.name == id && f.version > *here),
                    latest: file.map(|f| f.version.to_string()),
                    blocked: refused.filter(|(v, _)| v > here).map(|(v, req)| BlockedApp { version: v.to_string(), needs: missing(&req) }),
                    error: None,
                }
            }
            Err(e) => AppCheck { error: Some(e), ..AppCheck::default() },
        };
        out.insert(id, c);
    }
    let checked = Checked { at: Some(unix_now()), core: Some(core), apps: out };
    *s.updates.checked.lock().unwrap_or_else(|e| e.into_inner()) = checked.clone();
    tracing::info!("mises à jour cherchées : {} disponible(s)", checked.count());
    checked
}

/// La recherche quotidienne (si elle est voulue) : 10 minutes après le démarrage, puis toutes les
/// 24 heures. Appelée régulièrement par le service.
pub async fn tick(s: &Shared) {
    if !s.config.load().updates.daily || s.started_at.elapsed() < Duration::from_secs(600) {
        return;
    }
    {
        let mut last = s.updates.last_auto.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(24 * 3600)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let Ok(_one) = s.updates.checking.try_lock() else { return };
    let s2 = s.clone();
    let _ = tokio::task::spawn_blocking(move || check(&s2)).await;
}

/// Le nom du programme et sa version, d'après `<programme> --version` (« strata-core 0.3.0 »).
fn version_of(program: &Path) -> Result<Version, String> {
    // Juste écrit : un processus lancé en même temps (un autre fil du Core) peut tenir encore une
    // copie du descripteur d'écriture le temps de son exec (ETXTBSY) ; on réessaie un peu.
    let mut tries = 0;
    let mut child = loop {
        match Command::new(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            Ok(c) => break c,
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 40 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("the new Core does not start: {e}")),
        }
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the new Core does not answer".into());
            }
        }
    }
    let mut out = String::new();
    child.stdout.take().map(|mut o| o.read_to_string(&mut out));
    let v = out.trim().strip_prefix("strata-core ").ok_or_else(|| "the new program is not the Core".to_string())?;
    Version::parse(v.trim()).map_err(|_| "the new program is not the Core".to_string())
}

/// Met le Core d'une archive (`strata-core-<v>-linux-x86_64.tar.gz`) à la place de `exe` : écrit à
/// côté, essayé, puis mis en place ; l'ancien reste en `<exe>.previous`. Rend la nouvelle version.
pub fn replace_binary(exe: &Path, archive: &Path, expected: Option<&Version>) -> Result<Version, String> {
    let dir = exe.parent().ok_or("the Core's folder is unknown")?;
    let name = exe.file_name().ok_or("the Core's name is unknown")?.to_string_lossy().to_string();
    let new = TempFile(dir.join(format!(".{name}.new")));
    let mut f = std::fs::File::open(archive).map_err(|e| format!("cannot open the archive: {e}"))?;
    let mut magic = [0u8; 2];
    if f.read_exact(&mut magic).is_err() || magic != [0x1f, 0x8b] {
        return Err("this is not a .tar.gz archive".into());
    }
    std::io::Seek::rewind(&mut f).map_err(|e| e.to_string())?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f)));
    let mut found = false;
    for e in ar.entries().map_err(|_| "this is not a .tar.gz archive".to_string())? {
        let mut e = e.map_err(|_| "the archive is damaged".to_string())?;
        let is_core = e.header().entry_type().is_file() && e.path().ok().and_then(|p| p.file_name().map(|n| n == "strata-core")).unwrap_or(false);
        if !is_core {
            continue;
        }
        if e.size() > install::MAX_ARCHIVE {
            return Err("the archive is too big".into());
        }
        let mut out = std::fs::File::create(&new.0).map_err(|e| format!("cannot write in {}: {e}", dir.display()))?;
        std::io::copy(&mut e, &mut out).map_err(|_| "the archive is damaged".to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
        found = true;
        break;
    }
    if !found {
        return Err("the archive holds no strata-core program".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new.0, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    let version = version_of(&new.0)?;
    if let Some(want) = expected {
        if *want != version {
            return Err(format!("the archive holds the Core {version}, not {want}"));
        }
    }
    if version <= core_version() {
        return Err(format!("this archive holds the Core {version}; this one is already {}", strata_core::VERSION));
    }
    let previous = dir.join(format!("{name}.previous"));
    std::fs::copy(exe, &previous).map_err(|e| format!("cannot keep the current Core: {e}"))?;
    std::fs::rename(&new.0, exe).map_err(|e| format!("cannot replace {}: {e}", exe.display()))?;
    // À confirmer : s'il ne tient pas une minute après trois démarrages, l'ancien revient.
    let _ = std::fs::write(pending_path(exe), "0");
    // Les bibliothèques livrées avec lui (MXL, MTL), à côté : `<bin>/../lib`.
    match put_libs(archive, &dir.join("../lib")) {
        Ok(n) if n > 0 => tracing::info!("{n} fichiers de bibliothèques posés dans {}", dir.join("../lib").display()),
        Ok(_) => {}
        Err(e) => tracing::warn!("bibliothèques du nouveau Core non mises en place : {e}"),
    }
    tracing::info!("Core {version} mis à la place de {} (le précédent gardé)", strata_core::VERSION);
    Ok(version)
}

/// Le marqueur d'une mise à jour pas encore confirmée : `<exe>.pending`, le nombre de démarrages.
fn pending_path(exe: &Path) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(".pending");
    PathBuf::from(p)
}

/// Au démarrage : un Core tout juste mis à jour qui a déjà démarré trois fois sans tenir une minute
/// (il plante, ne trouve pas ses bibliothèques…) laisse la place à l'ancien. Vrai si l'ancien est
/// remis : il faut alors le relancer.
pub fn guard_start(exe: &Path) -> bool {
    let marker = pending_path(exe);
    let Ok(text) = std::fs::read_to_string(&marker) else { return false };
    let tries: u32 = text.trim().parse().unwrap_or(0) + 1;
    let previous = exe.with_file_name(format!("{}.previous", exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    if tries > 3 && previous.exists() {
        let _ = std::fs::remove_file(&marker);
        match std::fs::rename(&previous, exe) {
            Ok(()) => {
                eprintln!("strata-core: the new Core did not hold after 3 starts: the previous one is back");
                return true;
            }
            Err(e) => eprintln!("strata-core: cannot put the previous Core back: {e}"),
        }
        return false;
    }
    let _ = std::fs::write(&marker, tries.to_string());
    false
}

/// La mise à jour du Core est confirmée (ou il n'y en avait pas).
pub fn confirmed(exe: &Path) -> bool {
    !pending_path(exe).exists()
}

/// Le Core tient (une minute de marche) : la mise à jour est confirmée.
pub fn confirm_start(exe: &Path) {
    let _ = std::fs::remove_file(pending_path(exe));
}

/// Sort `lib/` de l'archive du Core (MXL ; MTL et DPDK sous `mtl/`) dans `dir`.
fn put_libs(archive: &Path, dir: &Path) -> Result<usize, String> {
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f)));
    let mut n = 0;
    for e in ar.entries().map_err(|_| "not a .tar.gz archive".to_string())? {
        let mut e = e.map_err(|_| "the archive is damaged".to_string())?;
        let p = e.path().map_err(|e| e.to_string())?.to_path_buf();
        // `strata-core-x.y.z-linux-x86_64/lib/<chemin>` : MXL, et MTL avec DPDK sous `mtl/`.
        let mut parts = p.components();
        parts.next();
        if parts.next().map(|c| c.as_os_str()) != Some(std::ffi::OsStr::new("lib")) {
            continue;
        }
        let rest: std::path::PathBuf = parts.collect();
        if rest.as_os_str().is_empty() || rest.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            continue;
        }
        let to = dir.join(&rest);
        if e.header().entry_type().is_dir() {
            std::fs::create_dir_all(&to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
            continue;
        }
        let parent = to.parent().unwrap_or(dir);
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        // Posé à côté puis renommé : un Core qui tourne garde l'ancienne en mémoire.
        let tmp = parent.join(format!(".{}.new", to.file_name().unwrap_or_default().to_string_lossy()));
        let _ = std::fs::remove_file(&tmp);
        e.unpack(&tmp).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        std::fs::rename(&tmp, &to).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        n += 1;
    }
    Ok(n)
}

/// Lance la mise à jour du Core depuis GitHub, en tâche de fond ; le Core redémarre à la fin.
pub fn start_core(s: &Shared) -> Result<Job, String> {
    let repo = s.config.load().updates.core_repo.clone();
    let job = Job::new(&repo);
    {
        let mut slot = s.updates.job.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|j| j.running()) {
            return Err("the Core is already being updated".into());
        }
        *slot = Some(job.clone());
    }
    let s = s.clone();
    tokio::spawn(async move {
        let s2 = s.clone();
        let r = tokio::task::spawn_blocking(move || fetch_core(&s2, &repo)).await.unwrap_or_else(|e| Err(e.to_string()));
        match r {
            Ok(v) => {
                s.updates.set_job(|j| {
                    j.version = Some(v.to_string());
                    j.finish(Step::Done);
                });
                restart_soon(&s);
            }
            Err(e) => {
                tracing::warn!("mise à jour du Core échouée : {e}");
                s.updates.set_job(|j| {
                    j.error = Some(e);
                    j.finish(Step::Failed);
                });
            }
        }
    });
    Ok(job)
}

fn fetch_core(s: &Shared, repo: &str) -> Result<Version, String> {
    let agent = install::agent();
    let api = s.installer.api();
    let key = s.installer.core_key();
    let (release, file) = pick_core(&agent, &api, repo, &key)?;
    if file.version <= core_version() {
        return Err(format!("this Core is already the latest ({})", strata_core::VERSION));
    }
    let wanted = file
        .assets
        .iter()
        .find(|a| a.kind == "core-linux-x86_64")
        .or_else(|| file.assets.iter().find(|a| a.name.starts_with("strata-core-") && a.name.ends_with("-linux-x86_64.tar.gz")))
        .ok_or_else(|| format!("release {} has no Core archive", release.tag_name))?;
    let asset = release.assets.iter().find(|a| a.name == wanted.name).ok_or_else(|| format!("{} is missing from release {}", wanted.name, release.tag_name))?;
    s.updates.set_job(|j| {
        j.step = Step::Downloading;
        j.version = Some(file.version.to_string());
        j.total = asset.size;
    });
    let tmp = TempFile(s.data_dir.join(format!(".core-{}.tar.gz", strata_core::new_id())));
    let sum = install::download(&agent, &install::asset_url(&api, repo, asset.id), repo, &key, &tmp.0, |done, total| {
        s.updates.set_job(|j| {
            j.done = done;
            j.total = total;
        })
    })?;
    if !sum.eq_ignore_ascii_case(wanted.sha256.trim()) {
        return Err("the download does not match its fingerprint".into());
    }
    s.updates.set_job(|j| j.step = Step::Installing);
    replace_binary(&s.updates.exe(), &tmp.0, Some(&file.version))
}

/// Le temps que l'interface voie la fin, puis le redémarrage (le nouveau programme).
fn restart_soon(s: &Shared) {
    let s = s.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        s.ask_restart();
    });
}

// ---------- API (administrateurs) ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/updates", get(read))
        .route("/api/updates/check", post(check_now))
        .route("/api/updates/settings", put(settings))
        .route("/api/updates/core", post(update_core))
        .route("/api/updates/core/upload", post(upload_core).layer(DefaultBodyLimit::disable()))
        .route("/api/updates/core/key", put(core_key))
}

/// Ce que la dernière recherche a trouvé, comparé à ce qui est installé maintenant : une appli
/// mise à jour depuis est « à jour » tout de suite, une appli retirée disparaît.
fn live(s: &Shared) -> Checked {
    let mut c = s.updates.checked();
    let newer = |latest: &Option<String>, have: &Version| latest.as_deref().and_then(|l| Version::parse(l).ok()).is_some_and(|l| l > *have);
    if let Some(core) = c.core.as_mut() {
        core.newer = newer(&core.latest, &core_version());
    }
    let apps = s.apps.list();
    c.apps.retain(|id, _| apps.iter().any(|a| &a.manifest.id == id));
    for (id, a) in c.apps.iter_mut() {
        if let Some(app) = apps.iter().find(|x| &x.manifest.id == id) {
            a.newer = newer(&a.latest, &app.manifest.version);
        }
    }
    c
}

fn state(s: &Shared) -> Value {
    let cfg = s.config.load();
    let checked = live(s);
    let system = crate::sysupdate::badge();
    json!({
        "core": {
            "version": strata_core::VERSION,
            "exe": s.updates.exe().display().to_string(),
            "repo": cfg.updates.core_repo,
            "key": !s.installer.core_key().is_empty(),
        },
        "daily": cfg.updates.daily,
        // Tout ce qui est à mettre à jour : le Core, les plugins et le système.
        "count": checked.total(system),
        // Le pilote NVIDIA et le noyau (Réglages › Mises à jour › Système) : 1 si quelque chose attend.
        "system": system,
        // Les fichiers du système de cette version (posés en root après une mise à jour).
        "systemFiles": crate::sysfiles::view(),
        "checked": checked,
        "checking": s.updates.checking.try_lock().is_err(),
        "job": s.updates.job(),
    })
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    // L'état des fichiers du système peut demander à systemd si son service tourne.
    Ok(Json(blocking(move || state(&s)).await?))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct CheckAsk {
    /// Ne relire GitHub que si la dernière recherche a plus de tant de secondes.
    max_age: Option<u64>,
    /// Répondre tout de suite ; la recherche continue (l'état dit `checking`).
    background: bool,
}

async fn check_now(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<CheckAsk>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if let (Some(max), Some(at)) = (q.max_age, s.updates.checked().at) {
        if unix_now().saturating_sub(at) < max {
            return Ok(Json(state(&s)));
        }
    }
    if q.background {
        // Une recherche déjà en cours suffit.
        if let Ok(one) = s.updates.checking.clone().try_lock_owned() {
            let s2 = s.clone();
            tokio::spawn(async move {
                let _one = one;
                let _ = tokio::task::spawn_blocking(move || check(&s2)).await;
            });
        }
        return Ok(Json(state(&s)));
    }
    let _one = s.updates.checking.lock().await;
    let s2 = s.clone();
    blocking(move || check(&s2)).await?;
    Ok(Json(state(&s)))
}

#[derive(Deserialize)]
struct SettingsBody {
    daily: bool,
}

async fn settings(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<SettingsBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        s2.update_config(|cfg| {
            cfg.updates.daily = b.daily;
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    Ok(Json(state(&s)))
}

async fn update_core(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<(StatusCode, Json<Value>)> {
    require(me.admin)?;
    start_core(&s).map_err(bad)?;
    tracing::info!("mise à jour du Core demandée par {}", me.username);
    Ok((StatusCode::ACCEPTED, Json(state(&s))))
}

/// Une archive du Core envoyée par le navigateur (serveur sans internet) ; le Core redémarre.
async fn upload_core(State(s): State<Shared>, CurrentUser(me): CurrentUser, mut body: Body) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let tmp = TempFile(s.data_dir.join(format!(".core-upload-{}.tar.gz", strata_core::new_id())));
    {
        use tokio::io::AsyncWriteExt;
        let mut f = tokio::fs::File::create(&tmp.0).await.map_err(crate::api::internal)?;
        let mut size = 0u64;
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|e| bad(format!("the upload was cut: {e}")))?;
            if let Ok(data) = frame.into_data() {
                size += data.len() as u64;
                if size > install::MAX_ARCHIVE {
                    return Err((StatusCode::PAYLOAD_TOO_LARGE, "the archive is too big".into()));
                }
                f.write_all(&data).await.map_err(crate::api::internal)?;
            }
        }
        f.flush().await.map_err(crate::api::internal)?;
    }
    // Une mise à jour à la fois (depuis GitHub ou une archive) : le même fichier `.new` et un
    // seul redémarrage.
    {
        let mut slot = s.updates.job.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|j| j.running()) {
            return Err((StatusCode::CONFLICT, "the Core is already being updated".into()));
        }
        *slot = Some(Job::new("archive"));
    }
    // La suite dans une tâche à part : si le navigateur coupe (ou si le remplacement panique), la
    // mise à jour se finit quand même, et son état n'en reste jamais à « en cours ».
    let exe = s.updates.exe();
    let s2 = s.clone();
    let who = me.username.clone();
    let task = tokio::spawn(async move {
        let r = match tokio::task::spawn_blocking(move || replace_binary(&exe, &tmp.0, None)).await {
            Ok(r) => r,
            Err(e) => Err(format!("the update stopped: {e}")),
        };
        match &r {
            Ok(v) => {
                s2.updates.set_job(|j| {
                    j.version = Some(v.to_string());
                    j.finish(Step::Done);
                });
                tracing::info!("Core {v} installé depuis une archive par {who}");
                restart_soon(&s2);
            }
            Err(e) => s2.updates.set_job(|j| {
                j.error = Some(e.clone());
                j.finish(Step::Failed);
            }),
        }
        r
    });
    let v = task.await.map_err(crate::api::internal)?.map_err(bad)?;
    Ok(Json(json!({ "version": v.to_string() })))
}

#[derive(Deserialize)]
struct KeyBody {
    key: String,
}

async fn core_key(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<KeyBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    s.installer.set_core_key(&b.key).map_err(crate::api::internal)?;
    crate::catalog::forget();
    tracing::info!("clé du dépôt du Core changée par {}", me.username);
    Ok(Json(state(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_count_for_the_core_the_plugins_and_the_system() {
        let mut c = Checked { core: Some(CoreCheck { newer: true, ..Default::default() }), ..Default::default() };
        c.apps.insert("air".into(), AppCheck { newer: true, ..Default::default() });
        c.apps.insert("livecut".into(), AppCheck::default());
        assert_eq!(c.count(), 2);
        assert_eq!(c.total(1), 3, "the Core, Air and the system");
        assert_eq!(Checked::default().total(1), 1);
        assert_eq!(Checked::default().total(0), 0);
    }
}
