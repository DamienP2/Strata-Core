//! Un cœur à lui pour chaque fil d'envoi de MTL.
//!
//! En cadencement logiciel (Noyau, AF_XDP), un fil de MTL envoie les paquets un à un, à l'heure.
//! MTL l'épingle sur un cœur, mais les autres programmes y tournaient aussi : coupé des centaines de
//! fois par seconde, il commençait des trames de 0,3 à 4 ms en retard, et le récepteur (un mélangeur)
//! répétait une image puis en sautait une. Tout ce que le Core fait tourner (ses fils, les plugins,
//! leurs ffmpeg) laisse maintenant ces cœurs libres. Pas de temps réel : ce fil occupe son cœur en
//! continu, il en priverait le noyau.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Entre deux revues : les fils et les programmes nés entre-temps ont la place de leur parent.
const EVERY: Duration = Duration::from_secs(3);
/// Un cœur est rendu quand son fil ne fait plus rien depuis ce temps.
const KEEP: Duration = Duration::from_secs(30);
/// La part de son cœur à partir de laquelle un fil de MTL compte.
const BUSY: f64 = 0.03;

type Mask = Vec<usize>;

fn mask_of(tid: i32) -> Option<Mask> {
    // SAFETY : `set` est rempli par l'appel, sur sa taille.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        (libc::sched_getaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &mut set) == 0)
            .then(|| (0..libc::CPU_SETSIZE as usize).filter(|c| libc::CPU_ISSET(*c, &set)).collect())
    }
}

fn set_mask(tid: i32, cpus: &[usize]) -> bool {
    // SAFETY : `set` est initialisé, sur sa taille ; les cœurs viennent de `mask_of`.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        cpus.iter().for_each(|c| libc::CPU_SET(*c, &mut set));
        libc::sched_setaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    }
}

/// Les cœurs du Core au départ : à lire avant d'ouvrir MTL, qui épingle le fil qui l'ouvre.
pub fn all() -> &'static [usize] {
    static ALL: OnceLock<Mask> = OnceLock::new();
    ALL.get_or_init(|| mask_of(0).unwrap_or_default())
}

/// Les cœurs à réserver : ceux des fils les plus occupés, un tiers des cœurs au plus, aucun sous
/// quatre cœurs (le reste du Core y manquerait de place).
fn reserve(mut busy: Vec<(usize, f64)>, cores: usize) -> Mask {
    let most = if cores < 4 { 0 } else { cores / 3 };
    busy.retain(|b| b.1 >= BUSY);
    busy.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut out: Mask = Vec::new();
    for (c, _) in busy {
        if out.len() < most && !out.contains(&c) {
            out.push(c);
        }
    }
    out.sort_unstable();
    out
}

fn numbers(dir: &str) -> Vec<i32> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

/// Le Core et tout ce qu'il a lancé.
fn family(parents: &[(i32, i32)], root: i32) -> Vec<i32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(parents.iter().filter(|(_, pp)| *pp == p).map(|(c, _)| *c).filter(|c| *c != root));
        i += 1;
    }
    out
}

fn parents() -> Vec<(i32, i32)> {
    let ppid = |pid: i32| {
        let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        s.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
    };
    numbers("/proc").into_iter().filter_map(|p| Some((p, ppid(p)?))).collect()
}

/// Les fils de MTL en route : leur cœur (épinglé), et leur temps de processeur (ns).
fn senders() -> Vec<(i32, usize, u64)> {
    numbers("/proc/self/task")
        .into_iter()
        .filter_map(|t| {
            let name = std::fs::read_to_string(format!("/proc/self/task/{t}/comm")).ok()?;
            if !name.starts_with("mtl_sch_") {
                return None;
            }
            let ran = std::fs::read_to_string(format!("/proc/self/task/{t}/schedstat")).ok()?;
            match mask_of(t)?[..] {
                [cpu] => Some((t, cpu, ran.split_whitespace().next()?.parse().ok()?)),
                _ => None,
            }
        })
        .collect()
}

/// Donne `to` aux fils de la famille qui avaient l'une des places `from` : un fil épinglé ailleurs
/// (MTL, un cœur choisi) garde la sienne.
fn share(from: &[&[usize]], to: &[usize]) {
    for pid in family(&parents(), std::process::id() as i32) {
        for t in numbers(&format!("/proc/{pid}/task")) {
            if mask_of(t).is_some_and(|m| m != to && from.contains(&&m[..])) {
                set_mask(t, to);
            }
        }
    }
}

/// Réserve leurs cœurs aux fils de MTL, tant que le Core tourne (un seul fil de garde).
/// `STRATA_SHARED_CORES=1` : tous les cœurs à tout le monde, comme avant.
pub fn keep() {
    static ON: AtomicBool = AtomicBool::new(false);
    let all = all();
    if all.len() < 4 || std::env::var("STRATA_SHARED_CORES").is_ok_and(|v| v.trim() == "1") || ON.swap(true, Ordering::Relaxed) {
        return;
    }
    let guard = move || {
        let mut ran: HashMap<i32, (u64, Instant)> = HashMap::new();
        // Le dernier instant où le fil de ce cœur travaillait, et sa part alors.
        let mut worked: HashMap<usize, (Instant, f64)> = HashMap::new();
        let (mut held, mut rest) = (Vec::new(), all.to_vec());
        loop {
            std::thread::sleep(EVERY);
            let now = Instant::now();
            let list = senders();
            for (t, cpu, ns) in &list {
                if let Some((was, at)) = ran.insert(*t, (*ns, now)) {
                    let part = ns.saturating_sub(was) as f64 / now.duration_since(at).as_nanos().max(1) as f64;
                    if part >= BUSY {
                        worked.insert(*cpu, (now, part));
                    }
                }
            }
            ran.retain(|t, _| list.iter().any(|l| l.0 == *t));
            worked.retain(|c, w| now.duration_since(w.0) < KEEP && list.iter().any(|l| l.1 == *c));
            let want = reserve(worked.iter().filter(|(c, _)| all.contains(c)).map(|(c, w)| (*c, w.1)).collect(), all.len());
            let before = rest.clone();
            if want != held {
                rest = all.iter().copied().filter(|c| !want.contains(c)).collect();
                tracing::info!("cœurs réservés à l'envoi ST 2110 : {want:?}, le reste sur {rest:?}");
                held = want;
            }
            if !held.is_empty() || before != rest {
                share(&[all, &before], &rest);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("cores".into()).spawn(guard) {
        tracing::warn!("cœurs de l'envoi ST 2110 pas réservés : {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_senders_get_a_core_and_the_rest_keeps_most() {
        assert_eq!(reserve(vec![(1, 0.957), (2, 0.274), (3, 0.001)], 10), [1, 2]);
        // Un tiers au plus, les plus occupés d'abord.
        assert_eq!(reserve(vec![(1, 0.1), (2, 0.9), (3, 0.5)], 6), [2, 3]);
        assert_eq!(reserve(vec![(1, 0.9), (2, 0.9)], 4), [1]);
        assert!(reserve(vec![(1, 0.9)], 3).is_empty());
        assert_eq!(reserve(vec![(1, 0.9), (1, 0.2)], 10), [1]);
    }

    #[test]
    fn the_family_is_the_core_and_all_it_started() {
        let p = [(1, 0), (10, 1), (20, 10), (21, 10), (30, 20), (40, 1)];
        let mut f = family(&p, 10);
        f.sort_unstable();
        assert_eq!(f, [10, 20, 21, 30]);
    }
}
