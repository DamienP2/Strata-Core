//! Les petits fichiers JSON lus à chaque requête (noms et logos des sources, quotas des applis),
//! gardés tant que le fichier ne change pas : chaque écriture (atomique) en fait un nouveau, dont
//! la date, la taille ou l'inode changent.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

type Stamp = Option<(SystemTime, u64, u64)>;
type Entry = (Stamp, Arc<dyn Any + Send + Sync>);

static CACHE: Mutex<Option<HashMap<(PathBuf, TypeId), Entry>>> = Mutex::new(None);

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), m.ino()))
}

/// Le contenu d'un fichier JSON (absent ou illisible : la valeur par défaut, l'erreur au
/// journal), relu seulement quand il a changé.
pub fn json<T: serde::de::DeserializeOwned + Default + Send + Sync + 'static>(path: &Path) -> Arc<T> {
    let key = (path.to_path_buf(), TypeId::of::<T>());
    let now = stamp(path);
    if let Some((at, v)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&key) {
        if *at == now {
            if let Ok(v) = v.clone().downcast::<T>() {
                return v;
            }
        }
    }
    let v: Arc<T> = Arc::new(strata_core::files::read_json(path).unwrap_or_default());
    // Gardé sous le tampon lu avant : un fichier réécrit entre-temps sera relu.
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, (now, v.clone()));
    v
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    #[test]
    fn kept_until_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("strata-cached-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("x.json");
        assert!(super::json::<BTreeMap<String, u32>>(&p).is_empty());
        strata_core::files::write_json(&p, &BTreeMap::from([("a".to_string(), 1u32)]), false).unwrap();
        let a = super::json::<BTreeMap<String, u32>>(&p);
        assert_eq!(a.get("a"), Some(&1));
        // Le même, sans relire.
        assert!(std::sync::Arc::ptr_eq(&a, &super::json::<BTreeMap<String, u32>>(&p)));
        // Même taille, écrit aussitôt : relu quand même (nouveau fichier).
        strata_core::files::write_json(&p, &BTreeMap::from([("a".to_string(), 2u32)]), false).unwrap();
        assert_eq!(super::json::<BTreeMap<String, u32>>(&p).get("a"), Some(&2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
