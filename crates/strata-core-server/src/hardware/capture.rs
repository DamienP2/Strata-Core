//! Les entrées SDI captées par le Core et partagées entre les applis (`strata-share`).
//!
//! Le pilote DeckLink ne laisse ouvrir une entrée qu'à un programme : le Core capte une fois
//! chaque connecteur réglé sur « Entrée » d'une carte présente, et publie ses images dans
//! `/dev/shm/strata-sdi-<carte>-<n>`. Les applis les lisent avec `strata_share::Reader`.
//!
//! - Tenu en accord avec les réglages : une entrée qui apparaît est ouverte, une entrée retirée
//!   (ou une carte enlevée) est fermée ; vérifié à chaque changement et toutes les 5 s.
//! - Une capture par fil d'exécution. Le partage existe dès le début (« pas encore de signal »),
//!   et une entrée qui ne s'ouvre pas est réessayée toutes les 5 s.
//! - Cartes simulées (`STRATA_FAKE_DECKLINK`) : une mire animée 720p25, différente par entrée.
//! - L'aperçu des réglages lit le partage comme une appli, sans s'inscrire.
//! - Avec MXL (`libmxl.so` présente) : chaque entrée est un flux MXL v210 (`sdi/<carte>/<n>`) au
//!   lieu du partage `strata-share` ; c'est ce que lisent les applis.
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_share::{Format, FrameInfo, Timecode, Writer, UHD_UYVY};

use super::{decklink, Function, HardwareConfig};

/// Une entrée à capter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub card: String,
    /// SDI n (numéro logiciel).
    pub connector: u32,
    /// L'appareil Desktop Video ; None : simulé.
    pub device: Option<u32>,
    /// Simulée : la cadence et le timecode maison que suit la mire.
    pub pattern: Option<Pattern>,
}

/// Ce que suit la mire d'une entrée simulée : comme une caméra calée sur la maison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub house: strata_core::timecode::HouseClock,
    pub timezone: String,
    pub tai_offset: u32,
}

