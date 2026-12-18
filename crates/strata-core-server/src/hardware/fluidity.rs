//! Les mesures de fluidité : ce qui se répète, se saute ou se perd, compté là où cela arrive.
//!
//! Chaque fil média (sortie SDI, entrée SDI, envoi et réception NDI, mire, flux réseau) tient un
//! [`Recorder`] et publie un [`Point`] dans son état, une fois par seconde :
//! - `read` : la synchro d'image de son lecteur MXL, par cause ([`strata_mxl::sync::Counts`]), la
//!   latence tenue et la marge dans l'anneau ;
//! - `wake` : la gigue d'ordonnancement du fil (retard de chaque réveil sur son échéance : maximum
//!   et 99e centile sur la dernière minute, répartition en fractions de période) ;
//! - `device` : ce que dit la carte (file DeckLink, images en retard ou jetées, répétitions du
//!   pont, calage sur la référence, dérive de son horloge contre l'heure du serveur) ;
//! - `input` : les images perdues en entrée (file, synchroniseur) ;
//! - `history` : les glissements par minute sur une heure, `recent` sur dix minutes.
//!
//! `GET /api/hardware/fluidity` les rassemble, avec l'horloge du serveur et un témoin de la machine
//! ([`Machine`] : retard d'un réveil à échéance fixe, temps volé par l'hôte, pente de l'heure).
//! Rien n'est écrit au journal par image ; une alerte part quand un point glisse trop
//! ([`SLIPS_ALERT`]) ou qu'une sortie dérive contre l'heure ([`DRIFT_ALERT_PPM`]).
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Plus de tant de glissements (images répétées, sautées ou perdues) en dix minutes : une alerte.
/// Sur un site où tout suit le même générateur (REF et PTP), il n'y en a aucun.
pub const SLIPS_ALERT: u32 = 5;
/// Une sortie dont l'horloge s'écarte de l'heure du serveur de plus de tant de ppm glisse
/// d'une image toutes les quelques minutes (5 ppm : une image toutes les 2 h 13 en 25 i/s, toutes
/// les 67 min en 50p) : l'heure du serveur ne suit pas le même générateur que la carte.
pub const DRIFT_ALERT_PPM: f64 = 5.0;

// ---------- La synchro d'image ----------

/// La synchro d'image d'un lecteur MXL.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReadTiming {
    /// Images répétées, toutes causes.
    pub repeated: u64,
    /// Images sautées.
    pub skipped: u64,
    /// Répétées parce que la source n'avait pas encore écrit l'image.
    pub late: u64,
    /// Recalages en avant : l'image voulue était déjà écrasée dans l'anneau.
    pub too_old: u64,
    /// Répétées sur un trou de l'écrivain.
    pub holes: u64,
    /// Répétées parce que la sortie va plus vite que l'heure (le glissement normal).
    pub ahead: u64,
    /// Recalages (l'heure a sauté, la source a repris).
    pub resyncs: u64,
    /// Fois où la lecture est revenue d'une image vers maintenant.
    pub lowered: u64,
    /// Images de sortie sans rien à montrer.
    pub empty: u64,
    /// La latence visée (images derrière maintenant), et la latence réelle de la dernière image.
    pub latency: u64,
    pub lag: Option<i64>,
    /// Les images lisibles de l'anneau du flux (0 : inconnu), et la marge de la dernière image lue
    /// avant son bord.
    pub ring: u64,
    pub room: Option<u64>,
}

impl ReadTiming {
    pub fn of(sync: &strata_mxl::FrameSync, ring_frames: u64) -> ReadTiming {
        let c = sync.counts();
        ReadTiming {
            repeated: c.repeats,
            skipped: c.drops,
            late: c.late,
            too_old: c.too_old,
            holes: c.holes,
            ahead: c.ahead,
            resyncs: c.resyncs,
            lowered: c.lowered,
            empty: c.empty,
            latency: sync.latency(),
            lag: sync.lag(),
            ring: ring_frames,
            room: sync.room(),
        }
    }

