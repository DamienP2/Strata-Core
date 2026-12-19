//! Le temps réel des fils de cadence : priorité `SCHED_FIFO`, sommeils à échéance absolue,
//! mémoire verrouillée.
//!
//! Un fil qui doit se réveiller à chaque image (sortie et entrée SDI, envoi et réception NDI,
//! mire) passe en `SCHED_FIFO` : il n'attend plus son tour derrière les encodages et les rendus.
//! Le service du Core en a le droit (`CAP_SYS_NICE`, `LimitRTPRIO`) ; sans lui (un lancement à la
//! main, un conteneur), le fil garde la priorité haute des fils média et le dit une fois : rien
//! d'autre ne change.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// La priorité des fils qui servent une carte à chaque image (sortie et entrée SDI) : celle des
/// envois ST 2110.
pub const CARD_PRIORITY: i32 = 10;
/// Celle des fils de cadence sans carte (envoi et réception NDI, mires) : sous les cartes,
/// au-dessus des fils de cadence des plugins (`STRATA_RT_PRIORITY`, 5).
pub const PACED_PRIORITY: i32 = 8;
/// Celle du témoin de la machine (`fluidity::Machine`) : au-dessus de tout, il ne tourne qu'une
/// microseconde toutes les 10 ms.
pub const WITNESS_PRIORITY: i32 = 12;

/// Passe le fil appelant en `SCHED_FIFO` à cette priorité ; faux si ce n'est pas permis (rien n'a
/// changé). Les fils qu'il crée ensuite n'en héritent pas (`SCHED_RESET_ON_FORK`) : ceux qu'une
/// bibliothèque lance derrière lui (la compression de NDI) ne passent pas en temps réel.
pub fn realtime_quiet(priority: i32) -> bool {
    if std::env::var("STRATA_NO_REALTIME").is_ok_and(|v| !v.is_empty() && v != "0") {
        return false;
    }
    let p = libc::sched_param { sched_priority: priority };
    // SAFETY : appel système sur le fil appelant (0 : lui-même), argument initialisé.
    unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &p) == 0 }
}

/// Passe le fil appelant en temps réel ; sans le droit : la priorité des fils média (nice −10),
/// dit une fois dans le journal. Rend vrai si le fil est en temps réel.
pub fn realtime(priority: i32) -> bool {
    static SAID: AtomicBool = AtomicBool::new(false);
    if realtime_quiet(priority) {
        return true;
    }
    super::st2110io::set_thread_nice(super::st2110io::MEDIA_NICE);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "fils média : priorité temps réel non permise (CAP_SYS_NICE et LimitRTPRIO absents, ou STRATA_NO_REALTIME réglé) ; nice {}",
            super::st2110io::MEDIA_NICE
        );
    }
    false
}

/// Le fil de cadence d'une mire, d'une réception ou d'un envoi NDI : il calcule chaque image
/// (peinture, conversion, compression), trop pour le temps réel. En `SCHED_FIFO`, il prenait le
/// processeur aux fils de MTL, qui ne le sont pas : en cadencement logiciel (une VM), MTL
/// recevait les trames ST 2110 trop tard et les jetait. Priorité des fils média (nice −10) ;
/// `STRATA_PACED_REALTIME=1` le remet en temps réel. Rend vrai s'il est en temps réel.
pub fn paced() -> bool {
    if std::env::var("STRATA_PACED_REALTIME").is_ok_and(|v| v.trim() == "1") {
        return realtime(PACED_PRIORITY);
    }
    super::st2110io::set_thread_nice(super::st2110io::MEDIA_NICE);
    false
}

/// L'horloge monotone du système, en ns (celle des échéances de [`sleep_until_ns`]).
pub fn mono_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY : `ts` est rempli par clock_gettime.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// Dort jusqu'à l'instant `deadline` de l'horloge monotone ([`mono_ns`]) : une échéance absolue
/// (`clock_nanosleep(TIMER_ABSTIME)`), pas une durée : un fil suspendu entre le calcul de
/// l'attente et le sommeil ne dort pas plus longtemps pour autant. Déjà passée : rend la main.
pub fn sleep_until_ns(deadline: u64) {
    let ts = libc::timespec { tv_sec: (deadline / 1_000_000_000) as libc::time_t, tv_nsec: (deadline % 1_000_000_000) as libc::c_long };
    // SAFETY : `ts` est initialisé ; repris après un signal (EINTR) jusqu'à l'échéance.
    unsafe { while libc::clock_nanosleep(libc::CLOCK_MONOTONIC, libc::TIMER_ABSTIME, &ts, std::ptr::null_mut()) == libc::EINTR {} }
}

/// Dort jusqu'à `t`, à échéance absolue.
pub fn sleep_until(t: Instant) {
    let left = t.saturating_duration_since(Instant::now());
    if !left.is_zero() {
        sleep_until_ns(mono_ns() + left.as_nanos() as u64);
    }
}

/// Dort `d` à partir de maintenant, à échéance absolue.
pub fn sleep(d: Duration) {
    sleep_until_ns(mono_ns() + d.as_nanos() as u64);
}

static LOCKED: AtomicBool = AtomicBool::new(false);

/// La mémoire du Core est verrouillée.
pub fn memory_locked() -> bool {
    LOCKED.load(Ordering::Relaxed)
}

/// Verrouille la mémoire du Core (`mlockall`) : une page déjà utilisée par un fil de cadence ne
/// part plus sur le disque d'échange, et n'en revient donc pas au milieu d'une image. Seulement
/// les pages touchées (`MCL_ONFAULT` : les piles des fils ne sont pas réservées d'avance), et
/// seulement quand la limite de mémoire verrouillée est levée (`LimitMEMLOCK=infinity` du
/// service) : avec une limite, une allocation au-delà échouerait. Les programmes lancés par le
/// Core (plugins, ffmpeg) ne sont pas concernés. `STRATA_NO_MLOCK=1` l'évite. Dit une fois.
pub fn lock_memory() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    if std::env::var("STRATA_NO_MLOCK").is_ok_and(|v| !v.is_empty() && v != "0") {
        return;
    }
    let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY : `lim` est rempli par getrlimit.
    let unlimited = unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut lim) } == 0 && lim.rlim_cur == libc::RLIM_INFINITY;
    if !unlimited {
        tracing::info!("mémoire non verrouillée : la limite de mémoire verrouillée est réglée (LimitMEMLOCK=infinity dans le service la lève)");
        return;
    }
    // SAFETY : appel système sans argument à tenir.
    if unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT) } == 0 {
        LOCKED.store(true, Ordering::Relaxed);
        tracing::info!("mémoire verrouillée (mlockall, on fault) : les fils média n'attendent plus de pages en swap");
    } else {
        tracing::info!("mémoire non verrouillée : {}", std::io::Error::last_os_error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absolute_sleep_ends_at_its_deadline() {
        let start = mono_ns();
        sleep_until_ns(start + 20_000_000);
        let late = mono_ns() - (start + 20_000_000);
        assert!(late < 500_000_000, "woke {late} ns late");
        // Une échéance passée : tout de suite.
        let t = Instant::now();
        sleep_until_ns(start);
        sleep_until(Instant::now() - Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_millis(50));
        let t = Instant::now();
        sleep(Duration::from_millis(10));
        assert!(t.elapsed() >= Duration::from_millis(10));
    }
}
