//! Le Core pris dans les releases GitHub de Strata-Core (sa fiche `release.json`, son empreinte),
//! ou dans une archive donnée (serveur sans internet).
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    assets: Vec<ManifestAsset>,
}

#[derive(Deserialize)]
struct ManifestAsset {
    name: String,
    kind: String,
    sha256: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .user_agent(format!("strata-install/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn sha256_file(p: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// La dernière release (ou `vX.Y.Z`) : télécharge l'archive du Core dans `dir`, vérifie son
/// empreinte ; (version, archive).
pub fn fetch_core(repo: &str, version: Option<&str>, dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<(String, PathBuf), String> {
    let a = agent();
    let url = match version {
        Some(v) => format!("https://api.github.com/repos/{repo}/releases/tags/v{}", v.trim_start_matches('v')),
        None => format!("https://api.github.com/repos/{repo}/releases/latest"),
    };
    let json = |r: ureq::http::Response<ureq::Body>| -> Result<String, String> { r.into_body().read_to_string().map_err(|e| e.to_string()) };
    let rel: GhRelease =
        serde_json::from_str(&json(a.get(&url).header("accept", "application/vnd.github+json").call().map_err(|e| format!("cannot reach GitHub: {e}"))?)?)
            .map_err(|e| e.to_string())?;
    let manifest_url = rel.assets.iter().find(|x| x.name == "release.json").ok_or_else(|| format!("release {} has no release.json", rel.tag_name))?;
    let m: Manifest = serde_json::from_str(&json(a.get(&manifest_url.browser_download_url).call().map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
    let core = m.assets.iter().find(|x| x.kind == "core-linux-x86_64").ok_or_else(|| format!("release {} has no Core archive", rel.tag_name))?;
    let gh = rel.assets.iter().find(|x| x.name == core.name).ok_or_else(|| format!("{} is missing from the release", core.name))?;
    let res = a.get(&gh.browser_download_url).call().map_err(|e| format!("download: {e}"))?;
    let total = res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let path = dir.join(&core.name);
    let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut body = res.into_body().into_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("the download was cut: {e}"))?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        progress(done, total);
    }
    let sum = sha256_file(&path)?;
    if !sum.eq_ignore_ascii_case(core.sha256.trim()) {
        return Err("the download does not match its fingerprint".into());
    }
    Ok((m.version, path))
}

/// Sort le programme `strata-core` de son archive (`strata-core-<v>-linux-x86_64/strata-core`).
pub fn extract_core(archive: &Path, to: &Path) -> Result<(), String> {
    let f = std::fs::File::open(archive).map_err(|e| format!("cannot open {}: {e}", archive.display()))?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    for e in ar.entries().map_err(|_| "not a .tar.gz archive".to_string())? {
        let mut e = e.map_err(|_| "the archive is damaged".to_string())?;
        let p = e.path().map_err(|e| e.to_string())?.to_path_buf();
        if p.file_name().is_some_and(|n| n == "strata-core") && e.header().entry_type().is_file() {
            let mut out = std::fs::File::create(to).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
            std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755));
            return Ok(());
        }
    }
    Err("this archive holds no strata-core".into())
}

/// Le fichier `rel` de l'archive, sous son dossier de tête (`strata-core-x.y.z-linux-x86_64/<rel>`),
/// copié vers `to` (un fichier neuf) ; false s'il n'y est pas.
pub fn extract_file(archive: &Path, rel: &Path, to: &Path) -> Result<bool, String> {
    let f = std::fs::File::open(archive).map_err(|e| format!("cannot open {}: {e}", archive.display()))?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    for e in ar.entries().map_err(|_| "not a .tar.gz archive".to_string())? {
        let mut e = e.map_err(|_| "the archive is damaged".to_string())?;
        let p = e.path().map_err(|e| e.to_string())?.to_path_buf();
        let mut parts = p.components();
        parts.next();
        if parts.as_path() == rel && e.header().entry_type().is_file() {
            let _ = std::fs::remove_file(to);
            let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
            std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// Le dossier `rel` sous `base`, créé au besoin et ouvert sans suivre aucun lien : `base` est au
/// compte du service, qui pourrait y remplacer un dossier par un lien vers /etc. Son chemin sûr
/// est `/proc/self/fd/<n>` tant que le fichier rendu reste ouvert.
fn open_dir_nofollow(base: &Path, rel: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let open = |p: &Path| std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(p);
    let mut cur = open(base)?;
    for c in rel.components() {
        let p = fd_path(&cur).join(c);
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        cur = open(&p)?;
    }
    Ok(cur)
}

fn fd_path(f: &std::fs::File) -> PathBuf {
    use std::os::unix::io::AsRawFd;
    PathBuf::from(format!("/proc/self/fd/{}", f.as_raw_fd()))
}

/// Sort les bibliothèques embarquées avec le Core (`lib/` de l'archive : MXL, et MTL avec DPDK
/// sous `lib/mtl/`) dans `dir`, liens compris. Rend combien.
pub fn extract_libs(archive: &Path, dir: &Path) -> Result<usize, String> {
    // `dir` lui-même est dans un dossier à root (/opt/strata) : sûr à créer ainsi.
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let f = std::fs::File::open(archive).map_err(|e| format!("cannot open {}: {e}", archive.display()))?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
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
        // Chaque dossier ouvert sans suivre de lien (le dossier est au compte du service).
        if e.header().entry_type().is_dir() {
            open_dir_nofollow(dir, &rest).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
            continue;
        }
        let parent = open_dir_nofollow(dir, rest.parent().unwrap_or(Path::new(""))).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Posé à côté (fichier neuf, jamais un lien suivi) puis renommé : un Core qui tourne garde
        // l'ancienne en mémoire.
        let (tmp, dst) = (fd_path(&parent).join(format!(".{name}.new")), fd_path(&parent).join(&name));
        let _ = std::fs::remove_file(&tmp);
        e.unpack(&tmp).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        std::fs::rename(&tmp, &dst).map_err(|e| format!("cannot write {}: {e}", to.display()))?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_core_out_of_its_archive() {
        let dir = std::env::temp_dir().join(format!("strata-install-rel-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pkg/strata-core-9.9.9-linux-x86_64")).unwrap();
        std::fs::write(dir.join("pkg/strata-core-9.9.9-linux-x86_64/strata-core"), b"#!/bin/sh\necho strata-core 9.9.9\n").unwrap();
        let status = std::process::Command::new("tar")
            .args(["-C", dir.join("pkg").to_str().unwrap(), "-czf", dir.join("core.tar.gz").to_str().unwrap(), "strata-core-9.9.9-linux-x86_64"])
            .status()
            .unwrap();
        assert!(status.success());
        extract_core(&dir.join("core.tar.gz"), &dir.join("bin")).unwrap();
        assert!(std::fs::read_to_string(dir.join("bin")).unwrap().contains("9.9.9"));
        assert_eq!(sha256_file(&dir.join("bin")).unwrap().len(), 64);
        assert!(extract_core(&dir.join("bin"), &dir.join("x")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn takes_the_libraries_with_their_folders_and_links() {
        let dir = std::env::temp_dir().join(format!("strata-install-libs-{}", std::process::id()));
        let top = dir.join("pkg/strata-core-9.9.9-linux-x86_64");
        std::fs::create_dir_all(top.join("lib/mtl/dpdk/pmds-26.2")).unwrap();
        std::fs::write(top.join("strata-core"), b"x").unwrap();
        std::fs::write(top.join("lib/libmxl.so.1.2.0"), b"mxl").unwrap();
        std::os::unix::fs::symlink("libmxl.so.1.2.0", top.join("lib/libmxl.so")).unwrap();
        std::fs::write(top.join("lib/mtl/dpdk/pmds-26.2/librte_net_ice.so"), b"ice").unwrap();
        std::fs::create_dir_all(top.join("mtl-manager")).unwrap();
        std::fs::write(top.join("mtl-manager/MtlManager"), b"manager").unwrap();
        let status = std::process::Command::new("tar")
            .args(["-C", dir.join("pkg").to_str().unwrap(), "-czf", dir.join("core.tar.gz").to_str().unwrap(), "strata-core-9.9.9-linux-x86_64"])
            .status()
            .unwrap();
        assert!(status.success());
        let out = dir.join("out");
        assert_eq!(extract_libs(&dir.join("core.tar.gz"), &out).unwrap(), 3);
        assert_eq!(std::fs::read_link(out.join("libmxl.so")).unwrap(), std::path::PathBuf::from("libmxl.so.1.2.0"));
        assert_eq!(std::fs::read(out.join("mtl/dpdk/pmds-26.2/librte_net_ice.so")).unwrap(), b"ice");
        assert!(!out.join("strata-core").exists());
        // MTL Manager hors de lib/ : jamais dans le dossier du compte du service ; pris à part.
        assert!(!out.join("mtl-manager").exists());
        assert!(extract_file(&dir.join("core.tar.gz"), Path::new("mtl-manager/MtlManager"), &dir.join("m")).unwrap());
        assert_eq!(std::fs::read(dir.join("m")).unwrap(), b"manager");
        assert!(!extract_file(&dir.join("core.tar.gz"), Path::new("mtl-manager/mtl.xdp.o"), &dir.join("x")).unwrap());
        assert!(!extract_file(&dir.join("core.tar.gz"), Path::new("MtlManager"), &dir.join("x")).unwrap());
        // Un dossier remplacé par un lien (vers /etc…) n'est jamais suivi.
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::remove_dir_all(out.join("mtl")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, out.join("mtl")).unwrap();
        assert!(extract_libs(&dir.join("core.tar.gz"), &out).is_err());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