    fn slips(&self) -> u64 {
        self.repeated + self.skipped
    }
}

// ---------- La gigue d'ordonnancement ----------

/// Les bornes des cases du retard d'un réveil (µs) ; au-delà de la dernière : une case de plus.
const BOUNDS_US: [u64; 13] = [50, 100, 250, 500, 1_000, 2_000, 5_000, 10_000, 20_000, 40_000, 80_000, 160_000, 320_000];
/// Les secondes gardées.
const WINDOW_S: usize = 60;

#[derive(Clone, Copy, Default)]
struct Second {
    max_us: u64,
    hist: [u32; BOUNDS_US.len() + 1],
}

/// La gigue d'ordonnancement d'un fil.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WakeTiming {
    /// Le plus grand retard d'un réveil sur son échéance, la dernière minute (µs).
    pub max_us: u64,
    /// Son 99e centile, la dernière minute (µs, arrondi à la borne de sa case).
    pub p99_us: u64,
    /// Les réveils depuis le départ, par retard : moins d'un quart de période, d'une demie, d'une
    /// période, de deux, et au-delà.
    pub bins: [u64; 5],
    /// Les réveils en retard de plus d'une période (une image ratée), depuis le départ.
    pub over: u64,
    /// Le fil tourne en temps réel (`SCHED_FIFO`).
    pub realtime: bool,
}

/// Mesure le retard des réveils d'un fil (tenue par le fil lui-même : aucun verrou).
pub struct WakeMeter {
    secs: VecDeque<Second>,
    cur: Second,
    since: Instant,
    bins: [u64; 5],
    over: u64,
    pub realtime: bool,
}

impl Default for WakeMeter {
    fn default() -> Self {
        WakeMeter { secs: VecDeque::with_capacity(WINDOW_S), cur: Second::default(), since: Instant::now(), bins: [0; 5], over: 0, realtime: false }
    }
}

impl WakeMeter {
    /// Un réveil arrivé `late` après son échéance, pour un fil de période `period`.
    pub fn note(&mut self, late: Duration, period: Duration) {
        self.roll();
        let us = late.as_micros().min(u64::MAX as u128) as u64;
        self.cur.max_us = self.cur.max_us.max(us);
        self.cur.hist[BOUNDS_US.iter().position(|b| us < *b).unwrap_or(BOUNDS_US.len())] += 1;
        let p = period.as_micros().max(1) as u64;
        let bin = match us {
            x if x * 4 < p => 0,
            x if x * 2 < p => 1,
            x if x < p => 2,
            x if x < 2 * p => 3,
            _ => 4,
        };
        self.bins[bin] += 1;
        self.over += (us >= p) as u64;
    }

    fn roll(&mut self) {
        while self.since.elapsed() >= Duration::from_secs(1) {
            if self.secs.len() == WINDOW_S {
                self.secs.pop_front();
            }
            self.secs.push_back(std::mem::take(&mut self.cur));
            self.since += Duration::from_secs(1);
            // Un fil resté longtemps sans réveil : on repart de maintenant.
            if self.since.elapsed() > Duration::from_secs(WINDOW_S as u64) {
                self.secs.clear();
                self.since = Instant::now();
            }
        }
    }

    pub fn snapshot(&mut self) -> WakeTiming {
        self.roll();
        let all = self.secs.iter().chain(std::iter::once(&self.cur));
        let mut hist = [0u64; BOUNDS_US.len() + 1];
        let mut max_us = 0;
        for s in all {
            max_us = max_us.max(s.max_us);
            for (a, b) in hist.iter_mut().zip(s.hist) {
                *a += u64::from(b);
            }
        }
        let total: u64 = hist.iter().sum();
        // La case qui contient le 99e centile : sa borne haute (le maximum pour la dernière).
        let mut p99_us = 0;
        if total > 0 {
            let rank = (total * 99).div_ceil(100);
            let mut seen = 0;
            for (i, n) in hist.iter().enumerate() {
                seen += n;
                if seen >= rank {
                    p99_us = BOUNDS_US.get(i).copied().unwrap_or(max_us).min(max_us);
                    break;
                }
            }
        }
        WakeTiming { max_us, p99_us, bins: self.bins, over: self.over, realtime: self.realtime }
    }
}

