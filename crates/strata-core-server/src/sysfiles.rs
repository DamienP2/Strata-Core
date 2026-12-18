//! Les fichiers du système d'une nouvelle version du Core (services systemd, règle polkit,
//! `strata-media-setup`, fichiers de /etc), posés sans opération manuelle après une mise à jour du
//! Core depuis l'interface. Le Core, sans droits, ne remplace que /opt/strata/bin ; une fois
//! confirmé (une minute de marche), il demande `system-files` à `strata-sysupdate.service` avec sa
//! version (Réglages › Mises à jour : l'état, le journal).
//!
//! En root (`strata-media-setup sysupdate-setup`) : la version, `x.y.z` stricte, jamais plus
//! ancienne que celle des fichiers déjà posés ; l'installateur `strata-install` de cette release,
//! téléchargé depuis l'adresse fixe des releases de Strata-Core dans un dossier à root seul, son
//! empreinte vérifiée dans `SHA256SUMS` (et sa signature, quand une clé est connue) ; puis
//! `strata-install --system-files --yes`, rien d'autre. Il prend lui-même le Core de sa release
//! (empreinte de `release.json`) pour les services et la copie à root, et ne touche ni au Core en
//! place ni à sa marche. Le Core ne choisit que la version.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

/// Le dépôt des releases : fixe, jamais donné par le Core.
const REPO: &str = "DamienP2/Strata-Core";
/// Le bilan et le journal (écrits par root, lisibles par tous).
pub const OUTCOME: &str = "/var/log/strata-sysfiles.json";
pub const LOG: &str = "/var/log/strata-sysfiles.log";
/// La version des fichiers du système posés (écrite par l'installateur).
pub const VERSION_FILE: &str = "/usr/lib/strata/system-files.version";
/// Le dossier à root où l'installateur est téléchargé (dans un sous-dossier neuf, 0700).
const HELPER_DIR: &str = "/usr/lib/strata";
const CORE_BIN: &str = "/opt/strata/bin/strata-core";
const CORE_UNIT: &str = "/etc/systemd/system/strata-core.service";
/// Ce qu'un serveur d'avant ce service doit lancer une fois.
pub const INSTALL_CMD: &str = "curl -fsSL https://github.com/DamienP2/Strata-Core/releases/latest/download/install.sh | sudo bash -s -- --update";
/// Les clés publiques Ed25519 (base64) qui signent `SHA256SUMS` (`SHA256SUMS.sig`). Aucune
/// aujourd'hui : l'empreinte seule fait foi, comme pour install.sh. Une clé ajoutée ici rend la
/// signature obligatoire.
const RELEASE_KEYS: &[&str] = &[];
const MAX_SUMS: u64 = 64 << 10;
const MAX_INSTALLER: u64 = 256 << 20;

pub type Ver = (u64, u64, u64);

