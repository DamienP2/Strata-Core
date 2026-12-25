//! Clock synchronisation status (Réglages › Matériel › Horloge): is the system clock kept on time
//! (NTP), and is it locked to a PTP grandmaster (linuxptp's ptp4l + phc2sys)? Taken from CG
//! (`cg-server/src/sync.rs`), Linux only.
//!
//! The server does not discipline clocks itself: the operating system does
//! (chrony / systemd-timesyncd for NTP, ptp4l and phc2sys for PTP). This only reads their state,
//! when asked and at most every 5 s, with their own tools.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub ntp: NtpStatus,
    pub ptp: PtpStatus,
    /// When it was read (ms since the Unix epoch).
    pub checked_at: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NtpStatus {
    /// The tool that told (`chronyc`, `timedatectl`); none: unknown.
    pub tool: Option<String>,
    pub synced: Option<bool>,
    /// NTP is on (None: unknown).
    pub enabled: Option<bool>,
    /// Time server.
    pub source: Option<String>,
    /// System clock − NTP time, in ms.
    pub offset_ms: Option<f64>,
    /// What chrony makes of the PTP clock it is given (`refclock PHC … refid PTP`): `selected`
    /// (it follows it), `combined`, `rejected` (its time disagrees with the other sources: chrony
    /// takes it for wrong), `unusable` (no sample from it); None: no such source.
    pub ptp_ref: Option<&'static str>,
    /// The PTP clock's time − the system clock's, in ms (as chrony measures it).
    pub ptp_ref_offset_ms: Option<f64>,
    /// How far the NTP servers are from the system clock, in ms (the median of those that
    /// answer, as `chronyc sources` measures it): with the time on PTP, how far the grandmaster
    /// is from the true time. None: no NTP server answers.
    pub ntp_gap_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtpStatus {
    /// linuxptp's `pmc` answered (ptp4l runs).
    pub running: bool,
    /// Why not, when it does not.
    pub message: Option<String>,
    pub domain: u8,
    /// `SLAVE`, `MASTER`, `LISTENING`, `FAULTY`…
    pub port_state: Option<String>,
    pub grandmaster: Option<String>,
    /// Offset from the master, in ns.
    pub offset_ns: Option<f64>,
    /// Standard deviation of the last offsets read, in ns.
    pub jitter_ns: Option<f64>,
    /// The mean path delay to the master, in ns.
    pub path_delay_ns: Option<f64>,
    /// Following a grandmaster, within 10 µs.
    pub locked: bool,
    /// phc2sys runs: PTP sets the system clock (NTP must not).
    pub sets_clock: bool,
    /// Who keeps PTP: `ptp4l` (linuxptp, kernel), `mtl` (MTL's own PTP on a DPDK media port),
    /// `kvm` (the host, read through ptp_kvm in a VM).
    pub by: Option<&'static str>,
}

impl PtpStatus {
    /// A grandmaster is followed and measured (SLAVE, or UNCALIBRATED while measuring only:
    /// with `free_running`, ptp4l never gets within 10 µs of a grandmaster set by hand).
    pub fn measuring(&self) -> bool {
        self.grandmaster.is_some() && self.offset_ns.is_some() && matches!(self.port_state.as_deref(), Some("SLAVE" | "UNCALIBRATED"))
    }
}

/// One second of PTP, for the page's graph.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtpSample {
    /// When (ms since the epoch).
    pub t: u64,
    pub offset_ns: Option<f64>,
    pub path_delay_ns: Option<f64>,
    pub state: Option<String>,
}

/// Seconds of PTP kept for the graph.
const HISTORY: usize = 600;

/// The status, read again in the background.
pub struct Watch {
    /// The last seconds of PTP (read once a second while PTP is set up).
    history: Mutex<std::collections::VecDeque<PtpSample>>,
    status: Mutex<SyncStatus>,
    domain: AtomicU8,
    /// The last PTP offsets read (for the jitter).
    offsets: Mutex<std::collections::VecDeque<f64>>,
    /// When it was last read.
    last: Mutex<Option<Instant>>,
}

impl Default for Watch {
    fn default() -> Self {
        Self { history: Mutex::default(), status: Mutex::default(), domain: AtomicU8::new(127), offsets: Mutex::default(), last: Mutex::default() }
    }
}

