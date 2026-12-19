//! Les modèles d'IA du catalogue du Core (`ai-models.json`) et leurs fichiers sur ce serveur :
//! `<données>/ai-models/<modèle>/`, lisibles par les plugins (`STRATA_AI_MODELS`).
//!
//! Un modèle est téléchargé fichier par fichier, chacun vérifié (taille et empreinte SHA-256 du
//! catalogue), dans `.partial-<modèle>/`, puis mis en place d'un coup avec sa fiche
//! (`strata-model.json`) : un téléchargement coupé ou annulé ne laisse rien. Un modèle sans adresse
//! ou sans empreinte vérifiée dans le catalogue n'est pas téléchargeable (`unavailable`) ; un modèle
//! `provided` (NVIDIA Maxine : pas de téléchargement public) est posé à la main dans son dossier.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};

use crate::hardware::gpu_libs::{self, Fetch, CANCELLED};

/// Un fichier d'un modèle.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelFile {
    /// Son nom dans le dossier du modèle (celui que le plugin ouvre).
    pub name: String,
    /// D'où il vient (vide : pas encore d'adresse vérifiée).
    pub url: String,
    pub bytes: u64,
    /// Son empreinte (vide : pas encore vérifiée).
    pub sha256: String,
    /// Sa licence et son dépôt, s'ils diffèrent de ceux du modèle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Un modèle du catalogue.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub licence: String,
    /// Son dépôt ou sa page.
    pub source: String,
    /// `onnxruntime` ou `tensorrt` : le moteur qui le fait tourner (installé par le Core).
    pub runtime: String,
    /// La mémoire GPU qu'il prend, estimée (Mo).
    pub gpu_mb: u64,
    /// La génération de carte NVIDIA demandée au moins (`Turing`), si elle compte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    /// Il demande une clé de licence (gardée par le Core, donnée au plugin seulement).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
    /// Pas de téléchargement : ses fichiers sont posés à la main dans son dossier.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub provided: bool,
    pub files: Vec<ModelFile>,
}

impl Model {
    /// Octets sur le disque.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    /// Téléchargeable : chaque fichier a une adresse HTTPS (HTTP en essai), une taille et une empreinte.
    pub fn downloadable(&self) -> bool {
        !self.provided
            && !self.files.is_empty()
            && self.files.iter().all(|f| (f.url.starts_with("https://") || f.url.starts_with("http://127.0.0.1")) && f.bytes > 0 && is_sha(&f.sha256))
    }
}

pub fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 128 && !n.starts_with('.') && !n.contains(['/', '\\']) && n != MARK
}

#[derive(Deserialize)]
struct CatalogFile {
    models: Vec<Model>,
}

/// Lit un catalogue et le vérifie (ids, noms de fichiers).
pub fn parse(text: &str) -> Result<Vec<Model>, String> {
    let c: CatalogFile = serde_json::from_str(text).map_err(|e| format!("AI catalogue: {e}"))?;
    let mut seen = std::collections::HashSet::new();
    for m in &c.models {
        let id_ok = !m.id.is_empty() && m.id.len() <= 48 && m.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-_".contains(c));
        if !id_ok || !seen.insert(m.id.clone()) {
            return Err(format!("AI catalogue: bad or repeated id {:?}", m.id));
        }
        if !matches!(m.runtime.as_str(), "onnxruntime" | "tensorrt") {
            return Err(format!("AI catalogue: {}: runtime is onnxruntime or tensorrt", m.id));
        }
        let mut names = std::collections::HashSet::new();
        if let Some(f) = m.files.iter().find(|f| !valid_name(&f.name) || !names.insert(f.name.clone())) {
            return Err(format!("AI catalogue: {}: bad file name {:?}", m.id, f.name));
        }
    }
    Ok(c.models)
}

/// Le catalogue : celui livré avec le Core, ou `STRATA_AI_CATALOG` (un fichier, pour les essais).
pub fn catalog() -> &'static [Model] {
    static C: OnceLock<Vec<Model>> = OnceLock::new();
    C.get_or_init(|| {
        let text = std::env::var("STRATA_AI_CATALOG").ok().and_then(|p| std::fs::read_to_string(p).ok());
        parse(text.as_deref().unwrap_or(include_str!("../../ai-models.json"))).unwrap_or_else(|e| {
            tracing::error!("{e}");
            Vec::new()
        })
    })
}