// ---------- La carte ----------

/// Ce que dit une sortie SDI : la file de la carte, ses fins d'image, son horloge.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTiming {
    /// Images que la carte tient en file maintenant, et le moins qu'elle en ait eu la dernière
    /// minute (0 : la file s'est vidée).
    pub queue: Option<u32>,
    pub queue_min: Option<u32>,
    /// Images que la carte dit avoir affichées en retard, jetées, vidées.
    pub late: u64,
    pub dropped: u64,
    pub flushed: u64,
    /// Images répétées par le pont DeckLink : rien de neuf n'était en file à temps.
    pub repeats: u64,
    /// Images poussées que la carte a refusées (file pleine), et poussées en erreur.
    pub refused: u64,
    pub failed: u64,
    /// Tops de la carte que le fil a ratés (réveillé après plusieurs images).
    pub missed_ticks: u64,
    /// La profondeur visée de la file (images planifiées en avance sur celle à l'antenne).
    pub depth: Option<u32>,
    /// Images rattrapées : planifiées pour le créneau suivant après un réveil en retard du fil ;
    /// et si la carte les prend (sinon le pont répète l'image lui-même, plus tôt).
    pub catch_ups: u64,
    pub catch_up_ok: Option<bool>,
    /// Recalages du son sur l'image.
    pub audio_resyncs: u64,
    /// Calée sur sa référence (None : la carte ne le dit pas).
    pub reference_locked: Option<bool>,
    /// La dérive de la sortie contre l'heure du serveur (celle des index MXL), en ppm ;
    /// positive : la carte va plus vite. Nulle quand la carte (REF) et le serveur (PTP) suivent
    /// le même générateur.
    pub drift_ppm: Option<f64>,
}

impl DeviceTiming {
    fn slips(&self) -> u64 {
        self.late + self.dropped + self.repeats + self.refused
    }
}

/// Ce que perd une entrée.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InputTiming {
    /// Images arrivées de la source et perdues avant d'être écrites (le fil en retard, la file
    /// pleine).
    pub lost: u64,
    /// Images jetées par le synchroniseur : la source va plus vite que l'heure du serveur.
    pub dropped: u64,
    /// Images laissées vides : la source va plus lentement, ou a calé.
    pub holes: u64,
    /// Images répétées faute d'image reçue à temps (NDI).
    pub repeated: u64,
    /// Images en attente dans la file maintenant, et le plus qu'il y en ait eu la dernière minute.
    pub queue: Option<u32>,
    pub queue_max: Option<u32>,
    /// De combien de grains l'écrivain est en avance sur le grain de maintenant (négatif : en
    /// retard).
    pub ahead: Option<i64>,
    /// La dérive de la source contre l'heure du serveur, en ppm ; positive : la source va plus
    /// vite.
    pub drift_ppm: Option<f64>,
}

impl InputTiming {
    fn slips(&self) -> u64 {
        self.lost + self.dropped + self.holes + self.repeated
    }
}

/// Le plus petit (ou le plus grand) d'une valeur sur la dernière minute.
pub struct Extreme {
    secs: VecDeque<u32>,
    cur: Option<u32>,
    since: Instant,
    min: bool,
}

impl Extreme {
    pub fn min() -> Extreme {
        Extreme { secs: VecDeque::with_capacity(WINDOW_S), cur: None, since: Instant::now(), min: true }
    }

    pub fn max() -> Extreme {
        Extreme { min: false, ..Extreme::min() }
    }