/// Standard deviation of the samples (None under 3).
fn spread(samples: &std::collections::VecDeque<f64>) -> Option<f64> {
    if samples.len() < 3 {
        return None;
    }
    let n = samples.len() as f64;
    let mean = samples.iter().sum::<f64>() / n;
    Some((samples.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt())
}

impl Watch {
    /// Reads PTP once (`domain`) for the graph: once a second while PTP is set up.
    pub fn sample(&self, domain: u8) {
        let p = read_ptp(domain);
        let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
        h.push_back(PtpSample { t, offset_ns: p.offset_ns, path_delay_ns: p.path_delay_ns, state: p.port_state });
        while h.len() > HISTORY {
            h.pop_front();
        }
    }

    /// The last seconds of PTP, oldest first.
    pub fn history(&self) -> Vec<PtpSample> {
        self.history.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
    }

    /// PTP no longer set up: the graph starts again empty.
    pub fn forget_history(&self) {
        self.history.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn get(&self) -> SyncStatus {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The PTP domain of the settings.
    pub fn set_domain(&self, domain: u8) {
        self.domain.store(domain, Ordering::Relaxed);
    }

    /// Reads the state again (at most every 5 s) and returns it.
    pub fn read(&self) -> SyncStatus {
        {
            let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                return self.get();
            }
            *last = Some(Instant::now());
        }
        self.check();
        self.get()
    }

    fn check(&self) {
        let domain = self.domain.load(Ordering::Relaxed);
        let mut ptp = read_ptp(domain);
        {
            let mut offsets = self.offsets.lock().unwrap_or_else(|e| e.into_inner());
            match ptp.offset_ns {
                Some(o) => {
                    offsets.push_back(o);
                    while offsets.len() > 12 {
                        offsets.pop_front();
                    }
                }
                None => offsets.clear(),
            }
            ptp.jitter_ns = spread(&offsets);
        }
        let ntp = match fake() {
            Some(f) => fake_ntp(&f),
            None => ntp(),
        };
        let status = SyncStatus { ntp, ptp, checked_at: SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) };
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }
}

/// PTP as it is kept: by MTL (DPDK media port), or by ptp4l.
fn read_ptp(domain: u8) -> PtpStatus {
    if super::mtl_ptp::wanted() {
        return super::mtl_ptp::status(domain, super::mtl_ptp::reading());
    }
    if super::ptp_kvm::wanted() {
        let sources = if fake().is_some() {
            Some("#,*,PTP,0,0,377,1,0.000000012,0.000000014,0.000000100\n".to_string())
        } else {
            output("chronyc", &["-c", "-n", "sources"])
        };
        return kvm_status(domain, sources.as_deref());
    }
    let mut p = match fake() {
        Some(f) => fake_ptp(&f, domain),
        None => ptp(domain),
    };
    p.by = Some("ptp4l");
    p
}

/// A made-up clock (`STRATA_FAKE_CLOCK=ptp`, `ntp`, `drift` or `none`), to work without one.
/// `drift`: the time follows NTP, and a grandmaster set by hand is measured 26 ms away.
/// `ptp-drift`: the time follows PTP, and the NTP servers are 26 ms away from it.
fn fake() -> Option<String> {
    std::env::var("STRATA_FAKE_CLOCK").ok().map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty())
}

fn wobble(scale: f64) -> f64 {
    let n = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    ((n % 1000) as f64 / 500.0 - 1.0) * scale
}

fn fake_ptp(mode: &str, domain: u8) -> PtpStatus {
    if mode == "drift" {
        return PtpStatus {
            running: true,
            domain,
            port_state: Some("UNCALIBRATED".into()),
            grandmaster: Some("0019b7.fffe.461100".into()),
            offset_ns: Some((-26e6 + wobble(40_000.0)).round()),
            path_delay_ns: Some((12_000.0 + wobble(3_000.0)).round()),
            ..PtpStatus::default()
        };
    }
    if mode != "ptp" && mode != "ptp-drift" {
        return PtpStatus { domain, message: Some("ptp4l does not answer (is linuxptp installed and running?)".into()), ..PtpStatus::default() };
    }
    PtpStatus {
        running: true,
        message: None,
        domain,
        port_state: Some("SLAVE".into()),
        grandmaster: Some("ac1f6b.fffe.0a0b0c".into()),
        offset_ns: Some(wobble(40.0).round()),
        jitter_ns: None,
        path_delay_ns: Some((1850.0 + wobble(15.0)).round()),
        locked: true,
        sets_clock: false,
        by: None,
    }
}