/// Une version `x.y.z` stricte (chiffres seulement, sans zéro en tête).
pub fn strict(v: &str) -> Option<Ver> {
    let parts: Vec<&str> = v.split('.').collect();
    if v.len() > 32 || parts.len() != 3 {
        return None;
    }
    let n = |p: &str| (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'))).then(|| p.parse().ok()).flatten();
    Some((n(parts[0])?, n(parts[1])?, n(parts[2])?))
}

/// Une version posée (une préversion comptée comme sa version).
fn loose(v: &str) -> Option<Ver> {
    strict(v.trim().split(['-', '+']).next()?)
}

/// La version des fichiers du système posés.
pub fn installed() -> Option<Ver> {
    std::fs::read_to_string(VERSION_FILE).ok().and_then(|t| loose(&t))
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Outcome {
    pub version: Option<String>,
    pub start: u64,
    pub end: Option<u64>,
    pub running: bool,
    pub ok: bool,
    pub error: Option<String>,
    /// Le service strata-core a changé : pris au prochain redémarrage du Core.
    pub restart_core: bool,
}

pub fn read_outcome() -> Option<Outcome> {
    std::fs::read_to_string(OUTCOME).ok().and_then(|t| serde_json::from_str(&t).ok())
}

// ---------- Côté root ----------

/// Refuse une version plus ancienne que celle des fichiers posés (`floor`).
pub fn check_order(want: Ver, floor: Option<Ver>) -> Result<(), String> {
    match floor {
        Some(f) if f > want => {
            Err(format!("the system files are already those of {}.{}.{}: {}.{}.{} is older (no rollback)", f.0, f.1, f.2, want.0, want.1, want.2))
        }
        _ => Ok(()),
    }
}

/// L'empreinte publiée de `name` : la ligne `<sha256>  <name>` exacte de `SHA256SUMS`.
pub fn expected_sum(sums: &str, name: &str) -> Result<String, String> {
    sums.lines()
        .find_map(|l| {
            let (sum, file) = l.split_once("  ")?;
            (file.trim_end_matches('\r') == name).then(|| sum.trim().to_ascii_lowercase())
        })
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| format!("{name} has no fingerprint in SHA256SUMS"))
}

/// L'empreinte SHA-256 d'un fichier.
pub fn sha256_of(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut h = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(crate::install::hex(h.finish().as_ref()))
}

/// Le fichier a l'empreinte publiée.
pub fn verify(path: &Path, want: &str) -> Result<(), String> {
    if sha256_of(path)?.eq_ignore_ascii_case(want) {
        Ok(())
    } else {
        Err(format!("{} does not match its published fingerprint", path.file_name().unwrap_or_default().to_string_lossy()))
    }
}

/// La signature de `SHA256SUMS` par l'une des clés. Sans clé : rien à vérifier (faux). Avec des
/// clés : la signature est obligatoire (base64, ou ses 64 octets bruts).
pub fn check_signature(sums: &[u8], sig: Option<&[u8]>, keys: &[&str]) -> Result<bool, String> {
    use base64::Engine;
    if keys.is_empty() {
        return Ok(false);
    }
    let sig = sig.ok_or("SHA256SUMS is not signed")?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let sig =
        if sig.len() == 64 { sig.to_vec() } else { b64.decode(String::from_utf8_lossy(sig).trim()).map_err(|_| "the signature is unreadable".to_string())? };
    let ok = keys
        .iter()
        .filter_map(|k| b64.decode(k.trim()).ok())
        .any(|k| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, k).verify(sums, &sig).is_ok());
    if ok {
        Ok(true)
    } else {
        Err("the signature of SHA256SUMS is not valid".into())
    }
}

