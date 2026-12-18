//! Les sorties SDI, quand MXL est là : le Core envoie sur chaque connecteur réglé « Sortie » le
//! flux MXL que l'appli écrit (`sdi-out/<carte>/<n>`), en 10 bits (v210), calé sur la référence
//! de la carte (genlock) ; du noir quand aucune appli n'écrit.
//!
//! - Une sortie par fil d'exécution, tenue en accord avec les réglages (comme les entrées).
//! - Le format suit le flux : une appli qui passe de 1080i50 à 720p50 fait rouvrir la sortie.
//! - À chaque image de la carte, l'image la plus récente du flux ; s'il n'en vient plus depuis
//!   une seconde, du noir.
//! - Cartes simulées : rien n'est ouvert, l'état dit seulement si un flux arrive.
//! - Sans MXL, les sorties restent ouvertes par les applis elles-mêmes (comme avant).
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mxl::{Mxl, Video};

use super::{decklink, Function, HardwareConfig};

/// Une sortie à tenir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedOut {
    pub card: String,
    pub connector: u32,
    /// L'appareil Desktop Video ; None : carte simulée.
    pub device: Option<u32>,
    /// Le décalage du genlock (pixels), si la carte suit sa référence.
    pub genlock: Option<i32>,
    /// Le format du noir quand rien n'arrive (le noir d'attente, en attendant le flux de l'appli).
    pub idle: Video,
    /// Le flux MXL envoyé : celui qu'une appli écrit (`sdi-out/<carte>/<n>`) ou la source choisie.
    pub flow: String,
    /// Une paire fill + key (`<carte>/<n du fill>`) : les deux sorties envoient la même image.
    pub pair: Option<String>,
    /// Les flux son MXL embarqués, dans l'ordre (leurs canaux à la suite) : `<flux>/audio`, ou
    /// pour un flux ST 2110 reçu (`2110/<vidéo>`) les sons de ce flux (`2110/<son>`).
    pub sounds: Vec<String>,
}