    pub fn note(&mut self, v: u32) {
        if self.since.elapsed() >= Duration::from_secs(1) {
            if let Some(c) = self.cur.take() {
                if self.secs.len() == WINDOW_S {
                    self.secs.pop_front();
                }
                self.secs.push_back(c);
            }
            self.since = Instant::now();
        }
        self.cur = Some(match self.cur {
            Some(c) if self.min => c.min(v),
            Some(c) => c.max(v),
            None => v,
        });
    }

    pub fn get(&self) -> Option<u32> {
        let all = self.secs.iter().copied().chain(self.cur);
        if self.min {
            all.min()
        } else {
            all.max()
        }
    }
}

// ---------- La dérive d'une horloge contre l'heure du serveur ----------

/// La dérive d'une horloge (les images d'une carte, d'une source) contre l'heure du serveur :
/// une paire (temps de l'horloge, heure du serveur) par seconde, la pente sur deux minutes.
#[derive(Default)]
pub struct Drift {
    /// (temps nominal écoulé sur l'horloge mesurée, heure du serveur), en ns depuis le premier.
    samples: VecDeque<(f64, f64)>,
    origin: Option<(i128, i128)>,
    at: Option<Instant>,
}

impl Drift {
    /// Les secondes gardées, et le moins qu'il en faut pour dire une pente.
    const KEEP: usize = 120;
    const ENOUGH_S: f64 = 20.0;

    /// Une paire de plus (au plus une par seconde) : `clock_ns` sur l'horloge mesurée au même
    /// instant que `server_ns` sur l'heure du serveur.
    pub fn note(&mut self, clock_ns: i128, server_ns: i128) {
        if self.at.is_some_and(|a| a.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.at = Some(Instant::now());
        let (c0, s0) = *self.origin.get_or_insert((clock_ns, server_ns));
        let (c, s) = ((clock_ns - c0) as f64, (server_ns - s0) as f64);
        // Un saut (l'heure a sauté, la carte a été rouverte) : on repart.
        if self.samples.back().is_some_and(|(pc, ps)| ((c - pc) - (s - ps)).abs() > 5e6 || s <= *ps) {
            self.reset();
            self.origin = Some((clock_ns, server_ns));
            self.samples.push_back((0.0, 0.0));
            return;
        }
        if self.samples.len() == Self::KEEP {
            self.samples.pop_front();
        }
        self.samples.push_back((c, s));
    }

    pub fn reset(&mut self) {
        self.samples.clear();
        self.origin = None;
    }

    /// La dérive en ppm (positive : l'horloge mesurée va plus vite que l'heure du serveur), par
    /// moindres carrés ; None : pas encore assez mesuré.
    pub fn ppm(&self) -> Option<f64> {
        let (first, last) = (self.samples.front()?, self.samples.back()?);
        if last.1 - first.1 < Self::ENOUGH_S * 1e9 {
            return None;
        }
        let n = self.samples.len() as f64;
        let (ms, mc) = (self.samples.iter().map(|x| x.1).sum::<f64>() / n, self.samples.iter().map(|x| x.0).sum::<f64>() / n);
        let (mut num, mut den) = (0.0, 0.0);
        for (c, s) in &self.samples {
            num += (s - ms) * (c - mc);
            den += (s - ms) * (s - ms);
        }
        (den > 0.0).then(|| ((num / den - 1.0) * 1e6 * 100.0).round() / 100.0)
    }
}

// ---------- L'historique ----------

/// Les minutes gardées.
const MINUTES: usize = 60;

/// Les glissements par minute.
struct History {
    minutes: VecDeque<u32>,
    cur: u32,
    since: Instant,
}

impl Default for History {
    fn default() -> Self {
        History { minutes: VecDeque::with_capacity(MINUTES), cur: 0, since: Instant::now() }
    }
}

impl History {
    fn add(&mut self, n: u64) {
        while self.since.elapsed() >= Duration::from_secs(60) {
            if self.minutes.len() == MINUTES {
                self.minutes.pop_front();
            }
            self.minutes.push_back(std::mem::take(&mut self.cur));
            self.since += Duration::from_secs(60);
        }
        self.cur = self.cur.saturating_add(n.min(u64::from(u32::MAX)) as u32);
    }