pub fn find(id: &str) -> Option<&'static Model> {
    catalog().iter().find(|m| m.id == id)
}

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("ai-models")
}

pub fn dir(data_dir: &Path, id: &str) -> PathBuf {
    root(data_dir).join(id)
}

/// La fiche d'un modèle téléchargé, écrite en dernier.
pub const MARK: &str = "strata-model.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: String,
    pub files: Vec<ModelFile>,
}

/// Le modèle est-il là : téléchargé (sa fiche, et chaque fichier à sa taille), ou posé à la main
/// (`provided` : son dossier n'est pas vide).
pub fn present(data_dir: &Path, m: &Model) -> bool {
    let d = dir(data_dir, &m.id);
    if m.provided {
        return std::fs::read_dir(&d).is_ok_and(|mut r| r.any(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().starts_with('.'))));
    }
    let Some(mark) = strata_core::files::read_json::<Mark>(&d.join(MARK)) else { return false };
    m.files
        .iter()
        .all(|f| mark.files.iter().any(|g| g.name == f.name && g.sha256 == f.sha256) && std::fs::metadata(d.join(&f.name)).is_ok_and(|x| x.len() == f.bytes))
}

/// Ses fichiers (posé à la main : ce qu'il y a dans son dossier).
pub fn files(data_dir: &Path, m: &Model) -> Vec<(String, PathBuf)> {
    let d = dir(data_dir, &m.id);
    if m.provided {
        let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(&d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| !n.starts_with('.'))
            .collect();
        v.sort();
        return v;
    }
    m.files.iter().map(|f| (f.name.clone(), d.join(&f.name))).collect()
}

/// Télécharge les fichiers de `m` dans `root/<id>/` ; `progress(reçu, total)`.
pub fn download(src: &dyn Fetch, m: &Model, root: &Path, cancel: &AtomicBool, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    if !m.downloadable() {
        return Err(format!("{} has no verified download", m.name));
    }
    let total = m.bytes();
    std::fs::create_dir_all(root).map_err(|e| format!("cannot create {}: {e}", root.display()))?;
    if let Some((_, free)) = crate::disks::space(root) {
        let need = total + (256 << 20);
        if free < need {
            return Err(format!("not enough disk space: {} needed, {} free", gpu_libs::gb(need), gpu_libs::gb(free)));
        }
    }
    let partial = root.join(format!(".partial-{}", m.id));
    let _ = std::fs::remove_dir_all(&partial);
    let r = (|| {
        std::fs::create_dir_all(&partial).map_err(|e| format!("cannot create {}: {e}", partial.display()))?;
        let mut done = 0u64;
        progress(0, total);
        for f in &m.files {
            gpu_libs::stopped(cancel)?;
            gpu_libs::save_checked(src.get(&f.url)?, &partial.join(&f.name), &f.name, f.bytes, &f.sha256, cancel, |n| {
                done += n;
                progress(done, total);
            })?;
        }
        strata_core::files::write_json(&partial.join(MARK), &Mark { id: m.id.clone(), files: m.files.clone() }, false)
            .map_err(|e| format!("cannot write {MARK}: {e}"))?;
        let to = root.join(&m.id);
        let _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&partial, &to).map_err(|e| format!("cannot move {}: {e}", partial.display()))
    })();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    r
}

/// Efface un modèle (posé à la main compris).
pub fn delete(data_dir: &Path, m: &Model) -> Result<(), String> {
    let d = dir(data_dir, &m.id);
    if d.exists() {
        std::fs::remove_dir_all(&d).map_err(|e| format!("cannot remove {}: {e}", d.display()))?;
    }
    Ok(())
}

// ---------- Les téléchargements en cours ----------

/// Où en est le téléchargement d'un modèle.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub running: bool,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    #[serde(skip)]
    cancel: Arc<AtomicBool>,
}

static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);

