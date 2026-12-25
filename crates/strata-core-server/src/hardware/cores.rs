//! Un cœur à lui pour chaque fil d'envoi de MTL.
//!
//! En cadencement logiciel (Noyau, AF_XDP), un fil de MTL envoie les paquets un à un, à l'heure.
//! MTL l'épingle sur un cœur, mais les autres programmes y tournaient aussi : coupé des centaines de
//! fois par seconde, il commençait des trames de 0,3 à 4 ms en retard, et le récepteur (un mélangeur)
//! répétait une image puis en sautait une. Tout ce que le Core fait tourner (ses fils, les plugins,
//! leurs ffmpeg) laisse maintenant ces cœurs libres, et les interruptions du matériel aussi : le
//! trafic de la carte de gestion, traité sur le cœur d'un envoi, le coupait jusqu'à 4 ms quand une
//! page montrait beaucoup d'images. De même les programmes du système et les tâches de fond du
//! noyau. Pas de temps réel : ce fil occupe son cœur en continu, il en priverait le noyau.
//!
//! Tant qu'une vidéo part, ce fil ne dort plus : dans une machine virtuelle, un cœur au repos est
//! réveillé quand l'hôte le veut bien, jusqu'à 3 ms trop tard, et la trame partait d'autant après.
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Entre deux revues : les fils et les programmes nés entre-temps ont la place de leur parent.
const EVERY: Duration = Duration::from_secs(3);
/// Entre deux revues des interruptions du matériel.
const IRQS: Duration = Duration::from_secs(60);
/// Un cœur est rendu quand son fil ne fait plus rien depuis ce temps.
const KEEP: Duration = Duration::from_secs(30);
/// La part de son cœur à partir de laquelle un fil de MTL compte.
const BUSY: f64 = 0.03;
/// Et celle à partir de laquelle il porte une vidéo envoyée : il ne dort plus.
const CARRIES: f64 = 0.5;

/// Les vidéos ST 2110 en cours d'envoi.
static SENDING: AtomicUsize = AtomicUsize::new(0);

/// Les fils de MTL qui les portent (leur numéro), un par vidéo : ceux qu'on connaît.
static CARRIERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Une vidéo part, tant qu'on le garde ; et le fil de MTL qui la porte, quand il le dit.
pub struct Sending(Option<usize>);

impl Sending {
    pub fn begin() -> Sending {
        SENDING.fetch_add(1, Ordering::Relaxed);
        Sending(None)
    }

    pub fn on(&mut self, thread: Option<usize>) {
        if thread != self.0 {
            let mut c = CARRIERS.lock().unwrap_or_else(|e| e.into_inner());
            forget(&mut c, self.0);
            c.extend(thread);
            self.0 = thread;
        }
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        forget(&mut CARRIERS.lock().unwrap_or_else(|e| e.into_inner()), self.0);
        SENDING.fetch_sub(1, Ordering::Relaxed);
    }
}

fn forget(carriers: &mut Vec<usize>, thread: Option<usize>) {
    if let Some(i) = carriers.iter().position(|c| Some(*c) == thread) {
        carriers.swap_remove(i);
    }
}

/// Ce fil porte-t-il une vidéo ? None : on ne sait pas de toutes les vidéos qui les porte.
fn carries(idx: usize, sending: usize, carriers: &[usize]) -> Option<bool> {
    if carriers.contains(&idx) {
        Some(true)
    } else {
        (carriers.len() >= sending).then_some(false)
    }
}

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