    fn list(&self) -> Vec<u32> {
        self.minutes.iter().copied().chain(std::iter::once(self.cur)).collect()
    }

    /// Les dix dernières minutes (la minute en cours comprise).
    fn recent(&self) -> u32 {
        self.minutes.iter().rev().take(9).fold(self.cur, |a, b| a.saturating_add(*b))
    }
}

/// Les mesures d'un point (une sortie, une entrée), telles qu'elles sont servies.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<ReadTiming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake: Option<WakeTiming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceTiming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<InputTiming>,
    /// Les glissements (images répétées, sautées, perdues) depuis le départ.
    pub slips: u64,
    /// Les dix dernières minutes.
    pub recent: u32,
    /// Par minute, la dernière heure (la minute en cours en dernier).
    pub history: Vec<u32>,
}

/// Ce que tient un fil média pour publier son [`Point`].
#[derive(Default)]
pub struct Recorder {
    pub wake: WakeMeter,
    history: History,
    /// Le total au dernier point (None : le premier point ne compte pas ce qui précède).
    total: Option<u64>,
    /// Les glissements d'avant la dernière remise à zéro des compteurs (un lecteur rouvert).
    base: u64,
}

impl Recorder {
    /// Le point de maintenant ; les glissements depuis le dernier vont dans l'historique.
    pub fn point(&mut self, read: Option<ReadTiming>, device: Option<DeviceTiming>, input: Option<InputTiming>) -> Point {
        let now = read.map_or(0, |r| r.slips()) + device.map_or(0, |d| d.slips()) + input.map_or(0, |i| i.slips());
        // Des compteurs repartis de zéro (la carte rouverte, un lecteur refait) : ce qui était
        // compté reste, rien n'est compté deux fois.
        if let Some(t) = self.total.filter(|t| now < *t) {
            self.base += t - now;
            self.total = Some(now);
        }
        self.history.add(now - self.total.unwrap_or(now));
        self.total = Some(now);
        Point { read, wake: Some(self.wake.snapshot()), device, input, slips: self.base + now, recent: self.history.recent(), history: self.history.list() }
    }
}

// ---------- La machine ----------

/// Le témoin de la machine : ce que vaut l'ordonnancement ici, quoi que fassent les flux.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    /// Le retard d'un réveil à échéance fixe (toutes les 10 ms), fil ordinaire puis fil temps
    /// réel (None : le temps réel n'est pas permis).
    pub normal: WakeTiming,
    pub realtime: Option<WakeTiming>,
    /// Le temps de processeur volé par l'hôte (une machine virtuelle), en % : la dernière
    /// seconde, et le plus haut de la dernière minute.
    pub steal_percent: Option<f64>,
    pub steal_max_percent: Option<f64>,
    /// La pente de l'heure du serveur (`CLOCK_TAI`) contre son horloge brute
    /// (`CLOCK_MONOTONIC_RAW`), en ppm : ce que chrony ou PTP corrigent ; elle bouge quand
    /// l'heure est rattrapée par glissement.
    pub clock_ppm: Option<f64>,
    /// Les sauts de l'heure (plus de 5 ms d'un coup) depuis le départ.
    pub clock_steps: u64,
    /// Les cœurs isolés du noyau (`isolcpus`), s'il y en a.
    pub isolated_cpus: String,
    /// La mémoire du Core est verrouillée (`mlockall`).
    pub memory_locked: bool,
}

static MACHINE: OnceLock<Mutex<Machine>> = OnceLock::new();