fn jobs() -> std::sync::MutexGuard<'static, Option<HashMap<String, Job>>> {
    JOBS.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn job(id: &str) -> Option<Job> {
    jobs().as_ref().and_then(|m| m.get(id).cloned())
}

/// Lance le téléchargement dans un fil à part ; `done(réussi)` à la fin.
pub fn start(data_dir: &Path, m: &'static Model, src: Box<dyn Fetch + Send>, done: impl FnOnce(bool) + Send + 'static) -> Result<(), String> {
    if !m.downloadable() {
        return Err(format!("{} has no verified download", m.name));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut g = jobs();
        let map = g.get_or_insert_with(HashMap::new);
        if map.get(&m.id).is_some_and(|j| j.running) {
            return Err(format!("{} is already being downloaded", m.name));
        }
        map.insert(m.id.clone(), Job { running: true, done: 0, total: m.bytes(), error: None, cancel: cancel.clone() });
    }
    let root = root(data_dir);
    let id = m.id.clone();
    let spawned = std::thread::Builder::new().name(format!("ai-{}", m.id)).spawn(move || {
        let r = download(src.as_ref(), m, &root, &cancel, |d, t| {
            if let Some(j) = jobs().as_mut().and_then(|x| x.get_mut(&id)) {
                j.done = d;
                j.total = t;
            }
        });
        match &r {
            Ok(()) => tracing::info!("modèle d'IA {} téléchargé", m.id),
            Err(e) if e == CANCELLED => tracing::info!("modèle d'IA {} : téléchargement annulé", m.id),
            Err(e) => tracing::warn!("modèle d'IA {} non téléchargé : {e}", m.id),
        }
        if let Some(j) = jobs().as_mut().and_then(|x| x.get_mut(&id)) {
            j.running = false;
            j.error = r.as_ref().err().filter(|e| *e != CANCELLED).cloned();
        }
        done(r.is_ok());
    });
    if let Err(e) = spawned {
        if let Some(j) = jobs().as_mut().and_then(|x| x.get_mut(&m.id)) {
            j.running = false;
            j.error = Some(format!("cannot start the download: {e}"));
        }
    }
    Ok(())
}

pub fn cancel(id: &str) {
    if let Some(j) = jobs().as_ref().and_then(|m| m.get(id)) {
        j.cancel.store(true, Ordering::SeqCst);
    }
}

/// Oublie l'erreur du dernier téléchargement (le modèle effacé, ou retenté).
pub fn forget(id: &str) {
    if let Some(m) = jobs().as_mut() {
        if m.get(id).is_some_and(|j| !j.running) {
            m.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_holds_together() {
        let c = parse(include_str!("../../ai-models.json")).unwrap();
        for id in ["modnet-yolox", "sam2.1-tiny", "maxine-aigs", "whisper-small"] {
            assert!(c.iter().any(|m| m.id == id), "{id}");
        }
        for m in &c {
            assert!(!m.name.is_empty() && !m.licence.is_empty() && m.source.starts_with("https://") && m.gpu_mb > 0, "{}", m.id);
            // Téléchargeable, ou dit honnêtement : posé à la main.
            assert!(m.downloadable() || m.provided, "{} has a file without a verified address", m.id);
            for f in &m.files {
                assert!(f.url.starts_with("https://") && is_sha(&f.sha256) && f.bytes > 0, "{}/{}", m.id, f.name);
                // Une adresse épinglée (une révision, une release), pas une branche qui bouge.
                assert!(!f.url.contains("/resolve/main/"), "{}", f.url);
            }
        }
        let maxine = c.iter().find(|m| m.id == "maxine-aigs").unwrap();
        assert!(maxine.key && maxine.provided && !maxine.downloadable() && maxine.runtime == "tensorrt");
        assert!(parse(r#"{"models": [{"id": "A", "runtime": "onnxruntime"}]}"#).is_err());
        assert!(parse(r#"{"models": [{"id": "a", "runtime": "x"}]}"#).is_err());
        assert!(parse(r#"{"models": [{"id": "a", "runtime": "onnxruntime", "files": [{"name": "../x"}]}]}"#).is_err());
    }
}