fn fake_ntp(mode: &str) -> NtpStatus {
    match mode {
        "ptp" | "ptp-drift" => NtpStatus {
            tool: Some("chronyc".into()),
            synced: Some(true),
            enabled: Some(true),
            source: Some("PTP".into()),
            offset_ms: Some(wobble(0.00005)),
            ptp_ref: Some("selected"),
            ptp_ref_offset_ms: Some(wobble(0.00005)),
            ntp_gap_ms: Some(if mode == "ptp" { wobble(0.3) } else { 26.0 + wobble(0.3) }),
        },
        "ntp" | "drift" => NtpStatus {
            tool: Some("chronyc".into()),
            synced: Some(true),
            enabled: Some(true),
            source: Some("10.0.0.1".into()),
            offset_ms: Some(wobble(0.3)),
            ..NtpStatus::default()
        },
        _ => NtpStatus { tool: Some("chronyc".into()), synced: Some(false), enabled: Some(true), ..NtpStatus::default() },
    }
}

/// Runs a tool, its output if it ends well within 3 s.
fn output(program: &str, args: &[&str]) -> Option<String> {
    crate::cmd::output(program, args, Duration::from_secs(3))
}

/// `key : value` / `key: value` lines.
fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == key).then(|| v.trim())
    })
}

fn ntp() -> NtpStatus {
    output("chronyc", &["-n", "tracking"])
        .map(|t| {
            let mut s = chrony(&t);
            let sources = output("chronyc", &["-c", "-n", "sources"]).unwrap_or_default();
            if let Some((state, offset)) = chrony_ptp_source(&sources) {
                s.ptp_ref = Some(state);
                s.ptp_ref_offset_ms = Some(offset);
            }
            s.ntp_gap_ms = chrony_ntp_gap(&sources);
            s
        })
        .or_else(|| {
            let t = output("timedatectl", &["show", "-p", "NTPSynchronized", "-p", "NTP"])?;
            let mut s = timedatectl(&t);
            s.source = output("timedatectl", &["show-timesync", "-p", "ServerName", "--value"]).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            Some(s)
        })
        .unwrap_or_default()
}

fn chrony(t: &str) -> NtpStatus {
    // "System time     : 0.000012345 seconds fast of NTP time"
    let offset_ms = field(t, "System time").and_then(|v| {
        let mut w = v.split_whitespace();
        let secs: f64 = w.next()?.parse().ok()?;
        let sign = if w.nth(1) == Some("slow") { -1.0 } else { 1.0 };
        Some(sign * secs * 1000.0)
    });
    // "Reference ID    : C0A80001 (192.168.0.1)"
    let source = field(t, "Reference ID").map(|v| v.split_once('(').map_or(v, |(_, r)| r.trim_end_matches(')')).to_string());
    let leap = field(t, "Leap status").unwrap_or("");
    NtpStatus {
        tool: Some("chronyc".into()),
        synced: Some(!leap.is_empty() && leap != "Not synchronised"),
        enabled: Some(true),
        source,
        offset_ms,
        ..NtpStatus::default()
    }
}

/// The PTP reference clock in `chronyc -c sources` (`#,*,PTP,0,0,377,1,0.000000012,…`): what
/// chrony makes of it, and its offset (ms).
fn chrony_ptp_source(t: &str) -> Option<(&'static str, f64)> {
    t.lines().find_map(|l| {
        let f: Vec<&str> = l.split(',').collect();
        if f.len() < 8 || f[0] != "#" || f[2] != "PTP" {
            return None;
        }
        let state = match f[1] {
            "*" => "selected",
            "+" => "combined",
            "x" | "~" => "rejected",
            "-" => "combined",
            _ => "unusable",
        };
        Some((state, f[7].parse::<f64>().ok()? * 1000.0))
    })
}