/// Les sorties à tenir d'après les réglages et les cartes présentes : celles qui envoient
/// (`writing` : un flux qu'une appli écrit). Une sortie coupée, ou que rien n'alimente, n'est pas
/// tenue : le connecteur écoute (un signal qui arrive en fait une entrée).
pub fn wanted(cfg: &HardwareConfig, detected: &[decklink::DetectedCard], simulated: bool, writing: &dyn Fn(&str) -> bool) -> Vec<WantedOut> {
    // Le noir tenu tant qu'aucune appli n'envoie (cadence interne sans synchro externe, 1080i50
    // sinon) ; ensuite, le format du flux de l'appli.
    let i = cfg.idle_video();
    let idle = Video { width: i.width, height: i.height, rate: i.rate, interlaced: i.interlaced };
    let mut out = Vec::new();
    for c in &cfg.cards {
        let Some(d) = detected.iter().find(|d| d.id == c.id) else { continue };
        let usable = |i: usize| {
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            c.connectors.get(i).is_some_and(|k| k.function == Function::Output) && port != decklink::Port::In && d.devices.get(i).is_some()
        };
        // Les connecteurs qui envoient la key de celui d'avant.
        let keyed: Vec<usize> = (0..c.connectors.len())
            .filter(|&i| i > 0 && usable(i) && usable(i - 1) && !c.connectors[i - 1].key.is_empty() && !c.connectors[i - 1].off)
            .collect();
        for (i, k) in c.connectors.iter().enumerate() {
            if !usable(i) || !super::sending(c, i, writing) {
                continue;
            }
            let device = d.devices[i];
            let (flow, pair) = if keyed.contains(&i) {
                (c.connectors[i - 1].key.clone(), Some(format!("{}/{i}", c.id)))
            } else if keyed.contains(&(i + 1)) {
                (k.out_flow(&c.id, i + 1), Some(format!("{}/{}", c.id, i + 1)))
            } else {
                (k.out_flow(&c.id, i + 1), None)
            };
            let sounds = cfg.feed_sounds(&flow);
            out.push(WantedOut {
                card: c.id.clone(),
                connector: i as u32 + 1,
                device: (!simulated).then_some(device),
                genlock: c.genlock.then_some(c.genlock_offset),
                idle,
                flow,
                pair,
                sounds,
            });
        }
    }
    out
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OutState {
    #[default]
    Opening,
    /// Le flux de l'appli part sur la sortie.
    Playing,
    /// Aucune appli n'écrit : du noir.
    Black,
    Error,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct OutStatus {
    pub card: String,
    pub connector: u32,
    pub simulated: bool,
    pub state: OutState,
    /// « 1080i50 » : ce qui part sur le câble.
    pub format: Option<String>,
    pub error: Option<String>,
    /// Images envoyées depuis l'ouverture.
    pub frames: u64,
    /// Le son de l'appli arrive (sinon : du silence embarqué).
    pub audio: bool,
    /// Synchro d'image : images répétées, sautées.
    pub repeats: u64,
    pub drops: u64,
}

struct Running {
    wanted: WantedOut,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<OutStatus>>,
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

#[derive(Default)]
pub struct Playouts {
    running: Mutex<HashMap<(String, u32), Running>>,
    mxl: Mutex<Option<Arc<Mxl>>>,
}

impl Playouts {
    pub fn set_mxl(&self, mxl: Option<Arc<Mxl>>) {
        *self.mxl.lock().unwrap_or_else(|e| e.into_inner()) = mxl;
    }

    /// Ouvre les sorties voulues, ferme les autres. Sans MXL : aucune (les applis gardent leurs
    /// sorties).
    pub fn reconcile(&self, mut wanted: Vec<WantedOut>) {
        let mxl = self.mxl.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if mxl.is_none() {
            wanted.clear();
        }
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
        // D'abord fermées (hors du verrou) : une sortie changée (genlock, cadence) libère la carte
        // avant d'être rouverte.
        for r in stopped {
            tracing::info!("no longer playing out SDI {} of card {}", r.wanted.connector, r.wanted.card);
            r.halt();
        }
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        for w in wanted {
            let key = (w.card.clone(), w.connector);
            if run.contains_key(&key) {
                continue;
            }
            if let Some(m) = &mxl {
                tracing::info!("playing out SDI {} of card {}{}", w.connector, w.card, if w.device.is_none() { " (simulated)" } else { "" });
                run.insert(key, start(w, m.clone()));
            }
        }
    }

    pub fn stop_all(&self) {
        self.reconcile(Vec::new());
    }

    /// L'état d'une sortie tenue par le Core.
    /// L'état de chaque sortie tenue.
    pub fn list(&self) -> Vec<OutStatus> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).values().map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone()).collect()
    }

    pub fn status_of(&self, card: &str, connector: u32) -> Option<OutStatus> {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(card.to_string(), connector))
            .map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

impl Drop for Playouts {
    fn drop(&mut self) {
        self.stop_all();
    }
}

pub(crate) fn format_of(v: &Video) -> String {
    let r = v.rate.0 as f64 / v.rate.1.max(1) as f64 * if v.interlaced { 2.0 } else { 1.0 };
    let r = (r * 100.0).round() / 100.0;
    format!("{}{}{}", v.height, if v.interlaced { 'i' } else { 'p' }, if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") })
}

/// Une image noire v210.
fn black(v: &Video) -> Vec<u8> {
    let stride = strata_mxl::v210_stride(v.width);
    let line: Vec<u8> = {
        let uyvy: Vec<u8> = (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect();
        let mut l = vec![0u8; stride];
        strata_mxl::uyvy_to_v210(&uyvy, &mut l, v.width as usize);
        l
    };
    line.repeat(v.height as usize)
}

fn start(w: WantedOut, mxl: Arc<Mxl>) -> Running {
    let status = Arc::new(Mutex::new(OutStatus { card: w.card.clone(), connector: w.connector, simulated: w.device.is_none(), ..OutStatus::default() }));
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let (w, status, stop) = (w.clone(), status.clone(), stop.clone());
        std::thread::Builder::new()
            .name(format!("sdi-out-{}", w.connector))
            .spawn(move || {
                let _busy = super::MediaBusy::hold();
                run(&w, &mxl, &stop, &status)
            })
            .ok()
    };
    Running { wanted: w, stop, status, thread }
}

/// L'image choisie par une paire fill + key à cette image de la carte : la première des deux
/// sorties réveillées la choisit (par la synchro d'image de la paire : la key, écrite juste après
/// son image, est là aussi deux images plus tard), l'autre prend la même.
/// Rend aussi les compteurs de la synchro de la paire (répétées, sautées).
fn pair_grain(pair: &str, period: Duration, pick: impl FnOnce(&mut strata_mxl::FrameSync) -> Option<strata_mxl::Pick>) -> (Option<strata_mxl::Pick>, u64, u64) {
    type Pairs = HashMap<String, (strata_mxl::FrameSync, Option<(strata_mxl::Pick, Instant)>)>;
    static PAIRS: Mutex<Option<Pairs>> = Mutex::new(None);
    let mut m = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    let (sync, last) = m.get_or_insert_with(HashMap::new).entry(pair.to_string()).or_default();
    if let Some((g, _)) = last.filter(|(_, at)| at.elapsed() < period / 2) {
        return (Some(g), sync.repeats, sync.drops);
    }
    let g = pick(sync);
    *last = g.map(|g| (g, Instant::now()));
    (g, sync.repeats, sync.drops)
}

fn run(w: &WantedOut, mxl: &Mxl, stop: &AtomicBool, status: &Mutex<OutStatus>) {
    let id = crate::sources::flow_of(&w.flow);
    let mut follow = strata_mxl::Follow::new(id);
    // Son son (float32 48 kHz) : embarqué dans la sortie, image par image, calé sur elle ; un flux
    // ST 2110 reçu a ses sons à part (deux flux de deux canaux : les canaux 1-2 puis 3-4).
    let aid: Vec<strata_mxl::Uuid> = w.sounds.iter().map(|s| crate::sources::flow_of(s)).collect();
    let aid = &aid[..];
    let mut sound = Sound::default();
    let mut out: Option<(decklink_out::Out, Video)> = None;
    let mut last_new = Instant::now() - Duration::from_secs(10);
    let mut black_frame: Option<(Video, Vec<u8>)> = None;
    let mut woven: Vec<u8> = Vec::new();
    let mut sync = strata_mxl::FrameSync::new();
    let mut counts = (0u64, 0u64);
    let set = |f: &dyn Fn(&mut OutStatus)| f(&mut status.lock().unwrap_or_else(|e| e.into_inner()));
    while !stop.load(Ordering::Relaxed) {
        // Le flux de l'appli : ouvert quand il apparaît, fermé quand il disparaît, rouvert quand
        // l'appli le recrée à un autre format.
        let reader = follow.reader(mxl);
        let video = reader.map_or(w.idle, |r| r.video);
        // La sortie, au format du flux (rouverte s'il change).
        if out.as_ref().is_none_or(|(_, v)| *v != video) {
            out = None;
            match decklink_out::Out::open(w.device, &video, w.genlock) {
                Ok(o) => {
                    out = Some((o, video));
                    set(&|s| {
                        s.format = Some(format_of(&video));
                        s.error = None;
                    });
                }
                Err(e) => {
                    set(&|s| {
                        s.state = OutState::Error;
                        s.error = Some(e.clone());
                    });
                    pause(stop, Duration::from_secs(5));
                    continue;
                }
            }
        }
        let (o, v) = out.as_ref().unwrap();
        if let Some(locked) = o.reference_locked() {
            super::decklink::note_reference(&w.card, locked);
            // Calée sur la REF : sa grille d'images sert de repère aux entrées de la carte.
            if locked && w.genlock.is_some() {
                if let Some(c) = o.clock() {
                    super::decklink::note_grid(&w.card, c);
                }
            }
        }
        // Une image de la carte : la plus récente du flux, sinon (au-delà d'une seconde) du noir.
        o.wait(Duration::from_millis(200), v);
        let period = Duration::from_secs_f64(v.rate.1 as f64 / v.rate.0.max(1) as f64);
        let stride = strata_mxl::v210_stride(v.width);
        // Progressif : poussé à la carte droit depuis le grain MXL (sans copie) ; entrelacé : les
        // deux trames remises ensemble dans un tampon réutilisé (pas d'allocation à chaque image).
        // L'image d'abord (son instant dit où prendre le son), puis les deux ensemble à la carte.
        let channels = o.audio_channels();
        let mut heard = None;
        if let Some(r) = follow.reader(mxl).filter(|r| r.video == *v) {
            // L'image de ce tick : à latence fixe derrière maintenant (synchro d'image) ; une paire
            // fill + key : la même image sur les deux sorties.
            let pick = match w.pair.as_deref() {
                Some(p) => {
                    let (g, rep, drop) = pair_grain(p, period, |s| r.frame_sync(s, period * 3));
                    counts = (rep, drop);
                    g
                }
                None => {
                    let g = r.frame_sync(&mut sync, period * 3);
                    counts = (sync.repeats, sync.drops);
                    g
                }
            };
            if let Some(g) = pick.map(|p| p.first) {
                if r.video.interlaced {
                    if r.grain_into(g, &mut woven) {
                        heard = Some(sound.frame(mxl, aid, v, r.last_frame_audio_index(), channels));
                        o.push_av(&woven, stride, &sound.pcm);
                    }
                } else {
                    r.with_grain(g, |a, _| {
                        heard = Some(sound.frame(mxl, aid, v, r.last_frame_audio_index(), channels));
                        o.push_av(a, stride, &sound.pcm);
                    });
                }
            }
        }
        let got = heard.is_some();
        let heard = heard.unwrap_or_else(|| sound.frame(mxl, aid, v, None, channels));
        match got {
            true => {
                last_new = Instant::now();
                set(&|s| {
                    s.state = OutState::Playing;
                    s.frames += 1;
                    s.audio = heard;
                    (s.repeats, s.drops) = counts;
                });
            }
            false if last_new.elapsed() > Duration::from_secs(1) => {
                if black_frame.as_ref().is_none_or(|(bv, _)| bv != v) {
                    black_frame = Some((*v, black(v)));
                }
                o.push_av(&black_frame.as_ref().unwrap().1, stride, &sound.pcm);
                set(&|s| {
                    s.state = OutState::Black;
                    s.audio = heard;
                });
            }
            // Un raté : la carte répète l'image d'avant.
            false => {}
        }
    }
}

/// Le son d'une sortie : continu (un nombre fixe d'échantillons par image de la carte), recalé
/// sur l'instant de l'image quand il s'en écarte de plus d'une image et demie (une image répétée
/// ne fait pas répéter le son). Plusieurs flux son (ceux d'un flux ST 2110 reçu) : lus au même
/// instant, leurs canaux à la suite sur ceux de la carte.
#[derive(Default)]
struct Sound {
    /// Un lecteur par flux son (None : son écrivain n'est pas là), et ses canaux (vus en dernier,
    /// 2 avant : un son absent garde sa place, les suivants ne glissent pas).
    readers: Vec<Option<strata_mxl::AudioReader>>,
    widths: Vec<usize>,
    checked: Option<Instant>,
    /// Le prochain échantillon à lire (48 kHz).
    cursor: Option<u64>,
    /// Le reste de la division échantillons / images (29,97 : 1601 ou 1602 par image).
    acc: u64,
    read: Vec<f32>,
    /// Ce qui part avec l'image : `channels` canaux entrelacés, 32 bits.
    pcm: Vec<i32>,
}

impl Sound {
    /// Prépare le son de la prochaine image (`at` : son instant, s'il y a une image de l'appli) ;
    /// vrai si c'est celui de l'appli (sinon du silence).
    fn frame(&mut self, mxl: &Mxl, ids: &[strata_mxl::Uuid], v: &Video, at: Option<u64>, channels: usize) -> bool {
        // Combien d'échantillons pour cette image (48 000 × durée).
        self.acc += strata_mxl::AUDIO_RATE as u64 * v.rate.1.max(1) as u64;
        let n = (self.acc / v.rate.0.max(1) as u64) as usize;
        self.acc %= v.rate.0.max(1) as u64;
        self.pcm.clear();
        self.pcm.resize(n * channels, 0);
        if channels == 0 {
            return false;
        }
        // Les écrivains, revus deux fois par seconde.
        self.readers.resize_with(ids.len(), || None);
        self.widths.resize(ids.len(), 2);
        if self.checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            self.checked = Some(Instant::now());
            for (r, id) in self.readers.iter_mut().zip(ids) {
                if mxl.is_active(*id) {
                    if r.as_ref().is_none_or(|x| mxl.stale(*id, x.stamp)) {
                        drop(r.take());
                        *r = mxl.audio_reader(*id).ok();
                    }
                } else {
                    *r = None;
                }
            }
        }
        // Le premier son présent donne l'instant de lecture ; les autres sont lus au même.
        let Some(r) = self.readers.iter().flatten().next() else {
            self.cursor = None;
            return false;
        };
        // Où lire : à l'instant de l'image si l'appli a écrit le son avec elle (en avance) ; sinon
        // (son écrit au fil du temps réel), ce qui vient d'être écrit, une demi-image de marge.
        // (L'appli écrit le son avec, ou juste après, l'image : quelques millisecondes de grâce.)
        let t0 = Instant::now();
        while let Some(a) = at {
            if r.written().is_some_and(|w| w + 1 >= a + n as u64) || t0.elapsed() >= Duration::from_millis(5) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let target = at.map(|a| match r.written() {
            Some(w) if a + n as u64 > w + 1 => (w + 1).saturating_sub(n as u64 * 3 / 2),
            _ => a,
        });
        match (self.cursor, target) {
            (Some(c), Some(t)) if c.abs_diff(t) > n as u64 * 3 / 2 => self.cursor = Some(t),
            (None, Some(t)) => self.cursor = Some(t),
            _ => {}
        }
        let Some(c) = self.cursor else { return false };
        self.cursor = Some(c + n as u64);
        // Les canaux de chaque son à la suite dans ceux de la carte (en trop : ignorés ; en moins :
        // silence) ; un son pas encore là reste muet sans couper les autres.
        let mut first = 0;
        let mut heard = false;
        for (r, w) in self.readers.iter().zip(self.widths.iter_mut()) {
            if first >= channels {
                break;
            }
            let Some(r) = r else {
                first += *w;
                continue;
            };
            let rc = r.channels.max(1);
            *w = rc;
            if r.read_at(c, n, &mut self.read) {
                heard = true;
                fill_channels(&self.read, rc, n, &mut self.pcm, channels, first);
            }
            first += rc;
        }
        heard
    }
}

/// `n` instants de `rc` canaux (float) posés sur les canaux `first..` de `pcm` (`channels` canaux
/// entrelacés, 32 bits), ceux qui dépassent laissés.
fn fill_channels(read: &[f32], rc: usize, n: usize, pcm: &mut [i32], channels: usize, first: usize) {
    for k in 0..n {
        for ch in 0..rc.min(channels.saturating_sub(first)) {
            let x = read[k * rc + ch].clamp(-1.0, 1.0);
            pcm[k * channels + first + ch] = (x as f64 * i32::MAX as f64) as i32;
        }
    }
}

fn pause(stop: &AtomicBool, d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// La sortie DeckLink, ou son simulacre (une horloge à la cadence du flux).
mod decklink_out {
    use std::time::{Duration, Instant};
    use strata_decklink::OutputHandle;
    use strata_mxl::Video;

    pub enum Out {
        Card(OutputHandle),
        Simulated { start: Instant, n: std::cell::Cell<u64> },
    }

    impl Out {
        pub fn open(device: Option<u32>, v: &Video, genlock: Option<i32>) -> Result<Out, String> {
            match device {
                Some(d) => OutputHandle::open_v210(d, v.width, v.height, v.rate, genlock, v.interlaced).map(Out::Card),
                None => Ok(Out::Simulated { start: Instant::now(), n: std::cell::Cell::new(0) }),
            }
        }

        /// Calée sur la référence de la carte (None : simulée, ou la carte ne le dit pas).
        pub fn reference_locked(&self) -> Option<bool> {
            match self {
                Out::Card(o) => o.reference_locked(),
                Out::Simulated { .. } => None,
            }
        }

        /// La grille des images sur l'horloge matérielle de la carte (µs).
        pub fn clock(&self) -> Option<(i64, i64, i64)> {
            match self {
                Out::Card(o) => o.clock(),
                Out::Simulated { .. } => None,
            }
        }

        /// Attend la prochaine image de la carte.
        pub fn wait(&self, timeout: Duration, v: &Video) {
            match self {
                Out::Card(o) => {
                    o.wait(timeout);
                }
                Out::Simulated { start, n } => {
                    let period = Duration::from_secs_f64(v.rate.1 as f64 / v.rate.0.max(1) as f64);
                    n.set(n.get() + 1);
                    let next = *start + period * n.get() as u32;
                    let now = Instant::now();
                    if next > now {
                        std::thread::sleep((next - now).min(timeout));
                    }
                }
            }
        }

        /// Les canaux de son embarqué (simulée : 16).
        pub fn audio_channels(&self) -> usize {
            match self {
                Out::Card(o) => o.audio_channels(),
                Out::Simulated { .. } => 16,
            }
        }

        /// Une image et son son (`channels` canaux entrelacés).
        pub fn push_av(&self, frame: &[u8], stride: usize, pcm: &[i32]) {
            if let Out::Card(o) = self {
                let _ = if o.audio_channels() > 0 { o.push_av(frame, stride, pcm) } else { o.push(frame, stride) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fill_and_its_key_send_the_same_picture() {
        use strata_mxl::sync::Avail;
        let p = Duration::from_millis(40);
        let at = |now: u64| {
            move |s: &mut strata_mxl::FrameSync| {
                let w = strata_mxl::sync::Window { now, head: now, oldest: None, step: 1, rate: 25.0 };
                s.decide(w, |i| if i <= now { Avail::Ready } else { Avail::NotYet })
            }
        };
        // Le premier réveillé choisit (trois images derrière maintenant) ; l'autre prend la même.
        assert_eq!(pair_grain("t/1", p, at(100)).0.map(|g| g.first), Some(97));
        assert_eq!(pair_grain("t/1", p, at(101)).0.map(|g| g.first), Some(97));
        assert_eq!(pair_grain("t/7", p, |_| None).0, None);
    }

    /// Une sortie SDI dont la source est un flux ST 2110 reçu : ses sons (des flux à part,
    /// `2110/<son>`), pas `2110/<vidéo>/audio` qui n'existe pas ; leurs canaux à la suite.
    #[test]
    fn an_sdi_output_of_a_received_2110_flow_has_its_sounds() {
        use super::super::{Card, Connector, Direction, Essence, Flow};
        let cards = decklink::group(&decklink::fake_devices(&["duo2".into()]));
        let ess = |id: &str, essence: Essence| Flow {
            id: id.into(),
            name: "CAM".into(),
            group: "cam".into(),
            direction: Direction::Input,
            essence,
            ..Flow::default()
        };
        let connector = |source: &str| Connector { function: Function::Output, source: source.into(), ..Default::default() };
        let cfg = HardwareConfig {
            cards: vec![Card {
                id: cards[0].id.clone(),
                connectors: vec![connector("2110/cam"), connector("pattern/bars"), connector("")],
                ..Default::default()
            }],
            flows: vec![ess("cam", Essence::Video), ess("cam-audio", Essence::Audio), ess("cam-audio2", Essence::Audio), ess("cam-anc", Essence::Data)],
            ..Default::default()
        };
        // Le troisième n'envoie que ce qu'une appli y écrit.
        assert_eq!(wanted(&cfg, &cards, true, &|_| false).len(), 2, "a free output is not held: it listens");
        let w = wanted(&cfg, &cards, true, &|f: &str| f.starts_with("sdi-out/"));
        assert_eq!(w[0].sounds, ["2110/cam-audio", "2110/cam-audio2"]);
        assert_eq!(w[1].sounds, ["pattern/bars/audio"]);
        assert_eq!(w[2].sounds, [format!("sdi-out/{}/3/audio", cards[0].id)]);
        // Deux sons stéréo sur 8 canaux : 1-2 puis 3-4, le reste muet.
        let mut pcm = vec![0i32; 2 * 8];
        fill_channels(&[0.5, -0.5, 0.5, -0.5], 2, 2, &mut pcm, 8, 0);
        fill_channels(&[0.25, 1.0, 0.25, 1.0], 2, 2, &mut pcm, 8, 2);
        let half = (0.5f64 * i32::MAX as f64) as i32;
        assert_eq!(&pcm[..8], &[half, -half, half / 2, i32::MAX, 0, 0, 0, 0]);
        // Plus de canaux que la carte : ceux de trop laissés.
        let mut two = vec![0i32; 2];
        fill_channels(&[0.5, 0.5], 2, 1, &mut two, 2, 1);
        assert_eq!(two, [0, half]);
    }
}