/// Le témoin, tel qu'il est maintenant.
pub fn machine() -> Machine {
    MACHINE.get().map(|m| m.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
}

fn clock_ns(clock: libc::clockid_t) -> i128 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY : `ts` est rempli par clock_gettime.
    unsafe { libc::clock_gettime(clock, &mut ts) };
    ts.tv_sec as i128 * 1_000_000_000 + ts.tv_nsec as i128
}

/// L'heure TAI du système (celle de MXL), en ns.
pub fn tai_ns() -> i128 {
    clock_ns(libc::CLOCK_TAI)
}

/// (volé, total) de la première ligne de `/proc/stat`, en tics.
fn steal(stat: &str) -> Option<(u64, u64)> {
    let v: Vec<u64> = stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    (v.len() >= 8).then(|| (v[7], v.iter().take(8).sum()))
}

/// Lance le témoin (une fois) : deux fils qui dorment 10 ms à échéance fixe, l'un ordinaire,
/// l'autre en temps réel si c'est permis, et un relevé par seconde.
pub fn start_witness() {
    if MACHINE.set(Mutex::new(Machine::default())).is_err() {
        return;
    }
    const PERIOD: Duration = Duration::from_millis(10);
    let spawn = |realtime: bool| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<WakeTiming>(1);
        let name = if realtime { "witness-rt" } else { "witness" };
        let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
            let mut meter = WakeMeter::default();
            if realtime {
                meter.realtime = super::rt::realtime_quiet(super::rt::WITNESS_PRIORITY);
                if !meter.realtime {
                    return;
                }
            }
            let mut due = super::rt::mono_ns() + PERIOD.as_nanos() as u64;
            let mut told = Instant::now();
            loop {
                super::rt::sleep_until_ns(due);
                let now = super::rt::mono_ns();
                meter.note(Duration::from_nanos(now.saturating_sub(due)), PERIOD);
                due += PERIOD.as_nanos() as u64;
                // Après un long arrêt (la machine suspendue) : on repart de maintenant.
                if now > due + 1_000_000_000 {
                    due = now + PERIOD.as_nanos() as u64;
                }
                if told.elapsed() >= Duration::from_secs(1) {
                    told = Instant::now();
                    let _ = tx.try_send(meter.snapshot());
                }
            }
        });
        rx
    };
    let (normal, realtime) = (spawn(false), spawn(true));
    let _ = std::thread::Builder::new().name("witness-clock".into()).spawn(move || {
        let mut drift = Drift::default();
        let mut steals: VecDeque<f64> = VecDeque::new();
        let mut last_steal: Option<(u64, u64)> = None;
        let mut last_clock: Option<(i128, i128)> = None;
        let mut steps = 0u64;
        let isolated = std::fs::read_to_string("/sys/devices/system/cpu/isolated").map(|s| s.trim().to_string()).unwrap_or_default();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let (tai, raw) = (tai_ns(), clock_ns(libc::CLOCK_MONOTONIC_RAW));
            if let Some((t0, r0)) = last_clock {
                if ((tai - t0) - (raw - r0)).abs() > 5_000_000 {
                    steps += 1;
                }
            }
            last_clock = Some((tai, raw));
            drift.note(tai, raw);
            let now = std::fs::read_to_string("/proc/stat").ok().and_then(|s| steal(&s));
            let pct = match (last_steal, now) {
                (Some((s0, t0)), Some((s1, t1))) if t1 > t0 => Some(((s1 - s0.min(s1)) as f64 / (t1 - t0) as f64 * 1000.0).round() / 10.0),
                _ => None,
            };
            last_steal = now;
            if let Some(p) = pct {
                if steals.len() == WINDOW_S {
                    steals.pop_front();
                }
                steals.push_back(p);
            }
            let Some(m) = MACHINE.get() else { return };
            let mut m = m.lock().unwrap_or_else(|e| e.into_inner());
            if let Ok(w) = normal.try_recv() {
                m.normal = w;
            }
            if let Ok(w) = realtime.try_recv() {
                m.realtime = Some(w);
            }
            m.steal_percent = pct;
            m.steal_max_percent = steals.iter().copied().reduce(f64::max);
            m.clock_ppm = drift.ppm();
            m.clock_steps = steps;
            m.isolated_cpus = isolated.clone();
            m.memory_locked = super::rt::memory_locked();
        }
    });
}