/// Les entrées à capter d'après les réglages et les cartes présentes.
/// `listen` (avec MXL : `writing` dit qui écrit un flux) : les connecteurs libres écoutent aussi
/// (un signal qui arrive en fait une entrée) — une sortie qui n'envoie rien, pas coupée ; pas sur
/// des cartes simulées (leur mire est toujours là), ni la sortie d'une paire.
pub fn wanted(
    cfg: &HardwareConfig,
    detected: &[decklink::DetectedCard],
    simulated: bool,
    timezone: &str,
    listen: Option<&dyn Fn(&str) -> bool>,
) -> Vec<Wanted> {
    let pattern = simulated.then(|| Pattern { house: cfg.clock.house.clone(), timezone: timezone.to_string(), tai_offset: cfg.ptp.tai_offset });
    let mut out = Vec::new();
    for c in &cfg.cards {
        let Some(d) = detected.iter().find(|d| d.id == c.id) else { continue };
        for (i, k) in c.connectors.iter().enumerate() {
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            let free = listen.is_some_and(|w| !simulated && !d.paired.get(i).copied().unwrap_or(false) && super::listening(c, i, w));
            if (k.function != Function::Input && !free) || port == decklink::Port::Out {
                continue;
            }
            let Some(&device) = d.devices.get(i) else { continue };
            out.push(Wanted { card: c.id.clone(), connector: i as u32 + 1, device: (!simulated).then_some(device), pattern: pattern.clone() });
        }
    }
    out
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CaptureState {
    #[default]
    Opening,
    Capturing,
    Error,
    /// Coupée (Sources) : pas captée.
    Off,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReaderApp {
    pub app: String,
    pub pid: u32,
    /// Le nom de l'appli installée de ce nom (rempli par l'API).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Où en est une entrée.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub card: String,
    pub connector: u32,
    pub simulated: bool,
    pub state: CaptureState,
    pub error: Option<String>,
    /// Un signal arrive (None : rien reçu encore).
    pub signal: Option<bool>,
    /// « 1080i50 ».
    pub format: Option<String>,
    /// Images par seconde, mesurées.
    pub fps: f64,
    pub frames: u64,
    pub timecode: Option<String>,
    /// Les applis qui la lisent.
    pub readers: Vec<ReaderApp>,
    /// Le fichier du partage (sans MXL).
    pub share: PathBuf,
    /// Le flux MXL de l'entrée (avec MXL).
    pub mxl_flow: Option<String>,
    /// Son synchronisme, mesuré sur l'horloge matérielle de la carte (une vraie carte).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing: Option<SyncTiming>,
    /// Les mesures de fluidité de l'entrée (images perdues par le fil, jetées ou laissées vides
    /// par le synchroniseur, gigue du fil), refaites chaque seconde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluidity: Option<super::fluidity::Point>,
}

/// Le synchronisme d'une entrée : où arrivent ses images par rapport à la grille de la REF (celle
/// des sorties de la carte calées dessus), et si elles y restent.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncTiming {
    /// Synchrone de la REF (sa phase ne bouge pas) ; None : pas de repère (aucune sortie de la
    /// carte calée sur la REF), ou pas encore assez mesuré.
    pub synchronous: Option<bool>,
    /// `ref` : mesurée contre la grille de la REF ; `card` : contre l'horloge de la carte.
    pub against: &'static str,
    /// L'écart de ses images à la grille de la REF (µs ; positif : en retard), et en lignes.
    pub phase_us: Option<f64>,
    pub phase_lines: Option<f64>,
    /// Sa dérive (ppm) : nulle pour une source synchrone.
    pub drift_ppm: Option<f64>,
    /// Le plus grand écart d'une image à la période, sur la dernière seconde (µs).
    pub jitter_us: i64,
    /// Images que la carte a sautées depuis l'ouverture.
    pub skipped: u64,
}

/// Les lignes d'une image entière (pour la phase en lignes).
fn total_lines(height: u32) -> f64 {
    match height {
        2160 => 2250.0,
        1080 => 1125.0,
        720 => 750.0,
        576 => 625.0,
        480 | 486 => 525.0,
        h => h as f64 * 1.04,
    }
}

/// La mesure du synchronisme, refaite chaque seconde sur les 10 dernières.
#[derive(Default)]
struct SyncMeter {
    /// (horloge de la carte, images, phase dépliée) de chaque seconde.
    history: std::collections::VecDeque<(i64, u64, Option<f64>)>,
    last_phase: Option<f64>,
    unwrap: f64,
    at: Option<Instant>,
}

impl SyncMeter {
    /// `period` : la durée exacte d'une image (µs) ; `grid` : la grille de la REF sur la carte.
    fn update(&mut self, t: strata_decklink::InputTiming, period: f64, height: u32, grid: Option<(i64, i64)>) -> Option<SyncTiming> {
        if self.at.is_some_and(|a| a.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        self.at = Some(Instant::now());
        // La phase : où tombe l'image dans la grille de la REF, ramenée à ±½ image.
        let grid = grid.filter(|(_, per)| (*per as f64 - period).abs() < 2.0);
        let phase = grid.map(|(start, _)| {
            let p = (t.last_us - start) as f64 % period;
            let p = if p < 0.0 { p + period } else { p };
            if p > period / 2.0 {
                p - period
            } else {
                p
            }
        });
        // Dépliée : une source qui dérive fait un tour d'image sans saut.
        let unwrapped = phase.map(|p| {
            if let Some(prev) = self.last_phase {
                let d = p - prev;
                if d > period / 2.0 {
                    self.unwrap -= period;
                } else if d < -period / 2.0 {
                    self.unwrap += period;
                }
            }
            self.last_phase = Some(p);
            p + self.unwrap
        });
        if phase.is_none() {
            self.last_phase = None;
            self.unwrap = 0.0;
        }
        self.history.push_back((t.last_us, t.frames, unwrapped));
        while self.history.len() > 11 {
            self.history.pop_front();
        }
        let (t0, n0, ph0) = *self.history.front()?;
        let dt = (t.last_us - t0) as f64;
        let enough = dt >= 4e6;
        let drift = if let (Some(a), Some(b), true) = (ph0, unwrapped, enough) {
            Some((b - a) / dt * 1e6)
        } else if enough && t.frames > n0 && grid.is_none() {
            // Sans repère : contre l'horloge de la carte (la durée mesurée de ses images).
            Some((dt / ((t.frames - n0) as f64 * period) - 1.0) * 1e6)
        } else {
            None
        };
        let line = period / total_lines(height);
        let round = |v: f64, k: f64| (v * k).round() / k;
        Some(SyncTiming {
            synchronous: if grid.is_some() { drift.map(|d| d.abs() < 1.0) } else { None },
            against: if grid.is_some() { "ref" } else { "card" },
            phase_us: phase.map(|p| round(p, 10.0)),
            phase_lines: phase.map(|p| round(p / line, 10.0)),
            drift_ppm: drift.map(|d| round(d, 100.0)),
            jitter_us: t.worst_gap_us,
            skipped: t.skipped,
        })
    }
}

struct Running {
    wanted: Wanted,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    fn halt(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Les captures en cours.
#[derive(Default)]
pub struct Captures {
    running: Mutex<HashMap<(String, u32), Running>>,
    mxl: Mutex<Option<Arc<strata_mxl::Mxl>>>,
}

impl Captures {
    /// MXL, s'il est là : les entrées ouvertes ensuite sont des flux MXL.
    pub fn set_mxl(&self, mxl: Option<Arc<strata_mxl::Mxl>>) {
        *self.mxl.lock().unwrap_or_else(|e| e.into_inner()) = mxl;
    }

    /// Ouvre les entrées voulues, ferme les autres (bloquant : attend la fin des fils fermés).
    pub fn reconcile(&self, wanted: Vec<Wanted>) {
        let mut stopped = Vec::new();
        {
            let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<_> = run.keys().cloned().collect();
            for k in keys {
                if !wanted.iter().any(|w| run[&k].wanted == *w) {
                    stopped.push(run.remove(&k).unwrap());
                }
            }
        }
        // D'abord fermées (hors du verrou) : une entrée changée libère la carte avant d'être
        // rouverte.
        for r in stopped {
            tracing::info!("fin de la capture de SDI {} de la carte {}", r.wanted.connector, r.wanted.card);
            r.halt();
        }
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        for w in wanted {
            let key = (w.card.clone(), w.connector);
            if run.contains_key(&key) {
                continue;
            }
            tracing::info!("capture de SDI {} de la carte {}{}", w.connector, w.card, if w.device.is_none() { " (simulée)" } else { "" });
            let mxl = self.mxl.lock().unwrap_or_else(|e| e.into_inner()).clone();
            run.insert(key, start(w, mxl));
        }
    }

    pub fn stop_all(&self) {
        self.reconcile(Vec::new());
    }

    /// L'état de chaque entrée captée.
    pub fn list(&self) -> Vec<Status> {
        let run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<Status> = run.values().map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone()).collect();
        v.sort_by(|a, b| (&a.card, a.connector).cmp(&(&b.card, b.connector)));
        v
    }

    /// Le fichier du partage d'une entrée captée (sans MXL).
    pub fn share_of(&self, card: &str, connector: u32) -> Option<PathBuf> {
        let run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let s = run.get(&(card.to_string(), connector))?.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        s.mxl_flow.is_none().then_some(s.share)
    }

    /// Le flux MXL d'une entrée captée.
    pub fn mxl_flow_of(&self, card: &str, connector: u32) -> Option<String> {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(card.to_string(), connector))
            .and_then(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).mxl_flow.clone())
    }
}

impl Drop for Captures {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Où va chaque image : le flux MXL de l'entrée, ou son partage `strata-share`.
pub(crate) enum Sink {
    Share(Writer),
    Mxl {
        mxl: Arc<strata_mxl::Mxl>,
        id: strata_mxl::Uuid,
        label: String,
        writer: Option<strata_mxl::VideoWriter>,
        published: u64,
        /// Le son de l'entrée (`sdi/<carte>/<n>/audio`), créé au premier son reçu.
        audio_id: strata_mxl::Uuid,
        audio: Option<strata_mxl::AudioWriter>,
    },
}

impl Sink {
    /// L'heure de MXL (ns) : l'instant d'une image capturée, lu dès son arrivée.
    pub(crate) fn now_ns(&self) -> Option<u64> {
        match self {
            Sink::Mxl { mxl, .. } => Some(mxl.now_ns()),
            Sink::Share(_) => None,
        }
    }

    /// Une image UYVY ; en MXL, posée à l'index de son instant `captured` (l'heure de MXL à son
    /// arrivée, [`Self::now_ns`]) s'il est donné.
    pub(crate) fn publish(&mut self, info: &FrameInfo, data: &[u8], captured: Option<u64>) -> Result<(), String> {
        match self {
            Sink::Share(w) => w.publish(info, data).map(|_| ()).map_err(|e| e.to_string()),
            Sink::Mxl { mxl, id, label, writer, published, .. } => {
                let v = strata_mxl::Video { width: info.width, height: info.height, rate: info.rate, interlaced: info.interlaced };
                // Un autre format (le signal a changé) : le flux est recréé.
                if writer.as_ref().is_none_or(|w| w.video() != v) {
                    *writer = None;
                    *writer = Some(mxl.video_writer(*id, label, &v)?);
                }
                let w = writer.as_mut().unwrap();
                match captured {
                    // Jetée (elle aurait été posée en avance sur son instant : la source va plus
                    // vite que l'heure) : comptée par l'écrivain (`VideoWriter::dropped`).
                    Some(t) => {
                        if !w.write_uyvy_at(data, info.stride as usize, w.index_at(t))? {
                            return Ok(());
                        }
                    }
                    None => w.write_uyvy(data, info.stride as usize)?,
                }
                *published += 1;
                Ok(())
            }
        }
    }

    /// Une image v210 (10 bits, `stride` octets par ligne), telle que la carte la donne : copiée
    /// dans MXL, sans conversion. Sans MXL (le partage, en 8 bits), elle est convertie.
    pub(crate) fn publish_v210(&mut self, info: &FrameInfo, data: &[u8], stride: usize, captured: Option<u64>) -> Result<(), String> {
        match self {
            Sink::Mxl { mxl, id, label, writer, published, .. } => {
                let v = strata_mxl::Video { width: info.width, height: info.height, rate: info.rate, interlaced: info.interlaced };
                if writer.as_ref().is_none_or(|w| w.video() != v) {
                    *writer = None;
                    *writer = Some(mxl.video_writer(*id, label, &v)?);
                }
                let w = writer.as_mut().unwrap();
                match captured {
                    Some(t) => {
                        if !w.write_v210_at(data, stride, w.index_at(t))? {
                            return Ok(());
                        }
                    }
                    None => w.write_v210(data, stride)?,
                }
                *published += 1;
                Ok(())
            }
            Sink::Share(sw) => {
                // Convertie directement dans la case du partage (pas d'image intermédiaire).
                let (w, h) = (info.width as usize, info.height as usize);
                let uyvy = FrameInfo { stride: info.width * 2, ..*info };
                sw.publish_with(&uyvy, w * 2 * h, |dst| {
                    for y in 0..h {
                        if let Some(src) = data.get(y * stride..(y + 1) * stride) {
                            strata_mxl::v210_to_uyvy(src, &mut dst[y * w * 2..(y + 1) * w * 2], w);
                        }
                    }
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
            }
        }
    }

    /// Le son arrivé avec la dernière image (entrelacé, `channels` canaux) : posé en MXL pour
    /// finir avec le son de cette image (`last` : ses échantillons), calé sur elle.
    pub(crate) fn publish_audio(&mut self, pcm: &[f32], channels: usize, last: usize) -> Result<(), String> {
        let Sink::Mxl { mxl, audio_id, label, writer, audio, .. } = self else { return Ok(()) };
        if channels == 0 || pcm.is_empty() {
            return Ok(());
        }
        if audio.as_ref().is_none_or(|a| a.channels() != channels) {
            *audio = None;
            *audio = Some(mxl.audio_writer(*audio_id, label, channels as u32)?);
        }
        let a = audio.as_mut().unwrap();
        let total = pcm.len() / channels;
        match writer.as_ref().and_then(|w| w.last_frame_audio_index()) {
            Some(at) => a.write_at((at + last as u64).saturating_sub(total as u64), pcm),
            None => a.write_interleaved(pcm),
        }
    }

    /// Ce que le synchroniseur de l'écrivain MXL a fait : (images jetées, images laissées vides,
    /// avance sur le grain de maintenant).
    fn placed(&self) -> Option<(u64, u64, i64)> {
        match self {
            Sink::Mxl { writer: Some(w), .. } => Some((w.dropped(), w.holes(), w.ahead())),
            _ => None,
        }
    }

    fn set_signal(&self, signal: Option<bool>) {
        if let Sink::Share(w) = self {
            w.set_signal(signal);
        }
    }

    fn beat(&self) {
        if let Sink::Share(w) = self {
            w.beat();
        }
    }

    fn published(&self) -> u64 {
        match self {
            Sink::Share(w) => w.published(),
            Sink::Mxl { published, .. } => *published,
        }
    }

    fn readers(&self) -> Vec<strata_share::ReaderInfo> {
        match self {
            Sink::Share(w) => w.readers(),
            Sink::Mxl { .. } => Vec::new(),
        }
    }
}

fn start(w: Wanted, mxl: Option<Arc<strata_mxl::Mxl>>) -> Running {
    let share = strata_share::sdi_path(&w.card, w.connector);
    let flow = mxl.as_ref().map(|_| strata_mxl::flow_id(&format!("sdi/{}/{}", w.card, w.connector)));
    let status = Arc::new(Mutex::new(Status {
        card: w.card.clone(),
        connector: w.connector,
        simulated: w.device.is_none(),
        share: share.clone(),
        mxl_flow: flow.map(|f| f.to_string()),
        ..Status::default()
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let (w, status, stop) = (w.clone(), status.clone(), stop.clone());
        std::thread::Builder::new()
            .name(format!("sdi-{}", w.connector))
            .spawn(move || {
                let _use = crate::sources::usage::this_thread(&format!("sdi/{}/{}", w.card, w.connector));
                let _busy = super::MediaBusy::hold();
                let fail = |e: String| {
                    let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
                    s.state = CaptureState::Error;
                    s.error = Some(e);
                };
                let mut writer = match (mxl, flow) {
                    (Some(mxl), Some(id)) => Sink::Mxl {
                        mxl,
                        id,
                        label: format!("SDI {} ({})", w.connector, w.card),
                        writer: None,
                        published: 0,
                        audio_id: strata_mxl::flow_id(&format!("sdi/{}/{}/audio", w.card, w.connector)),
                        audio: None,
                    },
                    // Le partage d'abord : les applis voient l'entrée même sans signal.
                    _ => loop {
                        match Writer::create(&share, 3, UHD_UYVY) {
                            Ok(wr) => break Sink::Share(wr),
                            Err(e) => fail(format!("cannot share the input ({}): {e}", share.display())),
                        }
                        if pause(&stop, Duration::from_secs(5)) {
                            return;
                        }
                    },
                };
                match (w.device, &w.pattern) {
                    (Some(device), _) => {
                        // Un fil qui sert la carte à chaque image : en temps réel.
                        let realtime = super::rt::realtime(super::rt::CARD_PRIORITY);
                        capture(&mut writer, device, &stop, &status, realtime)
                    }
                    (None, Some(p)) => simulate(&mut writer, w.connector, p, &stop, &status),
                    (None, None) => {
                        simulate(&mut writer, w.connector, &Pattern { house: Default::default(), timezone: "UTC".into(), tai_offset: 37 }, &stop, &status)
                    }
                }
            })
            .ok()
    };
    Running { wanted: w, stop, status, thread }
}

/// Attend `d` (ou l'arrêt) : vrai si l'arrêt est demandé.
fn pause(stop: &AtomicBool, d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    stop.load(Ordering::Relaxed)
}

/// Les images par seconde, et les lecteurs, mis à jour chaque seconde.
struct Meter {
    since: Instant,
    frames: u64,
}

impl Meter {
    fn new() -> Self {
        Meter { since: Instant::now(), frames: 0 }
    }

    fn tick(&mut self, got: bool, writer: &Sink, status: &Mutex<Status>, update: impl FnOnce(&mut Status)) {
        self.frames += got as u64;
        let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
        update(&mut s);
        s.frames = writer.published();
        let dt = self.since.elapsed();
        if dt >= Duration::from_secs(1) {
            s.fps = (self.frames as f64 / dt.as_secs_f64() * 100.0).round() / 100.0;
            s.readers = writer.readers().into_iter().map(|r| ReaderApp { app: r.app, pid: r.pid, name: None }).collect();
            *self = Meter::new();
        }
    }
}

pub fn tc_text(t: &Timecode) -> String {
    format!("{:02}:{:02}:{:02}{}{:02}", t.hours, t.minutes, t.seconds, if t.drop_frame { ';' } else { ':' }, t.frames)
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// L'instant de chaque image captée sur l'heure du serveur, d'après son horodatage matériel.
///
/// L'horloge de la carte date chaque image à la microseconde ; l'instant où le pilote nous la
/// remet, lui, dépend de l'ordonnancement. L'écart entre les deux (heure du serveur à l'arrivée −
/// horodatage) a un plancher : celui des images remises sans attendre. On le suit (le plus petit
/// vu, qui remonte de 200 ppm par image pour suivre la dérive de la carte), et l'instant d'une
/// image est son horodatage plus ce plancher : régulier, jamais après son arrivée.
#[derive(Default)]
struct Stamps {
    /// Heure du serveur − horloge de la carte (ns), au plancher.
    offset: Option<i64>,
}

impl Stamps {
    fn stamp(&mut self, hardware_us: Option<i64>, arrived_tai_ns: u64, period_ns: u64) -> u64 {
        let Some(hw) = hardware_us else { return arrived_tai_ns };
        let sample = arrived_tai_ns as i64 - hw * 1000;
        let offset = match self.offset {
            // Plus d'une seconde d'écart : l'heure a sauté, ou la carte a repris : on repart.
            Some(o) if (sample - o).abs() < 1_000_000_000 => (o + (period_ns / 5000) as i64).min(sample),
            _ => sample,
        };
        self.offset = Some(offset);
        (hw * 1000 + offset).max(0) as u64
    }
}

/// Une vraie entrée DeckLink.
fn capture(writer: &mut Sink, device: u32, stop: &AtomicBool, status: &Mutex<Status>, realtime: bool) {
    let card = status.lock().unwrap_or_else(|e| e.into_inner()).card.clone();
    while !stop.load(Ordering::Relaxed) {
        // 1080i50 par défaut ; une carte qui détecte le format suit le signal d'elle-même.
        let input = match strata_decklink::InputHandle::open(device, 1920, 1080, (25, 1), true) {
            Ok(h) => h,
            Err(e) => {
                let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
                s.state = CaptureState::Error;
                s.error = Some(format!("cannot open the input: {e}"));
                drop(s);
                writer.beat();
                if pause(stop, Duration::from_secs(5)) {
                    return;
                }
                continue;
            }
        };
        {
            let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
            s.state = CaptureState::Capturing;
            s.error = None;
        }
        let mut buf = Vec::new();
        let mut seq = 0u64;
        let mut meter = Meter::new();
        let mut sync = SyncMeter::default();
        let mut refused: Option<String> = None;
        let (mut refused_count, mut refused_said) = (0u64, Instant::now());
        // Les mesures de fluidité : la gigue du fil (l'écart entre deux images prises, au-delà de
        // la période), la dérive de la source contre l'heure du serveur.
        let mut rec = super::fluidity::Recorder::default();
        let mut drift = super::fluidity::Drift::default();
        let mut told = Instant::now();
        let mut stamps = Stamps::default();
        let mut counted: Option<(i64, i128)> = None;
        let mut waiting = super::fluidity::Extreme::max();
        rec.wake.realtime = realtime;
        // Le son de chaque image, dans des tampons gardés (pas 120 Ko alloués par image).
        let (mut audio_raw, mut audio_pcm): (Vec<i32>, Vec<f32>) = (Vec::new(), Vec::new());
        while !stop.load(Ordering::Relaxed) {
            let mut got = false;
            if input.wait(seq, 200) {
                // Toutes les images en attente (la carte en garde quelques-unes : un fil réveillé
                // en retard n'en perd pas), chacune à son instant.
                let mut first = true;
                while let Some(t) = input.take(&mut buf, &mut seq) {
                    got = true;
                    let period_ns = 1_000_000_000 * input.current_mode().duration.max(1) as u64 / input.current_mode().timescale.max(1) as u64;
                    // L'instant de l'image sur l'heure de MXL : son horodatage matériel (la
                    // carte), ramené à l'heure du serveur ; sans lui, son arrivée dans le pilote.
                    let at = stamps.stamp(t.hardware_us, t.arrived_tai_ns, period_ns);
                    let captured = writer.now_ns().map(|_| at);
                    if std::mem::take(&mut first) {
                        // Le retard du fil : de l'arrivée de l'image dans le pilote à sa prise.
                        let late = (super::fluidity::tai_ns().max(0) as u64).saturating_sub(t.arrived_tai_ns);
                        rec.wake.note(Duration::from_nanos(late), Duration::from_nanos(period_ns));
                    }
                    waiting.note(t.waiting + 1);
                    let (w, h) = (t.width, t.height);
                    let m = input.current_mode();
                    let (num, den) = (m.timescale.max(1) as u64, m.duration.max(1) as u64);
                    let g = gcd(num, den).max(1);
                    let tc = t.timecode.map(|t| Timecode {
                        hours: t.hours,
                        minutes: t.minutes,
                        seconds: t.seconds,
                        frames: t.frames,
                        drop_frame: t.drop_frame,
                        field_mark: t.field_mark,
                    });
                    let info = FrameInfo {
                        width: w,
                        height: h,
                        stride: t.stride as u32,
                        format: Format::Uyvy,
                        rate: ((num / g) as u32, (den / g) as u32),
                        interlaced: m.interlaced(),
                        timecode: tc,
                    };
                    // 10 bits : copiée telle quelle dans MXL ; une carte qui ne donne que du 8 bits :
                    // convertie.
                    let published = match if t.v210 { writer.publish_v210(&info, &buf, t.stride, captured) } else { writer.publish(&info, &buf, captured) } {
                        Ok(_) => {
                            refused = None;
                            true
                        }
                        // Dit dans l'état (format que MXL ou le partage refuse…), pas avalé.
                        // Une fois par cause (les numéros d'image ôtés : sinon chaque image ferait
                        // une ligne de plus, 25 par seconde), puis le compte une fois par minute.
                        Err(e) => {
                            let why = format!("{} not shared: {e}", m.name);
                            let cause: String = why.chars().filter(|c| !c.is_ascii_digit()).collect();
                            let same = refused.as_deref().is_some_and(|r| r.chars().filter(|c| !c.is_ascii_digit()).eq(cause.chars()));
                            if !same {
                                tracing::warn!("{card} · SDI : {why}");
                                (refused_count, refused_said) = (0, Instant::now());
                            }
                            refused_count += 1;
                            if refused_said.elapsed() >= Duration::from_secs(60) {
                                tracing::warn!("{card} · SDI : toujours pas partagée, {refused_count} image(s) la dernière minute ({why})");
                                (refused_count, refused_said) = (0, Instant::now());
                            }
                            refused = Some(why);
                            false
                        }
                    };
                    // Le son embarqué de cette image, calé sur elle.
                    if let Some((ch, last)) = input.audio_into(&mut audio_raw, &mut audio_pcm) {
                        let _ = writer.publish_audio(&audio_pcm, ch, last);
                    }
                    // Son synchronisme (une fois par seconde).
                    let hw = input.timing();
                    // La dérive de la source contre l'heure du serveur : ses images comptées sur
                    // l'horloge de la carte (une image perdue par le fil compte quand même).
                    if let Some(hw_us) = t.hardware_us {
                        let k = match counted {
                            Some((prev, k)) => k + ((hw_us - prev) as f64 * 1000.0 / period_ns.max(1) as f64).round() as i128,
                            None => 0,
                        };
                        counted = Some((hw_us, k));
                        drift.note(k * period_ns as i128, at as i128);
                    }
                    let timing = hw.and_then(|tm| sync.update(tm, 1e6 * den as f64 / num as f64, h, super::decklink::ref_grid(&card)));
                    if !published {
                        // Reçue mais pas partagée : la page le dit quand même (le signal est là).
                        status.lock().unwrap_or_else(|e| e.into_inner()).format = Some(m.name.clone());
                    }
                    if published {
                        meter.tick(true, writer, status, |s| {
                            s.format = Some(m.name.clone());
                            s.timecode = tc.as_ref().map(tc_text);
                            if let Some(t) = timing {
                                s.timing = Some(t);
                            }
                        });
                    }
                }
            }
            if told.elapsed() >= Duration::from_secs(1) {
                told = Instant::now();
                let st = input.stats();
                let placed = writer.placed();
                let flow = super::fluidity::InputTiming {
                    lost: st.lost,
                    dropped: placed.map_or(0, |p| p.0),
                    holes: placed.map_or(0, |p| p.1),
                    repeated: 0,
                    queue: Some(st.waiting),
                    queue_max: waiting.get(),
                    ahead: placed.map(|p| p.2),
                    drift_ppm: drift.ppm(),
                };
                let p = rec.point(None, None, Some(flow));
                status.lock().unwrap_or_else(|e| e.into_inner()).fluidity = Some(p);
            }
            let signal = input.signal();
            writer.set_signal(signal);
            meter.tick(false, writer, status, |s| {
                s.signal = signal;
                if signal == Some(false) {
                    s.fps = 0.0;
                    s.timing = None;
                }
                if refused.is_some() || s.error.as_deref().is_some_and(|e| e.contains(" not shared: ")) {
                    s.error = refused.clone();
                }
            });
            // Sans signal, la carte réveille l'attente tout de suite : on patiente un peu plutôt
            // que de tourner à vide (un cœur entier par entrée débranchée).
            if !got && signal == Some(false) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

// ---------- La mire des cartes simulées ----------

const W: u32 = 1280;
const H: u32 = 720;

/// Les barres 75 % (BT.709, 8 bits) : Y, Cb, Cr.
const BARS: [(u8, u8, u8); 7] = [(180, 128, 128), (168, 44, 136), (145, 147, 44), (133, 63, 52), (63, 193, 204), (51, 109, 212), (28, 212, 120)];

fn put(buf: &mut [u8], x: u32, y: u32, (yy, cb, cr): (u8, u8, u8)) {
    // UYVY : Cb Y0 Cr Y1 pour deux pixels.
    let i = (y * W * 2 + (x & !1) * 2) as usize;
    buf[i] = cb;
    buf[i + 2] = cr;
    buf[i + 1 + 2 * (x & 1) as usize] = yy;
}

fn fill(buf: &mut [u8], x0: u32, y0: u32, w: u32, h: u32, c: (u8, u8, u8)) {
    for y in y0..(y0 + h).min(H) {
        for x in (x0 & !1)..(x0 + w).min(W) {
            put(buf, x, y, c);
        }
    }
}

/// Le fond : les barres, puis une bande noire ; le numéro de l'entrée en carrés blancs.
fn background(connector: u32) -> Vec<u8> {
    let mut b = vec![0u8; (W * H * 2) as usize];
    let bar = W.div_ceil(7);
    for (i, c) in BARS.iter().enumerate() {
        fill(&mut b, i as u32 * bar, 0, bar, H * 2 / 3, *c);
    }
    fill(&mut b, 0, H * 2 / 3, W, H / 3, (16, 128, 128));
    for k in 0..connector.min(16) {
        fill(&mut b, 40 + k * 44, H * 2 / 3 + 30, 30, 30, (235, 128, 128));
    }
    b
}

/// Le bip de la mire : -18 dBFS.
const TONE: f32 = 0.125_892_54;

fn simulate(writer: &mut Sink, connector: u32, p: &Pattern, stop: &AtomicBool, status: &Mutex<Status>) {
    use strata_core::timecode::{house_timecode, TcRate};
    let bg = background(connector);
    let mut frame = bg.clone();
    // Une caméra simulée en 720p25.
    let (num, den) = (25u64, 1u64);
    let period = Duration::from_nanos(1_000_000_000 * den / num);
    let format = "720p25".to_string();
    let start = Instant::now();
    let mut meter = Meter::new();
    {
        let mut s = status.lock().unwrap_or_else(|e| e.into_inner());
        s.state = CaptureState::Capturing;
        s.signal = Some(true);
        s.format = Some(format);
    }
    writer.set_signal(Some(true));
    let mut n = 0u64;
    let (mut acc, mut tone_n) = (0u64, 0u64);
    while !stop.load(Ordering::Relaxed) {
        // Une barre blanche qui traverse la bande noire, à une vitesse propre à l'entrée.
        frame.copy_from_slice(&bg);
        let speed = 6 + connector * 2;
        let x = ((n * speed as u64) % (W as u64 + 120)) as u32;
        fill(&mut frame, x.saturating_sub(120), H * 2 / 3 + 90, 120.min(x), H / 3 - 120, (235, 128, 128));
        // Le timecode maison, comme une caméra calée sur le leader.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128);
        let t = house_timecode(now, &p.house, TcRate::R25, &p.timezone, p.tai_offset);
        let tc = Timecode { hours: t.hours, minutes: t.minutes, seconds: t.seconds, frames: t.frames, drop_frame: t.drop_frame, field_mark: false };
        let info =
            FrameInfo { width: W, height: H, stride: W * 2, format: Format::Uyvy, rate: (num as u32, den as u32), interlaced: false, timecode: Some(tc) };
        let ok = writer.publish(&info, &frame, writer.now_ns()).is_ok();
        // Le son de la mire : un bip à 1 kHz, -18 dBFS, sur deux canaux (barres et bip).
        acc += 48_000 * den;
        let k = (acc / num) as usize;
        acc %= num;
        let pcm: Vec<f32> = (0..k)
            .flat_map(|i| {
                let v = TONE * (2.0 * std::f32::consts::PI * 1000.0 * ((tone_n + i as u64) % 48_000) as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect();
        tone_n += k as u64;
        let _ = writer.publish_audio(&pcm, 2, k);
        meter.tick(ok, writer, status, |s| s.timecode = Some(tc_text(&tc)));
        n += 1;
        let next = start + period * n as u32;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_secs(1) {
            // En retard d'une seconde (machine chargée) : on repart de maintenant.
            n = ((now - start).as_nanos() / period.as_nanos()) as u64;
        }
    }
}

// ---------- L'aperçu ----------

/// L'image la plus récente d'une entrée, réduite à `width` pixels au plus, en JPEG (essais ; les
/// aperçus passent par `preview.rs`).
#[cfg(test)]
fn preview(share: &std::path::Path, width: u32) -> Result<Vec<u8>, String> {
    let mut r = strata_share::Reader::observe(share).map_err(|e| format!("cannot read the input: {e}"))?;
    let mut buf = Vec::new();
    let f = r.latest(&mut buf).ok_or("no picture yet")?;
    jpeg(&buf, f.info.width, f.info.height, f.info.stride as usize, width)
}

/// Une image UYVY réduite à `width` pixels au plus, en JPEG.
pub fn jpeg(buf: &[u8], w: u32, h: u32, stride: usize, width: u32) -> Result<Vec<u8>, String> {
    if w < 2 || h < 2 || buf.len() < stride * h as usize {
        return Err("no picture yet".into());
    }
    let step = jpeg_step(w, width);
    encode(buf, w, h / step, stride, step, step)
}

/// Un pixel sur combien (en largeur comme en hauteur) pour un aperçu de `width` pixels.
pub fn jpeg_step(w: u32, width: u32) -> u32 {
    w.div_ceil(width.max(16)).max(1)
}

/// Un aperçu fait de lignes déjà choisies (une sur `jpeg_step`, à la suite dans `buf`) : seules
/// celles-là ont été converties.
pub fn jpeg_of_rows(buf: &[u8], w: u32, rows: u32, stride: usize, width: u32) -> Result<Vec<u8>, String> {
    if w < 2 || rows < 1 || buf.len() < stride * rows as usize {
        return Err("no picture yet".into());
    }
    encode(buf, w, rows, stride, jpeg_step(w, width), 1)
}

fn encode(buf: &[u8], w: u32, oh: u32, stride: usize, step: u32, row_step: u32) -> Result<Vec<u8>, String> {
    // Un pixel sur `step` (pair, pour garder Cb et Cr), pareil en hauteur.
    let ow = w / step;
    let mut rgb = Vec::with_capacity((ow * oh * 3) as usize);
    for oy in 0..oh {
        let row = &buf[(oy * row_step) as usize * stride..];
        for ox in 0..ow {
            // Une largeur impaire : la dernière paire de pixels reste dans la ligne.
            let x = ((ox * step) as usize).min((w as usize & !1).saturating_sub(1));
            let p = (x & !1) * 2;
            let (cb, y, cr) = (row[p] as f32 - 128.0, row[p + 1 + 2 * (x & 1)] as f32 - 16.0, row[p + 2] as f32 - 128.0);
            // BT.709, plage limitée.
            let yy = 1.164 * y;
            let px = [yy + 1.793 * cr, yy - 0.213 * cb - 0.533 * cr, yy + 2.112 * cb];
            rgb.extend(px.iter().map(|v| v.clamp(0.0, 255.0) as u8));
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 72).encode(&rgb, ow as u16, oh as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Une image v210 réduite à `width` pixels au plus, chaque pixel la moyenne de ceux qu'il remplace,
/// en RGB : (pixels, largeur, hauteur). En entrelacé, `buf` est la trame du haut seule : pas de
/// peigne sur ce qui bouge.
pub fn smooth_rgb(buf: &[u8], w: u32, h: u32, interlaced: bool, width: u32) -> (Vec<u8>, u32, u32) {
    let step = jpeg_step(w, width) as usize;
    let (w, h) = (w as usize & !1, h as usize);
    let (ow, oh) = (w / step, h / step);
    let stride = strata_mxl::v210_stride(w as u32);
    let mut line = vec![0u8; w * 2];
    let mut sum = vec![0u16; w * 2];
    let mut rgb = vec![0u8; ow * oh * 3];
    for (oy, out) in rgb.chunks_exact_mut(ow * 3).enumerate() {
        // Les lignes de `buf` que remplace celle-ci.
        let (from, to) = match (interlaced, step) {
            (false, _) => (oy * step, (oy + 1) * step),
            // Entre deux lignes de la trame : leur moyenne.
            (true, 1) => (oy / 2, oy / 2 + 1 + (oy & 1)),
            (true, _) => (oy * step / 2, ((oy + 1) * step / 2).max(oy * step / 2 + 1)),
        };
        sum.fill(0);
        let mut n = 0i32;
        for y in from..to.min(if interlaced { h / 2 } else { h }) {
            let Some(src) = buf.get(y * stride..(y + 1) * stride) else { break };
            strata_mxl::v210_to_uyvy(src, &mut line, w);
            sum.iter_mut().zip(&line).for_each(|(s, v)| *s += *v as u16);
            n += 1;
        }
        let n = n.max(1) * step as i32;
        for (ox, px) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let (mut y, mut cb, mut cr) = (0i32, 0i32, 0i32);
            for x in ox * step..(ox + 1) * step {
                let p = (x & !1) * 2;
                cb += sum[p] as i32;
                y += sum[p + 1 + 2 * (x & 1)] as i32;
                cr += sum[p + 2] as i32;
            }
            // BT.709, plage limitée, en 1/4096.
            let (y, cb, cr) = (4768 * (y - 16 * n), cb - 128 * n, cr - 128 * n);
            let to8 = |v: i32| ((v / n + 2048) >> 12).clamp(0, 255) as u8;
            px[0] = to8(y + 7344 * cr);
            px[1] = to8(y - 872 * cb - 2183 * cr);
            px[2] = to8(y + 8651 * cb);
        }
    }
    (rgb, ow as u32, oh as u32)
}

pub fn jpeg_rgb(rgb: &[u8], w: u32, h: u32, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(rgb.len() / 8);
    jpeg_encoder::Encoder::new(&mut out, quality).encode(rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod smooth_tests {
    use super::smooth_rgb;

    /// Du v210 fait d'un UYVY.
    fn v210(uyvy: &[u8], w: usize, h: usize) -> Vec<u8> {
        let stride = strata_mxl::v210_stride(w as u32);
        let mut out = vec![0u8; stride * h];
        for y in 0..h {
            strata_mxl::uyvy_to_v210(&uyvy[y * w * 2..(y + 1) * w * 2], &mut out[y * stride..(y + 1) * stride], w);
        }
        out
    }

    #[test]
    fn a_live_picture_is_the_average_of_the_pixels_it_replaces() {
        // Des lignes noires et blanches d'un pixel : gris partout une fois réduites, pas du noir
        // ou du blanc selon la ligne prise.
        let (w, h) = (1920usize, 16usize);
        let uyvy: Vec<u8> = (0..h).flat_map(|y| [128, if y % 2 == 0 { 16 } else { 235 }].repeat(w)).collect();
        let (px, ow, oh) = smooth_rgb(&v210(&uyvy, w, h), w as u32, h as u32, false, 1280);
        assert_eq!((ow, oh), (960, 8));
        assert!(px.iter().all(|v| v.abs_diff(127) <= 2), "{:?}", &px[..6]);
        // Entrelacé : la trame du haut (la moitié des lignes), à la même taille ; un blanc reste blanc.
        let white = [128u8, 235].repeat(w * h / 2);
        let (px, ow, oh) = smooth_rgb(&v210(&white, w, h / 2), w as u32, h as u32, true, 1280);
        assert_eq!((ow, oh), (960, 8));
        assert!(px.iter().all(|v| *v >= 253));
        // Assez étroite : entière.
        let (px, ow, oh) = smooth_rgb(&v210(&[128u8, 235].repeat(720 * 288), 720, 288), 720, 576, true, 1280);
        assert_eq!((ow, oh), (720, 576));
        assert!(px.iter().all(|v| *v >= 253));
    }
}

/// « 1080i50 », « 720p59.94 » (en entrelacé : des trames par seconde).
pub fn format_name(info: &FrameInfo) -> String {
    let (num, den) = (info.rate.0.max(1) as f64, info.rate.1.max(1) as f64);
    let r = num / den * if info.interlaced { 2.0 } else { 1.0 };
    let r = (r * 100.0).round() / 100.0;
    let r = if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") };
    format!("{}{}{r}", info.height, if info.interlaced { 'i' } else { 'p' })
}

#[cfg(test)]
mod stamp_tests {
    use super::Stamps;

    /// Des images datées par la carte toutes les 40 ms, remises par le pilote avec 0,2 à 15 ms de
    /// retard : leur instant sur l'heure du serveur est régulier (à quelques dizaines de µs),
    /// jamais après leur arrivée, et suit une carte qui dérive.
    #[test]
    fn a_frame_is_stamped_on_its_hardware_time_not_on_its_arrival() {
        let period = 40_000_000u64;
        for ppm in [0.0, 50.0, -50.0] {
            let mut s = Stamps::default();
            let (mut prev, mut worst) = (None::<u64>, 0i64);
            for k in 0..5000u64 {
                // L'horloge de la carte : partie d'ailleurs, et qui dérive contre l'heure.
                let hw_us = 7_000_000 + k as i64 * 40_000;
                let true_tai = 1_000_000_000_000 + (k as f64 * period as f64 * (1.0 + ppm * 1e-6)) as u64;
                let late = if k % 97 == 13 { 15_000_000 } else { 200_000 + (k * 7919 % 300) * 1000 };
                let arrived = true_tai + late;
                let at = s.stamp(Some(hw_us), arrived, period);
                assert!(at <= arrived, "frame {k}");
                if let (Some(p), true) = (prev, k > 200) {
                    worst = worst.max((at as i64 - p as i64 - period as i64).abs());
                }
                prev = Some(at);
            }
            // La gigue d'arrivée (15 ms) a disparu : il reste la dérive de la carte, lissée.
            assert!(worst < 320_000, "{ppm} ppm: {worst} ns");
        }
        // Sans horodatage matériel : l'arrivée.
        assert_eq!(Stamps::default().stamp(None, 42, period), 42);
        // L'heure saute : on repart de la nouvelle.
        let mut s = Stamps::default();
        s.stamp(Some(1_000_000), 5_000_000_000, period);
        assert_eq!(s.stamp(Some(1_040_000), 65_040_000_000, period), 65_040_000_000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulated_inputs_are_shared_and_previewed() {
        let dir = std::env::temp_dir().join(format!("strata-capture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("STRATA_SHARE_DIR", &dir);
        let caps = Captures::default();
        let w = |n| Wanted { card: "abc".into(), connector: n, device: None, pattern: None };
        caps.reconcile(vec![w(1), w(2)]);
        let share = caps.share_of("abc", 2).unwrap();
        assert_eq!(share, dir.join("strata-sdi-abc-2"));
        // Le partage est créé par le fil de la capture, juste après.
        let end = Instant::now() + Duration::from_secs(3);
        while !share.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut r = strata_share::Reader::open(&share, "livecut").unwrap();
        let mut buf = Vec::new();
        let strata_share::Next::Frame(f) = r.next(&mut buf, Duration::from_secs(3)) else { panic!("no frame") };
        assert_eq!((f.info.width, f.info.height, f.info.rate), (1280, 720, (25, 1)));
        assert!(f.info.timecode.is_some());
        let jpeg = preview(&share, 320).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        std::thread::sleep(Duration::from_millis(1100));
        let list = caps.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].readers, vec![ReaderApp { app: "livecut".into(), pid: std::process::id(), name: None }]);
        assert!(list[0].fps > 15.0, "{}", list[0].fps);
        // Retirée des réglages : fermée, son fichier disparaît, le lecteur le voit.
        caps.reconcile(vec![w(1)]);
        assert!(!share.exists());
        assert!(r.gone());
        caps.stop_all();
        assert!(caps.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    /// Douze secondes d'images à 25 i/s, chacune `late` µs plus tard que la grille de la REF
    /// (plus `drift` µs par seconde).
    fn run(late: f64, drift_per_s: f64, grid: bool) -> SyncTiming {
        let mut m = SyncMeter::default();
        let mut out = None;
        for s in 0..12i64 {
            m.at = None;
            let frames = (s as u64 + 1) * 25;
            let last = 1_000_000_000 + s * 1_000_000 + (late + drift_per_s * s as f64) as i64;
            let t = strata_decklink::InputTiming { frames, last_us: last, period_us: 40_000, worst_gap_us: 3, skipped: 0 };
            out = m.update(t, 40_000.0, 1080, grid.then_some((1_000_000_000, 40_000)));
        }
        out.unwrap()
    }

    #[test]
    fn a_source_on_the_same_ref_keeps_its_phase() {
        let t = run(320.0, 0.0, true);
        assert_eq!(t.synchronous, Some(true));
        assert_eq!(t.against, "ref");
        assert_eq!(t.phase_us, Some(320.0));
        assert_eq!(t.phase_lines, Some(9.0), "320 µs at 35.6 µs a line (1125 lines in 40 ms)");
    }

    #[test]
    fn a_free_running_source_drifts() {
        // 40 µs par seconde : 40 ppm.
        let t = run(0.0, 40.0, true);
        assert_eq!(t.synchronous, Some(false));
        assert!((t.drift_ppm.unwrap() - 40.0).abs() < 0.5, "{:?}", t.drift_ppm);
    }

    #[test]
    fn a_drift_across_the_frame_edge_is_unwrapped() {
        // Partie juste avant le bord de l'image : la phase passe de +½ à −½ image sans saut.
        let t = run(19_800.0, 50.0, true);
        assert!((t.drift_ppm.unwrap() - 50.0).abs() < 0.5, "{:?}", t.drift_ppm);
    }

    #[test]
    fn without_an_output_on_the_ref_only_the_card_clock_is_known() {
        let t = run(0.0, 0.0, false);
        assert_eq!(t.synchronous, None);
        assert_eq!(t.against, "card");
        assert_eq!(t.phase_us, None);
        assert_eq!(t.drift_ppm, Some(0.0));
    }
}
