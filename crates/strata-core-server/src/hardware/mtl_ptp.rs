//! Le PTP intégré de MTL : en DPDK, le noyau ne voit plus les ports média, ptp4l ne peut pas y
//! tourner. Quand le port PTP est un port média, MTL tient le PTP lui-même (`MTL_FLAG_PTP_ENABLE`)
//! et l'horloge de la carte (TAI), qui cadence les flux. Ses mesures (écart au grandmaster) font
//! l'état PTP de la page, et l'heure du serveur : le Core donne à chrony (mémoire partagée 2,
//! comme phc2sys) l'heure de la carte moins le décalage UTC, une fois le PTP calé. Pas le PHC2SYS
//! de MTL : il recopie l'horloge de la carte telle quelle, l'heure du système serait en TAI.
//! En Noyau ou AF_XDP, rien de tout ça : ptp4l et phc2sys, comme avant.
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime};

use strata_mtl::{Mtl, PtpState};

use super::sync::PtpStatus;
use super::{HardwareConfig, MediaIo};

/// Le PTP est tenu par MTL : DPDK, et le port PTP est l'un des ports média (pas une VF : SR-IOV,
/// le PTP vient alors de l'hôte).
pub fn by_mtl(cfg: &HardwareConfig) -> bool {
    by_mtl_with(cfg, super::media::is_vf)
}

fn by_mtl_with(cfg: &HardwareConfig, is_vf: impl Fn(&str) -> bool) -> bool {
    let n = &cfg.network;
    let ptp = n.ptp.trim();
    n.media_io == MediaIo::Dpdk && !ptp.is_empty() && (ptp == n.media1.trim() || ptp == n.media2.trim()) && !is_vf(ptp)
}

/// MTL ouvert avec son PTP (lâché à sa fermeture).
static OPEN: Mutex<Option<Weak<Mtl>>> = Mutex::new(None);
/// Les réglages veulent le PTP de MTL (l'état de la page vient de lui).
static WANTED: AtomicBool = AtomicBool::new(false);
/// Le PTP tient l'heure du serveur (source PTP) : ses mesures vont à chrony.
static FEED: AtomicBool = AtomicBool::new(false);
/// TAI − UTC d'après les réglages, quand le grandmaster n'en annonce pas.
static TAI_OFFSET: AtomicI32 = AtomicI32::new(37);
/// Le fil qui les donne à chrony est lancé.
static FEEDER: AtomicBool = AtomicBool::new(false);

fn open_mtl() -> Option<Arc<Mtl>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(Weak::upgrade)
}

/// MTL vient de s'ouvrir avec son PTP.
pub fn attach(mtl: &Arc<Mtl>) {
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(mtl));
    if !FEEDER.swap(true, Ordering::Relaxed) {
        let _ = std::thread::Builder::new().name("mtl-ptp".into()).spawn(feeder);
    }
}

/// D'après les réglages enregistrés : le PTP est-il celui de MTL, tient-il l'heure du serveur ?
pub fn configure(cfg: &HardwareConfig) {
    let on = by_mtl(cfg);
    WANTED.store(on, Ordering::Relaxed);
    TAI_OFFSET.store(cfg.ptp.tai_offset as i32, Ordering::Relaxed);
    FEED.store(on && cfg.clock.source == super::clock::TimeSource::Ptp, Ordering::Relaxed);
}

/// Le PTP est celui de MTL (réglages enregistrés).
pub fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// L'heure de MTL (TAI, en ns) quand son PTP la tient ; None : l'heure du système.
pub fn time_ns() -> Option<u64> {
    open_mtl()?.ptp_time_ns()
}

/// Ce que MTL mesure, s'il est ouvert avec son PTP (`Some(None)` : aucune mesure encore).
pub fn reading() -> Option<Option<PtpState>> {
    open_mtl().map(|m| m.ptp())
}

/// La dernière mesure est récente et à moins de 10 µs du grandmaster.
pub fn locked(r: &PtpState) -> bool {
    r.syncs >= 5 && r.age_ns < 3_000_000_000 && r.offset_ns.abs() < 10_000
}