/// Un dossier neuf à root seul (0700) dans `parent`.
fn private_dir(parent: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = parent.join(format!(".sysfiles-{}", strata_core::new_id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Un fichier de la release `v` (adresse fixe), dans `to` (neuf) ou en mémoire ; au plus `max` octets.
fn fetch(agent: &ureq::Agent, version: &str, file: &str, max: u64, to: Option<&Path>) -> Result<Vec<u8>, String> {
    let url = format!("https://github.com/{REPO}/releases/download/v{version}/{file}");
    let res = agent.get(&url).call().map_err(|e| format!("cannot reach GitHub: {e}"))?;
    match res.status().as_u16() {
        200 => {}
        404 => return Err(format!("{file} is not in the release {version}")),
        c => return Err(format!("{file}: GitHub answered HTTP {c}")),
    }
    let mut body = res.into_body().into_reader().take(max + 1);
    let mut out = None;
    if let Some(p) = to {
        use std::os::unix::fs::OpenOptionsExt;
        out = Some(std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(p).map_err(|e| format!("cannot write {}: {e}", p.display()))?);
    }
    let mut mem = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("the download was cut: {e}"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > max {
            return Err(format!("{file} is too big"));
        }
        match out.as_mut() {
            Some(f) => f.write_all(&buf[..n]).map_err(|e| e.to_string())?,
            None => mem.extend_from_slice(&buf[..n]),
        }
    }
    if let Some(f) = out {
        f.sync_all().map_err(|e| e.to_string())?;
    }
    Ok(mem)
}

/// La version demandée, sinon celle du Core en place (lancé sous le compte du service, jamais en root).
fn target_version(requested: Option<&str>) -> Result<String, String> {
    let v = match requested {
        Some(v) => v.to_string(),
        None => {
            let d = crate::cmd::run("runuser", &["-u", "strata", "--", CORE_BIN, "--version"], Duration::from_secs(20))
                .map_err(|_| "the Core does not tell its version".to_string())?;
            d.stdout.trim().strip_prefix("strata-core ").unwrap_or_default().trim().to_string()
        }
    };
    strict(&v).map(|_| v.clone()).ok_or_else(|| format!("{:?} is not a version (x.y.z)", v.chars().take(40).collect::<String>()))
}

/// Les fichiers du système de la release `version` ; vrai si le service strata-core a changé.
fn run(log: &mut std::fs::File, requested: Option<&str>) -> Result<(String, bool), String> {
    let version = target_version(requested)?;
    let want = strict(&version).unwrap_or_default();
    // Le plancher : les fichiers posés, et cette copie elle-même (posée avec eux).
    let floor = [installed(), loose(strata_core::VERSION)].into_iter().flatten().max();
    check_order(want, floor)?;
    let _ = writeln!(log, "release {REPO} v{version}");
    let dir = TmpDir(private_dir(Path::new(HELPER_DIR))?);
    let agent = crate::install::agent();
    let sums = fetch(&agent, &version, "SHA256SUMS", MAX_SUMS, None)?;
    let sig = if RELEASE_KEYS.is_empty() { None } else { fetch(&agent, &version, "SHA256SUMS.sig", MAX_SUMS, None).ok() };
    if check_signature(&sums, sig.as_deref(), RELEASE_KEYS)? {
        let _ = writeln!(log, "SHA256SUMS: signature checked");
    }
    let name = format!("strata-install-{version}-linux-x86_64");
    let sum = expected_sum(&String::from_utf8_lossy(&sums), &name)?;
    let installer = dir.0.join("strata-install");
    fetch(&agent, &version, &name, MAX_INSTALLER, Some(&installer))?;
    verify(&installer, &sum)?;
    let _ = writeln!(log, "{name}: fingerprint {sum} checked");
    let before = std::fs::read(CORE_UNIT).ok();
    let _ = writeln!(log, "$ strata-install --system-files --yes");
    let _ = log.flush();
    let status = Command::new(&installer)
        .args(["--system-files", "--yes"])
        .env_clear()
        .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(log.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null()))
        .stderr(log.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null()))
        .status()
        .map_err(|e| format!("strata-install: {e}"))?;
    if !status.success() {
        return Err(format!("strata-install --system-files failed ({status})"));
    }
    Ok((version, std::fs::read(CORE_UNIT).ok() != before))
}

fn write_outcome(o: &Outcome) {
    let _ = strata_core::files::write_atomic(Path::new(OUTCOME), serde_json::to_string_pretty(o).unwrap_or_default().as_bytes(), false);
}

/// `system-files`, en root : le bilan et le journal à part (ceux du pilote et du noyau gardés).
pub fn apply(requested: Option<&str>) -> Result<(), String> {
    let mut o = Outcome { version: requested.map(|v| v.chars().take(40).collect()), start: unix_now(), running: true, ..Outcome::default() };
    let mut log = match std::fs::File::create(LOG) {
        Ok(f) => f,
        Err(e) => {
            o.running = false;
            o.end = Some(unix_now());
            o.error = Some(format!("cannot write {LOG}: {e}"));
            write_outcome(&o);
            return Err(o.error.unwrap_or_default());
        }
    };
    write_outcome(&o);
    let _ = writeln!(log, "strata-sysupdate: system files");
    let r = run(&mut log, requested);
    o.running = false;
    o.end = Some(unix_now());
    match r {
        Ok((v, restart)) => {
            o.ok = true;
            o.version = Some(v);
            o.restart_core = restart;
            if restart {
                let _ = writeln!(log, "strata-core.service changed: taken at the next restart of the Core");
            }
            let _ = writeln!(log, "done");
        }
        Err(e) => {
            let _ = writeln!(log, "error: {e}");
            o.error = Some(e);
        }
    }
    write_outcome(&o);
    o.error.map_or(Ok(()), Err)
}

// ---------- Côté Core ----------

#[derive(Default)]
struct Asked {
    /// La version demandée par ce processus, et quand.
    version: Option<(String, Instant)>,
    /// La demande n'a pas pu partir.
    error: Option<String>,
}

static ASKED: Mutex<Asked> = Mutex::new(Asked { version: None, error: None });

fn asked<R>(f: impl FnOnce(&mut Asked) -> R) -> R {
    f(&mut ASKED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Ce que l'interface montre : `ok`, `running`, `failed` ou `installer` (le serveur n'a pas encore
/// ce service : la commande à lancer une fois).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ok,
    Running,
    Failed,
    Installer,
}

/// L'état, d'après la version du Core, le service root (`unit`), les fichiers posés et le bilan.
pub fn state(core: &str, unit: bool, files: Option<Ver>, outcome: Option<&Outcome>, running: bool) -> State {
    if running {
        return State::Running;
    }
    let (Some(files), Some(me)) = (files.filter(|_| unit), loose(core)) else { return State::Installer };
    if files >= me {
        return State::Ok;
    }
    // Une préversion : pas de release à prendre.
    if strict(core).is_none() {
        return State::Installer;
    }
    if outcome.is_some_and(|o| !o.ok && !o.running && o.version.as_deref() == Some(core)) {
        return State::Failed;
    }
    State::Running
}

fn files_running() -> bool {
    let recent = asked(|a| a.version.as_ref().is_some_and(|(_, t)| t.elapsed() < Duration::from_secs(3 * 3600)));
    (recent || read_outcome().is_some_and(|o| o.running)) && crate::sysupdate::running()
}

/// L'état pour la page Mises à jour (rien hors d'un serveur installé).
pub fn view() -> Value {
    if !Path::new(CORE_BIN).exists() {
        return Value::Null;
    }
    let outcome = read_outcome();
    let running = files_running();
    let mut st = state(strata_core::VERSION, crate::sysupdate::available(), installed(), outcome.as_ref(), running);
    let error = asked(|a| a.error.clone()).or_else(|| outcome.as_ref().and_then(|o| o.error.clone()));
    if st == State::Running && !running && asked(|a| a.error.is_some()) {
        st = State::Failed;
    }
    // Seulement si les fichiers ont été posés après le démarrage de ce Core : redémarré depuis, plus rien à faire.
    let started = crate::sysupdate::started();
    let restart = st == State::Ok && outcome.as_ref().is_some_and(|o| needs_restart(o, started));
    json!({
        "state": match st { State::Ok => "ok", State::Running => "running", State::Failed => "failed", State::Installer => "installer" },
        "error": if st == State::Failed { error } else { None },
        "progress": if running { crate::sysupdate::last_line(&crate::sysupdate::tail(LOG, 4096)) } else { None },
        "restartCore": restart,
        "command": if st == State::Installer { Some(INSTALL_CMD) } else { None },
    })
}

/// La version à demander maintenant : un Core plus récent que ses fichiers, confirmé (une minute de
/// marche), pas déjà demandée par ce processus, sans échec pour elle (on réessaie à la main).
pub fn due(exe: &Path) -> Option<String> {
    let core = strata_core::VERSION;
    let me = strict(core)?;
    let files = installed()?;
    if files >= me || !crate::updates::confirmed(exe) || asked(|a| a.version.as_ref().is_some_and(|(v, _)| v == core)) {
        return None;
    }
    if read_outcome().is_some_and(|o| !o.ok && !o.running && o.version.as_deref() == Some(core)) {
        return None;
    }
    Some(core.to_string())
}

/// Demande les fichiers du système de ce Core au service root.
pub fn ask() -> Result<(), String> {
    let core = strata_core::VERSION;
    strict(core).ok_or_else(|| format!("{core} is not a release"))?;
    asked(|a| {
        a.version = Some((core.to_string(), Instant::now()));
        a.error = None;
    });
    let r = crate::sysupdate::send(crate::sysupdate::Request { action: crate::sysupdate::Action::SystemFiles, auto: true, version: Some(core.to_string()) });
    if let Err(e) = &r {
        asked(|a| a.error = Some(e.clone()));
    }
    r
}

/// Le service strata-core a été changé après le démarrage de ce Core (`started`, 0 : inconnu).
fn needs_restart(o: &Outcome, started: u64) -> bool {
    started > 0 && o.ok && o.restart_core && o.version.as_deref() == Some(strata_core::VERSION) && o.end.is_some_and(|e| e >= started)
}

/// Le service strata-core a changé depuis le démarrage de ce Core : le bandeau le dit.
pub fn tell_restart(s: &crate::state::AppState, started: u64) {
    if let Some(o) = read_outcome() {
        if needs_restart(&o, started) {
            s.revs.need_core_restart("system-files", true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_only_for_files_laid_after_this_core_started() {
        let o = Outcome { version: Some(strata_core::VERSION.into()), ok: true, restart_core: true, end: Some(1_000), ..Outcome::default() };
        assert!(needs_restart(&o, 900), "posés après le démarrage : à redémarrer");
        assert!(!needs_restart(&o, 1_100), "Core redémarré depuis : plus rien");
        assert!(!needs_restart(&o, 0), "démarrage inconnu : rien");
        assert!(!needs_restart(&Outcome { restart_core: false, ..o.clone() }, 900));
    }

    #[test]
    fn versions_are_strict() {
        assert_eq!(strict("1.12.0"), Some((1, 12, 0)));
        for bad in ["1.2", "1.2.3.4", "01.2.3", "1.2.3-rc.1", "v1.2.3", "1.2.3 ", "1.2.3/../x", "", "1..3", "1.2.-3"] {
            assert!(strict(bad).is_none(), "{bad}");
        }
        assert_eq!(loose("1.2.3-rc.1\n"), Some((1, 2, 3)));
    }

    #[test]
    fn never_back() {
        assert!(check_order((1, 2, 3), None).is_ok());
        assert!(check_order((1, 2, 3), Some((1, 2, 3))).is_ok());
        assert!(check_order((1, 3, 0), Some((1, 2, 9))).is_ok());
        assert!(check_order((1, 2, 2), Some((1, 2, 3))).unwrap_err().contains("no rollback"));
        assert!(check_order((0, 9, 9), Some((1, 0, 0))).is_err());
    }

    #[test]
    fn fingerprints() {
        let dir = std::env::temp_dir().join(format!("strata-sysfiles-sum-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("strata-install");
        std::fs::write(&f, b"installer").unwrap();
        let good = sha256_of(&f).unwrap();
        let name = "strata-install-1.2.3-linux-x86_64";
        let sums = format!("{}  {name}.evil\n{good}  {name}\n{}  strata-core-1.2.3-linux-x86_64.tar.gz\n", "0".repeat(64), "1".repeat(64));
        assert_eq!(expected_sum(&sums, name).unwrap(), good);
        verify(&f, &good).unwrap();
        // Une fausse archive : l'empreinte ne correspond pas.
        std::fs::write(&f, b"something else").unwrap();
        assert!(verify(&f, &good).unwrap_err().contains("fingerprint"));
        // Pas de ligne, une ligne d'un autre fichier, une empreinte mal formée.
        assert!(expected_sum("", name).is_err());
        assert!(expected_sum(&format!("{good}  {name}.evil\n"), name).is_err());
        assert!(expected_sum(&format!("abc  {name}\n"), name).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signatures() {
        use base64::Engine;
        use ring::signature::KeyPair;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD;
        let key = b64.encode(pair.public_key().as_ref());
        let sums = b"abc  strata-install-1.2.3-linux-x86_64\n";
        let sig = pair.sign(sums);
        // Sans clé : rien à vérifier.
        assert_eq!(check_signature(sums, None, &[]), Ok(false));
        assert_eq!(check_signature(sums, Some(sig.as_ref()), &[key.as_str()]), Ok(true));
        assert_eq!(check_signature(sums, Some(b64.encode(sig.as_ref()).as_bytes()), &[key.as_str()]), Ok(true));
        assert!(check_signature(b"other", Some(sig.as_ref()), &[key.as_str()]).is_err());
        assert!(check_signature(sums, None, &[key.as_str()]).unwrap_err().contains("not signed"));
    }

    #[test]
    fn states() {
        let failed = Outcome { version: Some("1.3.0".into()), ok: false, end: Some(1), error: Some("x".into()), ..Outcome::default() };
        assert_eq!(state("1.3.0", true, Some((1, 3, 0)), None, false), State::Ok);
        assert_eq!(state("1.3.0", true, Some((1, 4, 0)), None, false), State::Ok);
        assert_eq!(state("1.3.0", true, Some((1, 2, 0)), None, false), State::Running);
        assert_eq!(state("1.3.0", true, Some((1, 2, 0)), Some(&failed), false), State::Failed);
        assert_eq!(state("1.3.0", true, Some((1, 2, 0)), Some(&failed), true), State::Running);
        // Un échec d'une autre version ne compte pas.
        assert_eq!(state("1.3.1", true, Some((1, 2, 0)), Some(&failed), false), State::Running);
        // Un serveur d'avant ce service : sans service root, ou sans version des fichiers.
        assert_eq!(state("1.3.0", false, Some((1, 2, 0)), None, false), State::Installer);
        assert_eq!(state("1.3.0", true, None, None, false), State::Installer);
        assert_eq!(state("1.3.0-rc.1", true, Some((1, 2, 0)), None, false), State::Installer);
    }
}
