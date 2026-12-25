//! Les fils de l'image et du son : leur priorité et leurs cœurs.
use super::*;

/// La priorité des fils qui tiennent les flux (ceux de MTL, nés de celui qui l'ouvre, et le fil de
/// chaque flux) : avant les encodages, qui peuvent attendre, quand le processeur manque (une image
/// lue en retard est une image perdue). Le service du Core a le droit de la monter
/// (CAP_SYS_NICE) ; sans lui, rien ne change.
pub(crate) const MEDIA_NICE: i32 = -10;

/// Change la priorité du fil appelant ; rend l'ancienne.
pub(crate) fn set_thread_nice(nice: i32) -> i32 {
    // SAFETY: plain syscalls on the calling thread.
    unsafe {
        let tid = libc::gettid() as libc::id_t;
        let before = libc::getpriority(libc::PRIO_PROCESS, tid);
        libc::setpriority(libc::PRIO_PROCESS, tid, nice);
        before
    }
}

/// La priorité temps réel (SCHED_FIFO) des fils qui envoient image et son : ils dorment jusqu'à
/// l'instant de remettre chaque image à MTL, et doivent se réveiller à l'heure même quand le
/// processeur est pris.
pub(super) const SENDER_PRIORITY: i32 = 10;

/// Les cœurs donnés à MTL (`STRATA_MTL_LCORES`, sinon une moitié des cœurs isolés du noyau) et
/// ceux où tournent les fils d'envoi (les autres cœurs isolés). Sans cœur isolé : MTL choisit, les
/// fils ne sont pas épinglés.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Cpus {
    pub(super) mtl: Option<String>,
    pub(super) senders: Vec<usize>,
}

/// « 2-3,6 » → [2, 3, 6].
pub(super) fn parse_cpu_list(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in s.trim().split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                    out.extend(a..=b.min(a + 1024));
                }
            }
            None => out.extend(part.parse::<usize>().ok()),
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub(super) fn cpu_plan(isolated: &[usize], forced: Option<&str>) -> Cpus {
    let list = |v: &[usize]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",");
    if let Some(f) = forced.map(parse_cpu_list).filter(|f| !f.is_empty()) {
        return Cpus { mtl: Some(list(&f)), senders: isolated.iter().copied().filter(|c| !f.contains(c)).collect() };
    }
    match isolated.len() {
        0 => Cpus::default(),
        1 => Cpus { mtl: Some(list(isolated)), senders: Vec::new() },
        n => {
            let (m, rest) = isolated.split_at(n.div_ceil(2));
            Cpus { mtl: Some(list(m)), senders: rest.to_vec() }
        }
    }
}

pub(super) fn cpus() -> Cpus {
    let isolated = std::fs::read_to_string("/sys/devices/system/cpu/isolated").map(|s| parse_cpu_list(&s)).unwrap_or_default();
    cpu_plan(&isolated, std::env::var("STRATA_MTL_LCORES").ok().as_deref())
}

/// Le fil appelant en temps réel (SCHED_FIFO), épinglé sur `cpus` s'il y en a ; sans le droit
/// (CAP_SYS_NICE) : la priorité des fils média, dit une fois.
pub(super) fn set_sender_thread(cpus: &[usize]) {
    static SAID: AtomicBool = AtomicBool::new(false);
    // SAFETY: plain syscalls on the calling thread, with initialised arguments.
    let ok = unsafe {
        if !cpus.is_empty() {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            for c in cpus.iter().filter(|c| **c < libc::CPU_SETSIZE as usize) {
                libc::CPU_SET(*c, &mut set);
            }
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
        }
        let p = libc::sched_param { sched_priority: SENDER_PRIORITY };
        libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &p) == 0
    };
    if !ok {
        set_thread_nice(MEDIA_NICE);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!("senders ST 2110 : priorité temps réel non permise, nice {MEDIA_NICE}");
        }
    }
}
