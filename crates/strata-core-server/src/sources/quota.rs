//! Les quotas des applis sur les sources (`source-quotas.json`) : celles qu'une appli peut lire,
//! combien à la fois, et les cœurs qu'elle peut prendre (au-delà, le garde-fou lui dit non pour
//! ce qu'on lance à la main). Une appli se nomme avec l'en-tête `X-Strata-App` (son
//! `STRATA_APP_ID`) ; le Core retient quelles sources elle lit (elle demande leur état au moins
//! toutes les 20 s).
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Quota {
    /// Les sources qu'elle peut lire (leurs clés) ; vide : toutes les sources actives.
    pub allowed: Vec<String>,
    /// Sources lues à la fois au plus ; 0 : pas de limite.
    pub max_sources: u32,
    /// Cœurs au plus (l'appli et ses programmes) ; 0 : pas de limite.
    pub max_cores: f32,
}

impl Quota {
    pub fn is_none(&self) -> bool {
        *self == Quota::default()
    }

    pub fn allows(&self, key: &str) -> bool {
        self.allowed.is_empty() || self.allowed.iter().any(|k| k == key)
    }
}

fn path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("source-quotas.json")
}

pub fn load(data_dir: &Path) -> BTreeMap<String, Quota> {
    (*crate::cached::json::<BTreeMap<String, Quota>>(&path(data_dir))).clone()
}

pub fn of(data_dir: &Path, app: &str) -> Quota {
    crate::cached::json::<BTreeMap<String, Quota>>(&path(data_dir)).get(app).cloned().unwrap_or_default()
}

pub fn set(data_dir: &Path, app: &str, q: Quota) -> Result<(), String> {
    if q.max_sources > 1000 || !(0.0..=1024.0).contains(&q.max_cores) || q.allowed.len() > 1000 {
        return Err("quota out of range".into());
    }
    let mut all = load(data_dir);
    if q.is_none() {
        all.remove(app);
    } else {
        all.insert(app.to_string(), q);
    }
    strata_core::files::write_json(&path(data_dir), &all, true).map_err(|e| e.to_string())
}

/// Lue depuis moins longtemps : en cours de lecture.
const READING: Duration = Duration::from_secs(30);

static READS: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);

fn reads<R>(f: impl FnOnce(&mut HashMap<(String, String), Instant>) -> R) -> R {
    let mut g = READS.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    m.retain(|_, t| t.elapsed() < READING);
    f(m)
}

/// L'appli lit cette source. Refusé (avec la raison) au-delà de son quota de sources.
pub fn note_read(data_dir: &Path, app: &str, key: &str) -> Result<(), String> {
    let q = of(data_dir, app);
    if !q.allows(key) {
        return Err(format!("the app {app} may not read this source (Core › its page › Sources)"));
    }
    reads(|m| {
        let id = (app.to_string(), key.to_string());
        if q.max_sources > 0 && !m.contains_key(&id) {
            let n = m.keys().filter(|(a, _)| a == app).count() as u32;
            if n >= q.max_sources {
                return Err(format!("the app {app} already reads {n} sources, its most (Core › its page › Sources)"));
            }
        }
        m.insert(id, Instant::now());
        Ok(())
    })
}

/// Qui lit quoi : par source, les applis qui la lisent.
pub fn readers() -> HashMap<String, Vec<String>> {
    reads(|m| {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for (app, key) in m.keys() {
            out.entry(key.clone()).or_default().push(app.clone());
        }
        for v in out.values_mut() {
            v.sort();
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_reads_only_what_its_quota_allows() {
        let d = std::env::temp_dir().join(format!("strata-quota-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(note_read(&d, "qa", "sdi/a/1").is_ok(), "no quota: anything");
        set(&d, "qb", Quota { allowed: vec!["sdi/a/1".into(), "sdi/a/2".into(), "sdi/a/3".into()], max_sources: 2, max_cores: 0.0 }).unwrap();
        assert!(note_read(&d, "qb", "pattern/x").is_err(), "not in its list");
        assert!(note_read(&d, "qb", "sdi/a/1").is_ok());
        assert!(note_read(&d, "qb", "sdi/a/2").is_ok());
        assert!(note_read(&d, "qb", "sdi/a/1").is_ok(), "one it already reads");
        assert!(note_read(&d, "qb", "sdi/a/3").is_err(), "a third one");
        assert_eq!(readers()["sdi/a/1"], vec!["qa".to_string(), "qb".to_string()]);
        set(&d, "qb", Quota::default()).unwrap();
        assert!(load(&d).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