/// Les fils de MTL en route : leur cœur (épinglé), leur temps de processeur (ns), leur numéro.
fn senders() -> Vec<(i32, usize, u64, usize)> {
    numbers("/proc/self/task")
        .into_iter()
        .filter_map(|t| {
            let name = std::fs::read_to_string(format!("/proc/self/task/{t}/comm")).ok()?;
            let idx = name.trim().strip_prefix("mtl_sch_")?.parse().ok()?;
            let ran = std::fs::read_to_string(format!("/proc/self/task/{t}/schedstat")).ok()?;
            match mask_of(t)?[..] {
                [cpu] => Some((t, cpu, ran.split_whitespace().next()?.parse().ok()?, idx)),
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

/// Une liste de cœurs du noyau : `0,3-9`.
fn parse_list(s: &str) -> Mask {
    s.trim()
        .split(',')
        .filter_map(|r| {
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            Some(a.parse::<usize>().ok()?..=b.parse::<usize>().ok()?)
        })
        .flatten()
        .collect()
}

fn list(cpus: &[usize]) -> String {
    cpus.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",")
}

/// Les interruptions du matériel qui peuvent tomber sur ces cœurs, avec tous leurs cœurs.
fn irqs_on(root: &Path, cores: &[usize]) -> Vec<(u32, Mask)> {
    let dir = root.join("proc/irq");
    let mut out: Vec<(u32, Mask)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|n| Some((n, parse_list(&std::fs::read_to_string(dir.join(format!("{n}/smp_affinity_list"))).ok()?))))
        .filter(|(_, m)| m.iter().any(|c| cores.contains(c)))
        .collect();
    out.sort();
    out
}

/// En root : écarte de ces cœurs les interruptions du matériel ; rend celles que le noyau garde
/// en place. Un tiers des cœurs au plus, comme [`reserve`].
pub fn irqs_aside(root: &Path, cores: &[usize]) -> Vec<u32> {
    let online = parse_list(&std::fs::read_to_string(root.join("sys/devices/system/cpu/online")).unwrap_or_default());
    if online.len() < 4 || cores.len() > online.len() / 3 {
        return Vec::new();
    }
    let rest: Mask = online.into_iter().filter(|c| !cores.contains(c)).collect();
    let mut kept = Vec::new();
    for (n, mask) in irqs_on(root, cores) {
        let left: Mask = mask.into_iter().filter(|c| rest.contains(c)).collect();
        let to = if left.is_empty() { &rest } else { &left };
        if std::fs::write(root.join(format!("proc/irq/{n}/smp_affinity_list")), list(to)).is_err() {
            kept.push(n);
        }
    }
    kept
}

/// Un programme du système (pas un fil du noyau), hors `systemd` : ce qu'il lance ensuite, le Core
/// compris, hériterait de sa place.
fn is_program(root: &Path, pid: i32) -> bool {
    const PF_KTHREAD: u64 = 0x0020_0000;
    let flags = || {
        let s = std::fs::read_to_string(root.join(format!("proc/{pid}/stat"))).ok()?;
        s.rsplit_once(')')?.1.split_whitespace().nth(6)?.parse::<u64>().ok()
    };
    pid > 1 && flags().is_some_and(|f| f & PF_KTHREAD == 0)
}

/// Sa place est « partout » : au moins les deux tiers des cœurs. Une plus petite a été choisie.
fn anywhere(mask: &[usize], all: &[usize]) -> bool {
    mask.len() >= all.len() - all.len() / 3
}

/// Écarte des cœurs `held` les programmes du système (tout sauf `ours`), et rend tous les cœurs à
/// ceux qui avaient la place `before` quand plus rien n'est réservé. Le Core en a le droit
/// (`CAP_SYS_NICE`) ; sans lui, rien ne bouge.
fn others(ours: &[i32], all: &[usize], held: &[usize], before: &[usize], rest: &[usize]) {
    for p in numbers("/proc").into_iter().filter(|p| !ours.contains(p) && is_program(Path::new("/"), *p)) {
        for t in numbers(&format!("/proc/{p}/task")) {
            let back = held.is_empty() && before != rest;
            if mask_of(t).is_some_and(|m| if back { m == before } else { anywhere(&m, all) && m.iter().any(|c| held.contains(c)) }) {
                set_mask(t, rest);
            }
        }
    }
}

/// Où vont les tâches de fond du noyau : un masque en hexadécimal, par groupes de 32 cœurs.
const BACKGROUND: &str = "sys/devices/virtual/workqueue/cpumask";

fn hex(cpus: &[usize]) -> String {
    let words = cpus.iter().max().map_or(1, |m| m / 32 + 1);
    let word = |w: usize| cpus.iter().filter(|c| **c / 32 == w).fold(0u32, |v, c| v | 1 << (c % 32));
    (0..words).rev().map(|w| format!("{:08x}", word(w))).collect::<Vec<_>>().join(",")
}

fn parse_hex(s: &str) -> Mask {
    let words = s.trim().split(',').rev().map(|w| u32::from_str_radix(w, 16).unwrap_or(0));
    words.enumerate().flat_map(|(w, v)| (0..32).filter(move |b| v >> b & 1 == 1).map(move |b| w * 32 + b)).collect()
}

/// Les tâches de fond du noyau vont sur l'un de ces cœurs.
fn background_on(root: &Path, cores: &[usize]) -> bool {
    std::fs::read_to_string(root.join(BACKGROUND)).is_ok_and(|s| parse_hex(&s).iter().any(|c| cores.contains(c)))
}

/// En root : écarte de ces cœurs les tâches de fond du noyau, avec la même limite que
/// [`irqs_aside`].
pub fn background_aside(root: &Path, cores: &[usize]) {
    let online = parse_list(&std::fs::read_to_string(root.join("sys/devices/system/cpu/online")).unwrap_or_default());
    if cores.is_empty() || online.len() < 4 || cores.len() > online.len() / 3 {
        return;
    }
    if background_on(root, cores) {
        let rest: Mask = online.into_iter().filter(|c| !cores.contains(c)).collect();
        let _ = std::fs::write(root.join(BACKGROUND), hex(&rest));
    }
}

/// Réserve leurs cœurs aux fils de MTL, tant que le Core tourne (un seul fil de garde).
/// `STRATA_SHARED_CORES=1` : tous les cœurs à tout le monde, comme avant.
pub fn keep(mtl: Weak<strata_mtl::Mtl>) {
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
        // La prochaine revue des interruptions, et l'attente entre deux demandes.
        let (mut irqs_at, mut wait) = (Instant::now(), IRQS);
        // Les fils de MTL qui ne dorment plus : leur numéro chez MTL, et celui du système.
        let mut awake: HashMap<usize, i32> = HashMap::new();
        loop {
            std::thread::sleep(EVERY);
            let now = Instant::now();
            let list = senders();
            let carriers = CARRIERS.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let sending = SENDING.load(Ordering::Relaxed);
            for (t, cpu, ns, idx) in &list {
                let known = carries(*idx, sending, &carriers);
                // Plus d'envoi sur ce fil, ou MTL l'a relancé : il garde le réglage d'avant, à lui rendre.
                // Un fil arrêté attend d'être relancé : MTL ne le règle pas entre les deux.
                let woken = awake.get(idx).is_some_and(|was| known == Some(false) || was != t);
                if woken && mtl.upgrade().is_some_and(|m| m.sch_sleep(*idx, true)) {
                    awake.remove(idx);
                }
                if let Some((was, at)) = ran.insert(*t, (*ns, now)) {
                    let part = ns.saturating_sub(was) as f64 / now.duration_since(at).as_nanos().max(1) as f64;
                    if part >= BUSY {
                        worked.insert(*cpu, (now, part));
                    }
                    let sends = known.unwrap_or(part >= CARRIES) && held.contains(cpu) && !awake.contains_key(idx);
                    if sends && mtl.upgrade().is_some_and(|m| m.sch_sleep(*idx, false)) {
                        awake.insert(*idx, *t);
                        tracing::info!("envoi ST 2110 : le fil {idx} de MTL (cœur {cpu}) ne dort plus");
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
                others(&family(&parents(), std::process::id() as i32), all, &held, &before, &rest);
            }
            // Une carte qui se règle peut remettre les siennes n'importe où : revues de temps en temps.
            if !held.is_empty() && now >= irqs_at {
                let there = |kept: &[u32]| {
                    irqs_on(Path::new("/"), &held).into_iter().filter(|i| !kept.contains(&i.0)).count() + usize::from(background_on(Path::new("/"), &held))
                };
                let found = there(&super::media::irqs_kept());
                if found > 0 {
                    let done = super::media::free_cores(&held);
                    let left = there(&super::media::irqs_kept());
                    wait = if done && left == 0 { IRQS } else { (wait * 2).min(Duration::from_secs(1800)) };
                    if done {
                        tracing::info!("interruptions et tâches de fond du noyau écartées des cœurs {held:?} : {} sur {found}", found.saturating_sub(left));
                    }
                }
                irqs_at = Instant::now() + wait;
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
    fn a_thread_sleeps_again_once_its_last_video_stops() {
        assert_eq!(carries(1, 0, &[]), Some(false));
        assert_eq!(carries(1, 2, &[1, 2]), Some(true));
        assert_eq!(carries(3, 2, &[1, 2]), Some(false));
        // Une vidéo dont on ne connaît pas le fil : c'est peut-être celui-ci.
        assert_eq!(carries(3, 2, &[1]), None);
        // Deux vidéos sur le même fil : il reste éveillé pour la seconde.
        let mut c = vec![1, 1];
        forget(&mut c, Some(1));
        assert_eq!(carries(1, 1, &c), Some(true));
        forget(&mut c, None);
        assert_eq!(c, [1]);
    }

    #[test]
    fn hardware_interrupts_leave_the_reserved_cores() {
        let root = std::env::temp_dir().join(format!("strata-irqs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |p: &str, v: &str| {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, v).unwrap();
        };
        let irq = |n: u32| format!("proc/irq/{n}/smp_affinity_list");
        put("sys/devices/system/cpu/online", "0-9\n");
        put(&irq(44), "0-9\n");
        put(&irq(50), "1\n");
        put(&irq(53), "5\n");
        put("proc/irq/default_smp_affinity", "3ff\n");
        assert!(irqs_aside(&root, &[1, 2]).is_empty());
        let now = |n: u32| std::fs::read_to_string(root.join(irq(n))).unwrap();
        assert_eq!(now(44), "0,3,4,5,6,7,8,9");
        assert_eq!(now(50), "0,3,4,5,6,7,8,9");
        assert_eq!(now(53), "5\n");
        assert!(irqs_on(&root, &[1, 2]).is_empty());
        // Trop de cœurs demandés : rien ne bouge.
        irqs_aside(&root, &[0, 3, 4, 5]);
        assert_eq!(now(53), "5\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_background_of_the_kernel_leaves_the_reserved_cores() {
        assert_eq!(hex(&[0, 3, 4, 5, 6, 7, 8, 9]), "000003f9");
        assert_eq!(hex(&[0, 33]), "00000002,00000001");
        assert_eq!(parse_hex("00000002,00000001\n"), [0, 33]);
        assert_eq!(parse_hex("3ff"), (0..10).collect::<Vec<_>>());
        let root = std::env::temp_dir().join(format!("strata-background-{}", std::process::id()));
        let put = |p: &str, v: &str| {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, v).unwrap();
        };
        put("sys/devices/system/cpu/online", "0-9\n");
        put(BACKGROUND, "3ff\n");
        assert!(background_on(&root, &[1, 2]));
        // Trop de cœurs demandés, ou aucun : rien ne bouge.
        background_aside(&root, &[1, 2, 3, 4]);
        background_aside(&root, &[]);
        assert!(background_on(&root, &[1, 2]));
        background_aside(&root, &[1, 2]);
        assert!(!background_on(&root, &[1, 2]) && background_on(&root, &[0]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_program_goes_anywhere_from_two_thirds_of_the_cores() {
        let all: Mask = (0..10).collect();
        assert!(anywhere(&all, &all) && anywhere(&all[3..], &all));
        assert!(!anywhere(&all[4..], &all) && !anywhere(&[1], &all));
    }

    #[test]
    fn systemd_and_the_kernel_keep_their_place() {
        let root = Path::new("/");
        assert!(!is_program(root, 1));
        assert!(is_program(root, std::process::id() as i32));
        if std::fs::read_to_string("/proc/2/comm").is_ok_and(|c| c.trim() == "kthreadd") {
            assert!(!is_program(root, 2));
        }
    }

    #[test]
    fn the_family_is_the_core_and_all_it_started() {
        let p = [(1, 0), (10, 1), (20, 10), (21, 10), (30, 20), (40, 1)];
        let mut f = family(&p, 10);
        f.sort_unstable();
        assert_eq!(f, [10, 20, 21, 30]);
    }
}