/// PTP kept by the host (ptp_kvm): what chrony makes of the host clock (`refclock PHC … refid
/// PTP`). `sources`: `chronyc -c sources` (None: chrony does not answer).
fn kvm_status(domain: u8, sources: Option<&str>) -> PtpStatus {
    let base = PtpStatus { domain, by: Some("kvm"), ..PtpStatus::default() };
    let Some(t) = sources else {
        return PtpStatus { message: Some("chrony does not answer".into()), ..base };
    };
    let Some((state, offset_ms)) = chrony_ptp_source(t) else {
        return PtpStatus { message: Some("chrony does not read the host clock (ptp_kvm): apply the clock settings".into()), ..base };
    };
    let locked = matches!(state, "selected" | "combined");
    let port_state = match state {
        "selected" | "combined" => "SLAVE",
        "rejected" => "UNCALIBRATED",
        _ => "LISTENING",
    };
    PtpStatus { running: true, port_state: Some(port_state.into()), offset_ns: Some(offset_ms * 1e6), locked, ..base }
}

/// The NTP servers in `chronyc -c sources` (`^,-,10.0.0.1,2,6,377,12,0.000245,…`) that answer
/// (not `?`): the median of their offsets, in ms.
fn chrony_ntp_gap(t: &str) -> Option<f64> {
    let mut v: Vec<f64> = t
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            (f.len() >= 8 && f[0] == "^" && f[1] != "?" && f[5] != "0").then(|| f[7].parse::<f64>().ok()).flatten()
        })
        .map(|o| o * 1000.0)
        .collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

fn timedatectl(t: &str) -> NtpStatus {
    let value = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(str::trim);
    NtpStatus {
        tool: Some("timedatectl".into()),
        synced: value("NTPSynchronized").map(|v| v == "yes"),
        enabled: value("NTP").map(|v| v == "yes"),
        source: None,
        offset_ms: None,
        ..NtpStatus::default()
    }
}

/// ptp4l's read-only socket (linuxptp 4.0 and later): anyone may ask it its state.
const PTP4L_RO: &str = "/var/run/ptp4lro";

/// How `pmc` is asked. The Core does not run as root: `pmc` can neither create its own socket in
/// `/var/run` (its default) nor talk to ptp4l's socket (root only) — it would say nothing, and
/// PTP would look lost while it works. So its socket goes in a place of ours (`own`), and it asks
/// ptp4l's read-only socket when there is one (`read_only`).
fn pmc_args(domain: u8, own: &str, read_only: bool) -> Vec<String> {
    let mut a: Vec<String> = ["-u", "-b", "0", "-d"].map(String::from).to_vec();
    a.push(domain.to_string());
    a.extend(["-i".to_string(), own.to_string()]);
    if read_only {
        a.extend(["-s".to_string(), PTP4L_RO.to_string()]);
    }
    a.extend(["GET TIME_STATUS_NP", "GET PORT_DATA_SET", "GET CURRENT_DATA_SET"].map(String::from));
    a
}

fn ptp(domain: u8) -> PtpStatus {
    // Un `pmc` à la fois : deux se prendraient le même socket.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let none = |message: &str| PtpStatus { domain, message: Some(message.into()), ..PtpStatus::default() };
    let own = std::env::temp_dir().join(format!("strata-pmc-{}.sock", std::process::id()));
    let ask = |read_only: bool| {
        // A socket left by a pmc that was killed would refuse the next one.
        let _ = std::fs::remove_file(&own);
        let args = pmc_args(domain, &own.to_string_lossy(), read_only);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        output("pmc", &args).filter(|t| t.contains("portState") || t.contains("master_offset"))
    };
    let answer = if std::path::Path::new(PTP4L_RO).exists() { ask(true).or_else(|| ask(false)) } else { ask(false) };
    let _ = std::fs::remove_file(&own);
    let Some(t) = answer else {
        return none("ptp4l does not answer (is linuxptp installed and running?)");
    };
    let mut s = pmc(&t);
    s.domain = domain;
    s.sets_clock = sets_clock();
    s
}

/// Regardé une fois par minute : l'état du PTP est lu chaque seconde.
fn sets_clock() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((at, v)) if at.elapsed() < Duration::from_secs(60) => v,
        _ => {
            let v = output("pgrep", &["-a", "-x", "phc2sys"]).is_some_and(|t| phc2sys_sets_clock(&t));
            *last = Some((Instant::now(), v));
            v
        }
    }
}

/// A phc2sys that sets the system clock itself (`pgrep -a` lines). Ours
/// (`-E ntpshm`) only hands the PTP time to chrony, which keeps the clock.
fn phc2sys_sets_clock(pgrep: &str) -> bool {
    pgrep.lines().any(|l| !l.trim().is_empty() && !l.split_whitespace().any(|w| w == "ntpshm"))
}