// ---------- Tout rassemblé ----------

/// Un point de mesure, nommé.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// `sdi-out`, `sdi-in`, `ndi-out`, `ndi-in`, `stream-out`, `pattern`.
    pub kind: &'static str,
    /// `<carte>/<n>`, l'identifiant de la destination, la clé de la source.
    pub id: String,
    /// « 1080i50 ».
    pub format: Option<String>,
    #[serde(flatten)]
    pub point: Point,
}

/// Tous les points de mesure des fils en marche.
pub fn rows(s: &crate::state::AppState) -> Vec<Row> {
    let mut out = Vec::new();
    for o in s.playouts.list() {
        if let Some(p) = o.fluidity {
            out.push(Row { kind: "sdi-out", id: format!("{}/{}", o.card, o.connector), format: o.format, point: p });
        }
    }
    for i in s.captures.list() {
        if let Some(p) = i.fluidity {
            out.push(Row { kind: "sdi-in", id: format!("{}/{}", i.card, i.connector), format: i.format, point: p });
        }
    }
    for o in s.ndi_outputs.list() {
        if let Some(p) = o.fluidity {
            out.push(Row { kind: "ndi-out", id: o.id, format: o.format, point: p });
        }
    }
    for (key, st) in s.ondemand.statuses() {
        if let Some(p) = st.fluidity {
            out.push(Row { kind: "ndi-in", id: key, format: st.format, point: p });
        }
    }
    for (id, format, p) in s.streams.fluidity() {
        out.push(Row { kind: "stream-out", id, format, point: p });
    }
    for (id, format, p) in s.patterns.fluidity() {
        out.push(Row { kind: "pattern", id, format, point: p });
    }
    out.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
    out
}

