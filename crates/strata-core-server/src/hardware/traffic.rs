//! Le débit de chaque interface que voit le noyau (Système › Réseau › Interfaces), d'après ses
//! compteurs (`/sys/class/net/<nom>/statistics`). Relevé ici, côté serveur : un relevé gardé d'une
//! lecture à l'autre ; sans relevé récent, deux relevés à un quart de seconde. Les ports tenus par
//! MTL en DPDK n'y sont pas (le noyau ne les voit plus) : leur débit vient de `capacity.rs`.
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// Le débit d'une interface, en bits/s.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Rate {
    pub rx: f64,
    pub tx: f64,
}

struct Sample {
    at: Instant,
    rx: u64,
    tx: u64,
    rate: Option<Rate>,
}

static LAST: LazyLock<Mutex<HashMap<String, Sample>>> = LazyLock::new(Default::default);

/// Plus court : le débit d'avant ; plus long : le relevé est trop vieux pour dire le débit de maintenant.
const MIN: Duration = Duration::from_millis(500);
const MAX: Duration = Duration::from_secs(15);
const WAIT: Duration = Duration::from_millis(250);

/// Le débit entre deux relevés (octets reçus et envoyés), en bits/s ; compteurs remis à zéro : rien.
fn rate_between(before: (u64, u64), now: (u64, u64), dt: Duration) -> Option<Rate> {
    let s = dt.as_secs_f64();
    (s > 0.0 && now.0 >= before.0 && now.1 >= before.1).then(|| Rate { rx: (now.0 - before.0) as f64 * 8.0 / s, tx: (now.1 - before.1) as f64 * 8.0 / s })
}

fn read(name: &str, what: &str) -> Option<u64> {
    std::fs::read_to_string(format!("/sys/class/net/{name}/statistics/{what}")).ok()?.trim().parse().ok()
}

/// Les compteurs de toutes les interfaces (sauf `lo`).
fn counters() -> Vec<(String, u64, u64)> {
    let Ok(dir) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
    let mut out: Vec<_> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "lo" {
                return None;
            }
            Some((read(&name, "rx_bytes")?, read(&name, "tx_bytes")?)).map(|(rx, tx)| (name, rx, tx))
        })
        .collect();
    out.sort();
    out
}

/// Pose les relevés `now` ; rend les interfaces dont le débit n'est pas encore connu.
fn note(now: &[(String, u64, u64)], at: Instant) -> Vec<String> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    last.retain(|k, _| now.iter().any(|(n, _, _)| n == k));
    let mut unknown = Vec::new();
    for (name, rx, tx) in now {
        let fresh = Sample { at, rx: *rx, tx: *tx, rate: None };
        let s = last.entry(name.clone()).or_insert(Sample { at, rx: *rx, tx: *tx, rate: None });
        let dt = at.saturating_duration_since(s.at);
        if dt < MIN && s.at != at {
            if s.rate.is_none() {
                unknown.push(name.clone());
            }
            continue;
        }
        if dt > MAX || s.at == at {
            *s = fresh;
            unknown.push(name.clone());
            continue;
        }
        let rate = rate_between((s.rx, s.tx), (*rx, *tx), dt);
        *s = Sample { rate, ..fresh };
        if rate.is_none() {
            unknown.push(name.clone());
        }
    }
    unknown
}

/// Le débit de chaque interface, en bits/s (bloquant : lit sysfs, attend un quart de seconde
/// quand il n'a pas de relevé récent).
pub fn now() -> BTreeMap<String, Rate> {
    let unknown = note(&counters(), Instant::now());
    if !unknown.is_empty() {
        std::thread::sleep(WAIT);
        // Le second relevé, gardé pour la prochaine lecture.
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let at = Instant::now();
        for (name, rx, tx) in counters().into_iter().filter(|(n, _, _)| unknown.contains(n)) {
            if let Some(s) = last.get_mut(&name) {
                let rate = rate_between((s.rx, s.tx), (rx, tx), at.saturating_duration_since(s.at));
                *s = Sample { at, rx, tx, rate };
            }
        }
    }
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    last.iter().filter_map(|(k, s)| s.rate.map(|r| (k.clone(), r))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_from_two_samples() {
        // 125 000 octets en une seconde : 1 Mb/s.
        let r = rate_between((1000, 0), (126_000, 250_000), Duration::from_secs(1)).unwrap();
        assert_eq!(r, Rate { rx: 1_000_000.0, tx: 2_000_000.0 });
        // En une demi-seconde : le double.
        assert_eq!(rate_between((0, 0), (125_000, 0), Duration::from_millis(500)).unwrap().rx, 2_000_000.0);
        // Compteurs remis à zéro, ou aucun temps passé : rien.
        assert_eq!(rate_between((5000, 0), (10, 0), Duration::from_secs(1)), None);
        assert_eq!(rate_between((0, 0), (10, 0), Duration::ZERO), None);
    }

    #[test]
    fn first_sample_waits_then_keeps_its_rate() {
        let t0 = Instant::now();
        let name = "strata-test-traffic0".to_string();
        assert_eq!(note(&[(name.clone(), 0, 0)], t0), vec![name.clone()]);
        assert!(note(&[(name.clone(), 125_000, 0)], t0 + Duration::from_secs(1)).is_empty());
        let rate = LAST.lock().unwrap().get(&name).and_then(|s| s.rate);
        assert_eq!(rate, Some(Rate { rx: 1_000_000.0, tx: 0.0 }));
        // Trop tôt : le débit d'avant reste.
        assert!(note(&[(name.clone(), 999_999, 0)], t0 + Duration::from_millis(1200)).is_empty());
        // Trop vieux : on repart.
        assert_eq!(note(&[(name.clone(), 1_000_000, 0)], t0 + Duration::from_secs(60)), vec![name.clone()]);
    }
}