/// L'état PTP de la page quand MTL le tient. `reading` : None, MTL n'est pas ouvert ; `Some(None)`,
/// aucune mesure encore.
pub fn status(domain: u8, reading: Option<Option<PtpState>>) -> PtpStatus {
    let base = PtpStatus { domain, by: Some("mtl"), ..PtpStatus::default() };
    let Some(r) = reading else {
        return PtpStatus { message: Some("MTL is not open: see the ST 2110 settings (System › Network)".into()), ..base };
    };
    let Some(r) = r.filter(|r| r.age_ns < 3_000_000_000) else {
        return PtpStatus { running: true, port_state: Some("LISTENING".into()), ..base };
    };
    let locked = locked(&r);
    PtpStatus { running: true, port_state: Some(if locked { "SLAVE" } else { "UNCALIBRATED" }.into()), offset_ns: Some(r.offset_ns as f64), locked, ..base }
}

/// Une fois par seconde : l'heure de la carte, moins le décalage UTC, à chrony (le PTP calé, et
/// source de l'heure).
fn feeder() {
    let mut shm: Option<NtpShm> = None;
    let mut warned = false;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if !FEED.load(Ordering::Relaxed) {
            continue;
        }
        let Some(m) = open_mtl() else { continue };
        let Some(state) = m.ptp().filter(locked) else { continue };
        // L'heure de la carte entre deux lectures de celle du système.
        let before = SystemTime::now();
        let Some(tai) = m.ptp_time_ns() else { continue };
        let after = SystemTime::now();
        drop(m);
        let sys = before + after.duration_since(before).unwrap_or_default() / 2;
        let Ok(sys) = sys.duration_since(SystemTime::UNIX_EPOCH) else { continue };
        let utc = utc_of(tai, state.utc_offset, TAI_OFFSET.load(Ordering::Relaxed));
        if shm.is_none() {
            match NtpShm::open(2) {
                Ok(s) => shm = Some(s),
                Err(e) => {
                    if !warned {
                        tracing::warn!("PTP de MTL : impossible de donner l'heure à chrony ({e})");
                        warned = true;
                    }
                    continue;
                }
            }
        }
        if let Some(s) = &shm {
            s.put(utc, sys.as_nanos() as u64);
        }
    }
}

/// L'heure UTC (ns) d'une heure PTP (TAI) : moins le décalage annoncé par le grandmaster (celui
/// des réglages s'il n'en annonce pas).
pub fn utc_of(tai_ns: u64, utc_offset: i32, set: i32) -> u64 {
    let off = if utc_offset > 0 { utc_offset } else { set };
    tai_ns.saturating_sub(off.max(0) as u64 * 1_000_000_000)
}

/// Le segment de mémoire partagée de chrony (`refclock SHM <unit>`), format NTP SHM.
#[repr(C)]
#[derive(Default)]
struct ShmTime {
    mode: i32,
    count: i32,
    clock_sec: libc::time_t,
    clock_usec: i32,
    receive_sec: libc::time_t,
    receive_usec: i32,
    leap: i32,
    precision: i32,
    nsamples: i32,
    valid: i32,
    clock_nsec: u32,
    receive_nsec: u32,
    dummy: [i32; 8],
}

struct NtpShm(*mut ShmTime);

// SAFETY: the segment is only written by the feeder thread.
unsafe impl Send for NtpShm {}

impl NtpShm {
    fn open(unit: i32) -> Result<NtpShm, String> {
        // SAFETY: plain System V calls; the segment is the size chrony created it with.
        unsafe {
            let id = libc::shmget(0x4e54_5030 + unit, std::mem::size_of::<ShmTime>(), 0);
            if id < 0 {
                return Err(format!("shared memory {unit}: {}", std::io::Error::last_os_error()));
            }
            let p = libc::shmat(id, std::ptr::null(), 0);
            if p as isize == -1 {
                return Err(format!("shared memory {unit}: {}", std::io::Error::last_os_error()));
            }
            Ok(NtpShm(p as *mut ShmTime))
        }
    }