/// Ce qui ne va pas dans un point, pour une alerte : (clé, texte français, texte anglais).
pub fn faults(r: &Row) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    if r.point.recent > SLIPS_ALERT {
        let n = r.point.recent;
        out.push((
            "slips",
            format!("{n} images répétées, sautées ou perdues en dix minutes"),
            format!("{n} pictures repeated, skipped or lost in ten minutes"),
        ));
    }
    if let Some(d) = r.point.device.and_then(|d| d.drift_ppm).filter(|d| d.abs() > DRIFT_ALERT_PPM) {
        out.push((
            "drift",
            format!("la sortie dérive de {d:.1} ppm contre l'heure du serveur (REF et PTP du même générateur ?)").replace('.', ","),
            format!("the output drifts {d:.1} ppm against the server time (REF and PTP from the same generator?)"),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wake_meter_gives_the_maximum_the_centile_and_the_bins() {
        let mut m = WakeMeter::default();
        let p = Duration::from_millis(20);
        // 990 réveils à l'heure (30 µs), 8 à 3 ms, un à 12 ms, un à 45 ms (plus de deux périodes).
        for _ in 0..990 {
            m.note(Duration::from_micros(30), p);
        }
        for _ in 0..8 {
            m.note(Duration::from_millis(3), p);
        }
        m.note(Duration::from_millis(12), p);
        m.note(Duration::from_millis(45), p);
        let w = m.snapshot();
        assert_eq!(w.max_us, 45_000);
        // Le 990e sur 1000 est encore à l'heure : la borne de sa case.
        assert_eq!(w.p99_us, 50);
        assert_eq!(w.bins, [998, 0, 1, 0, 1]);
        assert_eq!(w.over, 1);
        // Un fil en retard une fois sur dix : le centile le dit.
        let mut m = WakeMeter::default();
        for k in 0..100 {
            m.note(Duration::from_micros(if k % 10 == 0 { 7_000 } else { 80 }), p);
        }
        assert_eq!(m.snapshot().p99_us, 7_000);
        assert_eq!(WakeMeter::default().snapshot(), WakeTiming::default());
    }

    #[test]
    fn the_drift_of_a_clock_is_its_slope_against_the_server_time() {
        // Une carte 12 ppm plus rapide que l'heure, relevée chaque seconde avec 20 µs de bruit.
        let mut d = Drift::default();
        for k in 0..90i128 {
            d.at = None;
            let noise = (k * 7919 % 41 - 20) * 1_000;
            d.note(k * 1_000_012_000 + noise, 5_000_000_000_000 + k * 1_000_000_000);
            if k < 20 {
                assert_eq!(d.ppm(), None, "second {k}");
            }
        }
        let ppm = d.ppm().unwrap();
        assert!((ppm - 12.0).abs() < 0.5, "{ppm}");
        // L'heure saute d'une seconde : la mesure repart.
        d.at = None;
        d.note(91 * 1_000_012_000, 5_000_000_000_000 + 92 * 1_000_000_000);
        assert_eq!(d.ppm(), None);
        // Deux horloges asservies : nulle.
        let mut d = Drift::default();
        for k in 0..60i128 {
            d.at = None;
            d.note(k * 1_000_000_000, k * 1_000_000_000);
        }
        assert_eq!(d.ppm(), Some(0.0));
    }

    #[test]
    fn a_point_counts_the_slips_and_keeps_them_by_minute() {
        let mut r = Recorder::default();
        let read = |repeated, skipped| Some(ReadTiming { repeated, skipped, ..ReadTiming::default() });
        // Le premier point : ce qui précède n'est pas un glissement de maintenant.
        let p = r.point(read(4, 1), None, None);
        assert_eq!((p.slips, p.recent, p.history.as_slice()), (5, 0, &[0][..]));
        let p = r.point(read(5, 1), Some(DeviceTiming { late: 2, ..DeviceTiming::default() }), None);
        assert_eq!((p.slips, p.recent), (8, 3));
        // Une minute plus tard : une case de plus, les dix dernières minutes sommées.
        r.history.since -= Duration::from_secs(61);
        let p = r.point(read(5, 2), Some(DeviceTiming { late: 2, ..DeviceTiming::default() }), None);
        assert_eq!((p.recent, p.history.as_slice()), (4, &[3, 1][..]));
        // La carte rouverte (ses compteurs repartent de zéro) : rien de négatif, le total reste.
        let p = r.point(read(5, 2), None, None);
        assert_eq!((p.slips, p.recent), (9, 4));
        // Au-delà du seuil : une alerte.
        let row = |point: Point| Row { kind: "sdi-out", id: "c/1".into(), format: None, point };
        assert!(faults(&row(p.clone())).is_empty());
        let mut q = p.clone();
        q.recent = SLIPS_ALERT + 1;
        q.device = Some(DeviceTiming { drift_ppm: Some(-12.34), ..DeviceTiming::default() });
        let f = faults(&row(q));
        assert_eq!(f.iter().map(|x| x.0).collect::<Vec<_>>(), ["slips", "drift"]);
        assert!(f[1].1.contains("-12,3 ppm"), "{}", f[1].1);
    }

    #[test]
    fn extremes_and_steal_are_read() {
        let mut q = Extreme::min();
        assert_eq!(q.get(), None);
        for v in [3, 4, 1, 3] {
            q.note(v);
        }
        assert_eq!(q.get(), Some(1));
        let mut q = Extreme::max();
        for v in [3, 8, 1] {
            q.note(v);
        }
        assert_eq!(q.get(), Some(8));
        assert_eq!(steal("cpu  100 0 50 800 10 0 5 35 0 0\ncpu0 1 2 3\n"), Some((35, 1000)));
        assert_eq!(steal("intr 1 2 3"), None);
    }
}
