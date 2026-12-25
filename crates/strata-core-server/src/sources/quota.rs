//! Qui lit quelles sources. Une appli se nomme avec l'en-tête `X-Strata-App` (son
//! `STRATA_APP_ID`) ; le Core retient quelles sources elle lit (elle demande leur état au moins
//! toutes les 20 s). Toutes les applis voient toutes les sources actives : plus de liste par
//! appli (l'ancien `source-quotas.json` est ignoré).
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

/// Lue depuis moins longtemps : en cours de lecture.
const READING: Duration = Duration::from_secs(30);

static READS: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);

fn reads<R>(f: impl FnOnce(&mut HashMap<(String, String), Instant>) -> R) -> R {
    let mut g = READS.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    keep_recent(m, Instant::now());
    f(m)
}

/// Oublie les lectures trop vieilles.
fn keep_recent(m: &mut HashMap<(String, String), Instant>, now: Instant) {
    m.retain(|_, t| now.saturating_duration_since(*t) < READING);
}

/// L'appli lit cette source.
pub fn note_read(app: &str, key: &str) {
    reads(|m| m.insert((app.to_string(), key.to_string()), Instant::now()));
}

/// Qui lit quoi : par source, les applis qui la lisent.
pub fn readers() -> HashMap<String, Vec<String>> {
    reads(readers_in)
}

fn readers_in(m: &mut HashMap<(String, String), Instant>) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for (app, key) in m.keys() {
        out.entry(key.clone()).or_default().push(app.clone());
    }
    for v in out.values_mut() {
        v.sort();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_reads_what() {
        note_read("qa", "sdi/a/1");
        note_read("qb", "sdi/a/1");
        note_read("qb", "pattern/x");
        assert_eq!(readers()["sdi/a/1"], vec!["qa".to_string(), "qb".to_string()]);
        assert_eq!(readers()["pattern/x"], vec!["qb".to_string()]);
    }

    #[test]
    fn an_app_that_stops_reading_is_forgotten() {
        let t0 = Instant::now();
        let mut m = HashMap::from([(("probe".to_string(), "2110in/cam9".to_string()), t0)]);
        keep_recent(&mut m, t0 + Duration::from_secs(20));
        assert_eq!(readers_in(&mut m)["2110in/cam9"], vec!["probe".to_string()]);
        keep_recent(&mut m, t0 + READING);
        assert!(readers_in(&mut m).is_empty());
    }
}