    /// Une mesure : l'heure de référence `clock_ns` lue à l'heure du système `receive_ns`.
    fn put(&self, clock_ns: u64, receive_ns: u64) {
        let s = self.0;
        // SAFETY: attached segment; volatile writes in the order of the NTP SHM protocol (mode 1:
        // count bumped around the update, `valid` last).
        unsafe {
            let count = std::ptr::addr_of_mut!((*s).count);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).mode), 1);
            std::ptr::write_volatile(count, std::ptr::read_volatile(count).wrapping_add(1));
            std::sync::atomic::fence(Ordering::SeqCst);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).clock_sec), (clock_ns / 1_000_000_000) as libc::time_t);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).clock_usec), ((clock_ns % 1_000_000_000) / 1000) as i32);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).clock_nsec), (clock_ns % 1_000_000_000) as u32);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).receive_sec), (receive_ns / 1_000_000_000) as libc::time_t);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).receive_usec), ((receive_ns % 1_000_000_000) / 1000) as i32);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).receive_nsec), (receive_ns % 1_000_000_000) as u32);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).leap), 0);
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).precision), -20);
            std::sync::atomic::fence(Ordering::SeqCst);
            std::ptr::write_volatile(count, std::ptr::read_volatile(count).wrapping_add(1));
            std::ptr::write_volatile(std::ptr::addr_of_mut!((*s).valid), 1);
        }
    }
}

impl Drop for NtpShm {
    fn drop(&mut self) {
        // SAFETY: attached by `open`.
        unsafe {
            libc::shmdt(self.0 as *const libc::c_void);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(io: MediaIo, ptp: &str) -> HardwareConfig {
        let mut c = HardwareConfig::default();
        c.network.media_io = io;
        c.network.media1 = "ens2f0".into();
        c.network.media2 = "ens2f1".into();
        c.network.ptp = ptp.into();
        c
    }

    #[test]
    fn mtl_keeps_ptp_only_in_dpdk_on_a_media_port() {
        assert!(by_mtl(&cfg(MediaIo::Dpdk, "ens2f0")));
        assert!(by_mtl(&cfg(MediaIo::Dpdk, "ens2f1")));
        // Une autre carte : ptp4l, que le noyau voit.
        assert!(!by_mtl(&cfg(MediaIo::Dpdk, "eno1")));
        assert!(!by_mtl(&cfg(MediaIo::Dpdk, "")));
        // Noyau, AF_XDP : ptp4l et phc2sys, comme avant.
        assert!(!by_mtl(&cfg(MediaIo::Kernel, "ens2f0")));
        assert!(!by_mtl(&cfg(MediaIo::AfXdp, "ens2f0")));
        assert!(!by_mtl(&cfg(MediaIo::Off, "ens2f0")));
        // Une VF (SR-IOV) : jamais MTL.
        assert!(by_mtl_with(&cfg(MediaIo::Dpdk, "ens2f0"), |_| false));
        assert!(!by_mtl_with(&cfg(MediaIo::Dpdk, "ens2f0"), |i| i == "ens2f0"));
    }

    #[test]
    fn the_state_comes_from_the_measures_of_mtl() {
        let s = status(127, None);
        assert!(!s.running && !s.locked && s.by == Some("mtl") && s.message.is_some());
        let s = status(127, Some(None));
        assert!(s.running && !s.locked && s.port_state.as_deref() == Some("LISTENING"));
        let r = PtpState { syncs: 200, offset_ns: -42, utc_offset: 37, age_ns: 300_000_000 };
        let s = status(127, Some(Some(r)));
        assert!(s.locked && s.port_state.as_deref() == Some("SLAVE") && s.offset_ns == Some(-42.0) && s.domain == 127);
        // Loin du grandmaster : pas calé.
        let s = status(127, Some(Some(PtpState { offset_ns: 50_000, ..r })));
        assert!(!s.locked && s.port_state.as_deref() == Some("UNCALIBRATED"));
        // Plus de mesure depuis 5 s : il écoute.
        let s = status(127, Some(Some(PtpState { age_ns: 5_000_000_000, ..r })));
        assert!(!s.locked && s.port_state.as_deref() == Some("LISTENING"));
        // Trop peu de mesures encore.
        assert!(!locked(&PtpState { syncs: 2, ..r }));
    }

    #[test]
    fn chrony_gets_utc() {
        assert_eq!(utc_of(1_000_000_037_000_000_000, 37, 36), 1_000_000_000_000_000_000);
        assert_eq!(utc_of(1_000_000_037_000_000_000, 0, 37), 1_000_000_000_000_000_000);
        assert_eq!(std::mem::size_of::<ShmTime>(), 96);
    }
}
