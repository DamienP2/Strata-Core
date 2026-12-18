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
/// changé).
pub fn realtime_quiet(priority: i32) -> bool {
    if std::env::var("STRATA_NO_REALTIME").is_ok_and(|v| !v.is_empty() && v != "0") {
        return false;
    }
    let p = libc::sched_param { sched_priority: priority };
    // SAFETY : appel système sur le fil appelant, argument initialisé.
    unsafe { libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &p) == 0 }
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
            "media threads: real-time priority not permitted (CAP_SYS_NICE and LimitRTPRIO missing, or STRATA_NO_REALTIME set); running at nice {}",
            super::st2110io::MEDIA_NICE
        );
    }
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