/// The answers of `pmc` (one `key value` per line).
fn pmc(t: &str) -> PtpStatus {
    let value = |k: &str| {
        t.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some(k)).then(|| w.next()).flatten()
        })
    };
    if value("master_offset").is_none() && value("portState").is_none() {
        return PtpStatus { message: Some("ptp4l does not answer (is linuxptp installed and running?)".into()), ..PtpStatus::default() };
    }
    let offset_ns: Option<f64> = value("master_offset").and_then(|v| v.parse().ok());
    let gm_present = value("gmPresent") == Some("true");
    let port_state = value("portState").map(str::to_string);
    // Calé : SLAVE à moins de 10 µs (horodaté par la carte) ; horodaté par le système, ptp4l
    // donne ses mesures à chrony (ntpshm) et reste UNCALIBRATED : à moins de 100 µs.
    let locked = gm_present
        && match (port_state.as_deref(), offset_ns) {
            (Some("SLAVE"), Some(o)) => o.abs() < 10_000.0,
            (Some("UNCALIBRATED"), Some(o)) => o.abs() < 100_000.0,
            _ => false,
        };
    PtpStatus {
        running: true,
        message: None,
        domain: 0,
        grandmaster: value("gmIdentity").map(str::to_string),
        port_state,
        offset_ns,
        jitter_ns: None,
        path_delay_ns: value("meanPathDelay").and_then(|v| v.parse().ok()),
        locked,
        sets_clock: false,
        by: None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn phc2sys_for_chrony_does_not_set_the_clock() {
        let ours = "812 /usr/sbin/phc2sys -s enp1s0 -c CLOCK_REALTIME -E ntpshm -M 2 -w -n 0 -O -37 -R 4\n";
        assert!(!super::phc2sys_sets_clock(ours));
        assert!(super::phc2sys_sets_clock("901 phc2sys -a -r\n"));
        assert!(super::phc2sys_sets_clock(&format!("{ours}901 phc2sys -a -r\n")));
        assert!(!super::phc2sys_sets_clock(""));
    }
    use super::*;

    #[test]
    fn jitter_is_the_spread_of_the_offsets() {
        let mut v: std::collections::VecDeque<f64> = [10.0, -10.0].into_iter().collect();
        assert_eq!(spread(&v), None);
        v.push_back(10.0);
        v.push_back(-10.0);
        assert_eq!(spread(&v), Some(10.0));
    }

    #[test]
    fn chrony_tracking() {
        let t = "Reference ID    : C0A80001 (192.168.0.1)\n\
                 Stratum         : 3\n\
                 System time     : 0.000250000 seconds slow of NTP time\n\
                 Leap status     : Normal\n";
        let s = chrony(t);
        assert_eq!(s.synced, Some(true));
        assert_eq!(s.source.as_deref(), Some("192.168.0.1"));
        assert!((s.offset_ms.unwrap() + 0.25).abs() < 1e-9);
        let s = chrony("Reference ID    : 00000000 ()\nLeap status     : Not synchronised\n");
        assert_eq!(s.synced, Some(false));
    }

    /// Against a real ptp4l (by hand: `cargo test live_ptp -- --ignored --nocapture`, as any user).
    #[test]
    #[ignore]
    fn live_ptp() {
        let s = ptp(127);
        println!("running={} state={:?} gm={:?} message={:?}", s.running, s.port_state, s.grandmaster, s.message);
        assert!(s.running);
    }

    #[test]
    fn pmc_is_asked_without_root() {
        // Its own socket, and ptp4l's read-only one when it has it.
        let a = pmc_args(127, "/tmp/strata-pmc-1.sock", true).join(" ");
        assert_eq!(a, "-u -b 0 -d 127 -i /tmp/strata-pmc-1.sock -s /var/run/ptp4lro GET TIME_STATUS_NP GET PORT_DATA_SET GET CURRENT_DATA_SET");
        let b = pmc_args(0, "/tmp/x.sock", false).join(" ");
        assert_eq!(b, "-u -b 0 -d 0 -i /tmp/x.sock GET TIME_STATUS_NP GET PORT_DATA_SET GET CURRENT_DATA_SET");
    }

    #[test]
    fn chrony_says_what_it_makes_of_ptp() {
        let t = "^,+,10.0.0.1,2,6,377,12,0.000120000,0.000130000,0.002000000\n#,*,PTP,0,0,377,1,0.000000012,0.000000014,0.000000100\n";
        assert_eq!(chrony_ptp_source(t), Some(("selected", 0.000012)));
        // Its time disagrees with the NTP servers': taken for wrong.
        let (state, off) = chrony_ptp_source("#,x,PTP,0,0,377,1,-37.000001000,-37.000001000,0.000000100\n").unwrap();
        assert_eq!(state, "rejected");
        assert!((off + 37000.001).abs() < 1e-6);
        assert_eq!(chrony_ptp_source("#,?,PTP,0,0,0,4294967295,0.0,0.0,0.0\n").map(|s| s.0), Some("unusable"));
        // No PTP clock given to chrony.
        assert_eq!(chrony_ptp_source("^,*,10.0.0.1,2,6,377,12,0.000120000,0.000130000,0.002000000\n"), None);
    }

    #[test]
    fn the_host_clock_is_read_from_chrony() {
        let s = kvm_status(127, Some("#,*,PTP,0,0,377,1,0.000000012,0.000000014,0.000000100\n^,-,10.0.0.1,2,6,377,12,0.000120000,0.000130000,0.002000000\n"));
        assert!(s.running && s.locked && s.by == Some("kvm") && s.port_state.as_deref() == Some("SLAVE"));
        assert!((s.offset_ns.unwrap() - 12.0).abs() < 1e-6);
        let s = kvm_status(127, Some("#,x,PTP,0,0,377,1,-0.002000000,-0.002000000,0.000000100\n"));
        assert!(s.running && !s.locked && s.port_state.as_deref() == Some("UNCALIBRATED"));
        let s = kvm_status(127, Some("#,?,PTP,0,0,0,4294967295,0.0,0.0,0.0\n"));
        assert!(s.running && !s.locked && s.port_state.as_deref() == Some("LISTENING"));
        // chrony sans l'horloge de l'hôte, ou muet.
        let s = kvm_status(127, Some("^,*,10.0.0.1,2,6,377,12,0.000120000,0.000130000,0.002000000\n"));
        assert!(!s.running && !s.locked && s.message.is_some());
        assert!(!kvm_status(127, None).running);
    }

    #[test]
    fn the_ntp_servers_say_how_far_the_grandmaster_is() {
        // The time follows PTP; three servers, one silent: the median of the two that answer.
        let t = "#,*,PTP,0,0,377,1,0.000000012,0.000000014,0.000000100\n\
                 ^,x,10.0.0.1,2,6,377,12,0.026100000,0.026100000,0.002000000\n\
                 ^,x,10.0.0.2,2,6,377,40,0.025900000,0.025900000,0.002000000\n\
                 ^,?,10.0.0.3,0,6,0,4294967295,0.0,0.0,0.0\n";
        let gap = chrony_ntp_gap(t).unwrap();
        assert!((gap - 26.1).abs() < 1e-9, "{gap}");
        assert_eq!(chrony_ntp_gap("#,*,PTP,0,0,377,1,0.0,0.0,0.0\n"), None);
    }

    #[test]
    fn linuxptp_answers() {
        let t = "sending: GET TIME_STATUS_NP\n\
                 \t001122.fffe.334455-1 seq 0 RESPONSE MANAGEMENT TIME_STATUS_NP\n\
                 \t\tmaster_offset              -42\n\
                 \t\tingress_time               1700000000000000000\n\
                 \t\tgmPresent                  true\n\
                 \t\tgmIdentity                 ac1f6b.fffe.123456\n\
                 sending: GET PORT_DATA_SET\n\
                 \t\tportState                  SLAVE\n\
                 sending: GET CURRENT_DATA_SET\n\
                 \t\tmeanPathDelay              1830.0\n";
        let s = pmc(t);
        assert!(s.running && s.locked);
        assert_eq!(s.offset_ns, Some(-42.0));
        assert_eq!(s.path_delay_ns, Some(1830.0));
        assert_eq!(s.grandmaster.as_deref(), Some("ac1f6b.fffe.123456"));
        let s = pmc(&t.replace("SLAVE", "LISTENING"));
        assert!(s.running && !s.locked);
        assert!(!pmc("sending: GET TIME_STATUS_NP\n").running);
    }
}
