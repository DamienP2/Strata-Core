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
//! - Changer sa source ne rouvre pas la carte (genlock gardé) : la sortie garde l'image d'avant
//!   jusqu'à la première de la nouvelle source, puis bascule à la frontière d'image (`handover`) ;
//!   seul un autre format la fait rouvrir.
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

/// Une sortie à tenir : rouverte quand son identité change (la carte, le genlock, le noir, la
/// paire) ; sa source (`flow`, `sounds` : [`Feed`]) change sans la rouvrir.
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

/// Ce qu'envoie une sortie en marche : changé à chaud ([`super::handover`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    pub flow: String,
    pub sounds: Vec<String>,
}

impl WantedOut {
    pub fn feed(&self) -> Feed {
        Feed { flow: self.flow.clone(), sounds: self.sounds.clone() }
    }

    /// La même sortie ouverte : seule sa source change (pas de réouverture).
    pub fn same_session(&self, o: &WantedOut) -> bool {
        (&self.card, self.connector, self.device, self.genlock, self.idle, &self.pair) == (&o.card, o.connector, o.device, o.genlock, o.idle, &o.pair)
    }
}

/// Les sorties à tenir d'après les réglages et les cartes présentes : celles qui envoient
/// (`writing` : un flux qu'une appli écrit). Une sortie coupée n'est pas tenue. Une sortie que rien
/// n'alimente envoie du noir calé sur le genlock (`flows::rule::sdi_black`), sauf sur un connecteur
/// qui peut aussi recevoir : il écoute (un signal qui arrive en fait une entrée).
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
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            let can_receive = port != decklink::Port::Out && !d.paired.get(i).copied().unwrap_or(false);
            if !usable(i) || !(super::sending(c, i, writing) || crate::flows::rule::sdi_black(k.off, can_receive, false)) {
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
    /// Préchauffe : la nouvelle source attendue (l'ancienne part encore jusqu'à sa première image).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<String>,
    /// Les mesures de fluidité de la sortie (synchro d'image par cause, gigue du fil, file et
    /// horloge de la carte), refaites chaque seconde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluidity: Option<super::fluidity::Point>,
}

struct Running {
    wanted: WantedOut,
    feed: super::handover::Target<Feed>,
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
                match wanted.iter().find(|w| run[&k].wanted.same_session(w)) {
                    None => stopped.push(run.remove(&k).unwrap()),
                    // Gardée : une autre source passe à son fil, sans rouvrir la carte.
                    Some(w) => {
                        let r = run.get_mut(&k).unwrap();
                        if r.feed.set(w.feed()) {
                            tracing::info!("SDI {} de la carte {} : envoie maintenant {}", w.connector, w.card, w.flow);
                        }
                        r.wanted = w.clone();
                    }
                }
            }
        }
        // D'abord fermées (hors du verrou) : une sortie changée (genlock, cadence) libère la carte
        // avant d'être rouverte.
        for r in stopped {
            tracing::info!("fin de l'envoi sur SDI {} de la carte {}", r.wanted.connector, r.wanted.card);
            r.halt();
        }
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        for w in wanted {
            let key = (w.card.clone(), w.connector);
            if run.contains_key(&key) {
                continue;
            }
            if let Some(m) = &mxl {
                tracing::info!("envoi sur SDI {} de la carte {}{}", w.connector, w.card, if w.device.is_none() { " (simulée)" } else { "" });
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
    let feed = super::handover::Target::new(w.feed());
    let thread = {
        let (w, status, stop, feed) = (w.clone(), status.clone(), stop.clone(), feed.clone());
        std::thread::Builder::new()
            .name(format!("sdi-out-{}", w.connector))
            .spawn(move || {
                let _busy = super::MediaBusy::hold();
                // Un fil qui sert la carte à chaque image : en temps réel (il ne fait que copier
                // une image par top, puis dort).
                let realtime = super::rt::realtime(super::rt::CARD_PRIORITY);
                run(&w, &feed, &mxl, &stop, &status, realtime)
            })
            .ok()
    };
    Running { wanted: w, feed, stop, status, thread }
}

/// L'image choisie par une paire fill + key à cette image de la carte : la première des deux
/// sorties réveillées la choisit (par la synchro d'image de la paire : la key, écrite juste après
/// son image, est là aussi deux images plus tard), l'autre prend la même.
/// Rend aussi la synchro de la paire (ses compteurs).
fn pair_grain(
    pair: &str,
    period: Duration,
    pick: impl FnOnce(&mut strata_mxl::FrameSync) -> Option<strata_mxl::Pick>,
) -> (Option<strata_mxl::Pick>, strata_mxl::FrameSync) {
    type Pairs = HashMap<String, (strata_mxl::FrameSync, Option<(strata_mxl::Pick, Instant)>)>;
    static PAIRS: Mutex<Option<Pairs>> = Mutex::new(None);
    let mut m = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    let (sync, last) = m.get_or_insert_with(HashMap::new).entry(pair.to_string()).or_default();
    if let Some((g, _)) = last.filter(|(_, at)| at.elapsed() < period / 2) {
        return (Some(g), sync.clone());
    }
    let g = pick(sync);
    *last = g.map(|g| (g, Instant::now()));
    (g, sync.clone())
}

/// La profondeur de la file de la carte : les images planifiées en avance sur celle à l'antenne.
/// Trois par défaut (deux périodes d'avance, comme avant) : c'est la latence de la sortie, et le
/// retard que son fil peut prendre sans qu'une image soit répétée. `STRATA_SDI_QUEUE` (2 à 8) la
/// change : une image de plus, une période de marge et de latence de plus.
fn queue_depth() -> u32 {
    let set = std::env::var("STRATA_SDI_QUEUE").ok().and_then(|v| v.trim().parse::<u32>().ok()).filter(|d| (2..=8).contains(d));
    set.unwrap_or(strata_decklink::QUEUE_DEPTH)
}

fn run(w: &WantedOut, target: &super::handover::Target<Feed>, mxl: &Mxl, stop: &AtomicBool, status: &Mutex<OutStatus>, realtime: bool) {
    // La source à l'antenne, et celle qui la remplacera dès sa première image.
    let mut hand = super::handover::Handover::new(target.get());
    let mut next: Option<strata_mxl::Follow> = None;
    let mut checked = Instant::now();
    let mut follow = strata_mxl::Follow::new(crate::sources::flow_of(&hand.current().flow));
    // Son son (float32 48 kHz) : embarqué dans la sortie, image par image, calé sur elle ; un flux
    // ST 2110 reçu a ses sons à part (deux flux de deux canaux : les canaux 1-2 puis 3-4).
    let sounds_of = |f: &Feed| f.sounds.iter().map(|s| crate::sources::flow_of(s)).collect::<Vec<strata_mxl::Uuid>>();
    let mut aids = sounds_of(hand.current());
    let mut sound = Sound::default();
    let mut out: Option<(decklink_out::Out, Video)> = None;
    let mut last_new = Instant::now() - Duration::from_secs(10);
    let mut black_frame: Option<(Video, Vec<u8>)> = None;
    let mut woven: Vec<u8> = Vec::new();
    let mut sync = strata_mxl::FrameSync::new();
    // La synchro de la paire fill + key, telle que vue au dernier tour (ses compteurs).
    let mut paired: Option<strata_mxl::FrameSync> = None;
    let mut probe = Probe::default();
    probe.rec.wake.realtime = realtime;
    let depth = queue_depth();
    let set = |f: &dyn Fn(&mut OutStatus)| f(&mut status.lock().unwrap_or_else(|e| e.into_inner()));
    while !stop.load(Ordering::Relaxed) {
        // Une autre source voulue (revu deux fois par seconde) : suivie à côté, prise à sa première
        // image ; d'ici là l'ancienne part (ou le noir).
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            hand.want(&target.get(), Instant::now());
            match hand.pending() {
                Some(f) => {
                    let id = crate::sources::flow_of(&f.flow);
                    if next.as_ref().is_none_or(|n| n.id() != id) {
                        next = Some(strata_mxl::Follow::new(id));
                    }
                }
                None => next = None,
            }
            let ready = next.as_mut().and_then(|n| n.reader(mxl)).is_some_and(|r| r.with_latest(Duration::from_secs(1), |_, _| ()).is_some());
            if hand.settle(ready, Instant::now()) {
                follow = next.take().unwrap_or_else(|| strata_mxl::Follow::new(crate::sources::flow_of(&hand.current().flow)));
                aids = sounds_of(hand.current());
                sound = Sound::default();
                sync = strata_mxl::FrameSync::new();
                tracing::info!("SDI {} de la carte {} : passée sur {}", w.connector, w.card, hand.current().flow);
            }
            let pending = hand.pending().map(|f| f.flow.clone());
            set(&|s| s.pending = pending.clone());
        }
        let aid = &aids[..];
        // Le flux de l'appli : ouvert quand il apparaît, fermé quand il disparaît, rouvert quand
        // l'appli le recrée à un autre format.
        let reader = follow.reader(mxl);
        let video = reader.map_or(w.idle, |r| r.video);
        // La sortie, au format du flux (rouverte s'il change).
        if out.as_ref().is_none_or(|(_, v)| *v != video) {
            out = None;
            match decklink_out::Out::open(w.device, &video, w.genlock, depth) {
                Ok(o) => {
                    out = Some((o, video));
                    probe.reopened();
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
        // Un top de la carte, puis la file de la carte remplie jusqu'à sa profondeur : une image
        // par top en régime ; plusieurs d'affilée quand le fil s'est réveillé en retard (elles
        // sont déjà dans MXL : on lit trois images derrière maintenant, et la carte les sort dans
        // l'ordre, sans rien répéter tant que sa file ne s'est pas vidée).
        let ticks = o.wait(Duration::from_millis(200), v);
        let period = Duration::from_secs_f64(v.rate.1 as f64 / v.rate.0.max(1) as f64);
        probe.tick(ticks, period);
        let stride = strata_mxl::v210_stride(v.width);
        let channels = o.audio_channels();
        // Une paire fill + key : une image par top, la même sur les deux sorties.
        let room = if w.pair.is_some() { 1 } else { o.room(ticks) };
        // Chaque image : la plus récente du flux à son tour, sinon (au-delà d'une seconde) du noir.
        for back in (0..u64::from(room)).rev() {
            // Progressif : poussé à la carte droit depuis le grain MXL (sans copie) ; entrelacé :
            // les deux trames remises ensemble dans un tampon réutilisé (pas d'allocation à
            // chaque image). L'image d'abord (son instant dit où prendre le son), puis les deux
            // ensemble à la carte.
            let mut heard = None;
            let mut pushed = None;
            if let Some(r) = follow.reader(mxl).filter(|r| r.video == *v) {
                // L'image de ce tour : à latence fixe derrière le « maintenant » de son tour
                // (synchro d'image) ; une paire fill + key : la même image sur les deux sorties.
                let pick = match w.pair.as_deref() {
                    Some(p) => {
                        let (g, s) = pair_grain(p, period, |s| r.frame_sync(s, period * 3));
                        paired = Some(s);
                        g
                    }
                    None => r.frame_sync_at(&mut sync, period * 3, back),
                };
                if let Some(g) = pick.map(|p| p.first) {
                    if r.video.interlaced {
                        if r.grain_into(g, &mut woven) {
                            heard = Some(sound.frame(mxl, aid, v, r.last_frame_audio_index(), channels));
                            pushed = Some(o.push_av(&woven, stride, &sound.pcm));
                        }
                    } else {
                        r.with_grain(g, |a, _| {
                            heard = Some(sound.frame(mxl, aid, v, r.last_frame_audio_index(), channels));
                            pushed = Some(o.push_av(a, stride, &sound.pcm));
                        });
                    }
                }
            }
            let got = heard.is_some();
            let heard = heard.unwrap_or_else(|| sound.frame(mxl, aid, v, None, channels));
            let read = paired.as_ref().unwrap_or(&sync);
            let counts = (read.repeats, read.drops);
            match got {
                true => {
                    last_new = Instant::now();
                    // Une image que la carte a refusée (sa file pleine) n'est pas partie.
                    let sent = pushed != Some(strata_decklink::Pushed::Dropped) && pushed != Some(strata_decklink::Pushed::Failed);
                    set(&|s| {
                        s.state = OutState::Playing;
                        s.frames += sent as u64;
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
                // Un raté : rien n'est poussé ; l'image manquante sera rattrapée au tour suivant
                // (la file a de l'avance), sinon la carte répète l'image d'avant.
                false => {}
            }
        }
        // Les mesures de fluidité, une fois par seconde.
        let read = paired.as_ref().unwrap_or(&sync);
        if let Some(p) = probe.point(o, v, read, follow.reader(mxl).map_or(0, |r| r.ring_frames()), sound.resyncs) {
            set(&|s| s.fluidity = Some(p.clone()));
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
    /// Recalages du curseur sur l'instant de l'image (un saut dans le son).
    resyncs: u64,
}

/// Les mesures de fluidité d'une sortie SDI : la gigue des tops de la carte vus par le fil, les
/// tops ratés, la file et les fins d'image de la carte, sa dérive contre l'heure du serveur.
#[derive(Default)]
struct Probe {
    rec: super::fluidity::Recorder,
    /// Le dernier top : quand, et le compte de la carte.
    last: Option<(Instant, u64)>,
    missed: u64,
    queue_min: Option<super::fluidity::Extreme>,
    drift: super::fluidity::Drift,
    /// La grille de la carte : le début de la dernière image vue (µs, son horloge) et les images
    /// comptées depuis l'ouverture.
    grid: Option<(i64, i128)>,
    published: Option<Instant>,
}

impl Probe {
    /// La sortie vient d'être (r)ouverte : la carte recompte de zéro.
    fn reopened(&mut self) {
        self.last = None;
        self.grid = None;
        self.drift.reset();
    }

    /// Un top de la carte (`ticks` : son compte de tops) : le retard du réveil sur la période, les
    /// tops ratés.
    fn tick(&mut self, ticks: u64, period: Duration) {
        let now = Instant::now();
        if let Some((at, n)) = self.last {
            let gone = ticks.saturating_sub(n);
            if gone > 0 {
                // Réveillé `gone` tops après le précédent : en retard de ce qui dépasse une période.
                self.rec.wake.note(now.duration_since(at).saturating_sub(period), period);
                self.missed += gone - 1;
            }
        }
        self.last = Some((now, ticks));
    }

    /// Le point de maintenant, une fois par seconde.
    fn point(&mut self, o: &decklink_out::Out, v: &Video, sync: &strata_mxl::FrameSync, ring: u64, audio_resyncs: u64) -> Option<super::fluidity::Point> {
        let queue = o.stats().and_then(|s| s.buffered);
        if let Some(q) = queue {
            self.queue_min.get_or_insert_with(super::fluidity::Extreme::min).note(q);
        }
        if self.published.is_some_and(|p| p.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        self.published = Some(Instant::now());
        // La dérive : la grille des images de la carte (son horloge matérielle) contre l'heure du
        // serveur, lues ensemble ; une lecture interrompue entre les deux (plus de 200 µs) est
        // laissée.
        let before = super::fluidity::tai_ns();
        if let Some((hw, in_frame, per)) = o.clock().filter(|c| c.2 > 0) {
            let after = super::fluidity::tai_ns();
            if after - before < 200_000 {
                let start = hw - in_frame;
                let n = match self.grid {
                    Some((prev, n)) => n + ((start - prev) as f64 / per as f64).round() as i128,
                    None => 0,
                };
                self.grid = Some((start, n));
                let nominal = n * 1_000_000_000 * v.rate.1.max(1) as i128 / v.rate.0.max(1) as i128;
                self.drift.note(nominal, (before + after) / 2 - in_frame as i128 * 1000);
            }
        }
        let device = o.stats().map(|s| super::fluidity::DeviceTiming {
            queue: s.buffered,
            queue_min: self.queue_min.as_ref().and_then(|q| q.get()),
            late: s.late,
            dropped: s.dropped,
            flushed: s.flushed,
            repeats: s.repeats,
            refused: s.refused,
            failed: s.failed,
            missed_ticks: self.missed,
            depth: Some(s.depth),
            catch_ups: s.catch_ups,
            catch_up_ok: Some(s.catch_up_ok),
            audio_resyncs,
            reference_locked: o.reference_locked(),
            drift_ppm: self.drift.ppm(),
        });
        Some(self.rec.point(Some(super::fluidity::ReadTiming::of(sync, ring)), device, None))
    }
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
            (Some(c), Some(t)) if c.abs_diff(t) > n as u64 * 3 / 2 => {
                self.cursor = Some(t);
                self.resyncs += 1;
            }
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
        /// `n` : les tops passés ; `fed` : ceux déjà servis.
        Simulated {
            start: Instant,
            n: std::cell::Cell<u64>,
            fed: std::cell::Cell<u64>,
            depth: u32,
        },
    }

    impl Out {
        pub fn open(device: Option<u32>, v: &Video, genlock: Option<i32>, depth: u32) -> Result<Out, String> {
            match device {
                Some(d) => OutputHandle::open_v210(d, v.width, v.height, v.rate, genlock, v.interlaced, depth).map(Out::Card),
                None => Ok(Out::Simulated { start: Instant::now(), n: std::cell::Cell::new(0), fed: std::cell::Cell::new(0), depth }),
            }
        }

        /// Combien d'images pousser maintenant pour remplir la file jusqu'à sa profondeur
        /// (`ticks` : le compte de tops rendu par [`Self::wait`]). Simulée : une par top passé
        /// depuis le dernier appel, au plus la profondeur.
        pub fn room(&self, ticks: u64) -> u32 {
            match self {
                Out::Card(o) => o.room(),
                Out::Simulated { fed, depth, .. } => {
                    let n = ticks.saturating_sub(fed.replace(ticks));
                    n.min(u64::from(*depth)) as u32
                }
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

        /// Attend la prochaine image de la carte ; rend son compte de tops depuis l'ouverture.
        pub fn wait(&self, timeout: Duration, v: &Video) -> u64 {
            match self {
                Out::Card(o) => o.wait_ticks(timeout).1,
                Out::Simulated { start, n, .. } => {
                    // Le top suivant celui de maintenant, sur la grille de la sortie (un fil
                    // réveillé en retard a raté des tops, comme avec une carte).
                    let period = Duration::from_secs_f64(v.rate.1 as f64 / v.rate.0.max(1) as f64);
                    let passed = (start.elapsed().as_secs_f64() / period.as_secs_f64()) as u64;
                    let next = *start + period.mul_f64((passed + 1) as f64);
                    crate::hardware::rt::sleep_until(next.min(Instant::now() + timeout));
                    n.set((start.elapsed().as_secs_f64() / period.as_secs_f64()) as u64);
                    n.get()
                }
            }
        }

        /// Ce que la carte dit de ses images (None : simulée).
        pub fn stats(&self) -> Option<strata_decklink::OutputStats> {
            match self {
                Out::Card(o) => Some(o.stats()),
                Out::Simulated { .. } => None,
            }
        }

        /// Les canaux de son embarqué (simulée : 16).
        pub fn audio_channels(&self) -> usize {
            match self {
                Out::Card(o) => o.audio_channels(),
                Out::Simulated { .. } => 16,
            }
        }

        /// Une image et son son (`channels` canaux entrelacés) : posée dans la file de la carte,
        /// refusée (file pleine) ou en erreur.
        pub fn push_av(&self, frame: &[u8], stride: usize, pcm: &[i32]) -> strata_decklink::Pushed {
            match self {
                Out::Card(o) if o.audio_channels() > 0 => o.push_av(frame, stride, pcm),
                Out::Card(o) => o.push(frame, stride),
                Out::Simulated { .. } => strata_decklink::Pushed::Queued,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_source_does_not_reopen_the_card() {
        let w = |flow: &str| WantedOut {
            card: "c0".into(),
            connector: 1,
            device: Some(0),
            genlock: Some(0),
            idle: Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true },
            flow: flow.into(),
            pair: None,
            sounds: vec![format!("{flow}/audio")],
        };
        let (a, b) = (w("sdi/c0/2"), w("pattern/bars"));
        assert!(a.same_session(&b), "only its source changes: the card stays open, genlocked");
        assert_ne!(a.feed(), b.feed());
        assert!(!a.same_session(&WantedOut { genlock: None, ..b.clone() }));
        assert!(!a.same_session(&WantedOut { connector: 2, ..b }));
    }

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

    /// La file d'une sortie se remplit d'une image par top ; un fil réveillé en retard doit les
    /// images des tops qu'il a ratés (au plus la profondeur de la file), pas une seule.
    #[test]
    fn a_late_thread_owes_the_pictures_of_the_ticks_it_missed() {
        let v = Video { width: 64, height: 36, rate: (100, 1), interlaced: false };
        let o = decklink_out::Out::open(None, &v, None, 3).unwrap();
        let timeout = Duration::from_millis(200);
        let t = o.wait(timeout, &v);
        assert_eq!(o.room(t), 1);
        let t = o.wait(timeout, &v);
        assert!((1..=2).contains(&o.room(t)));
        // Trois tops et demi sans passer : trois images dues (la profondeur), puis une par top.
        std::thread::sleep(Duration::from_millis(45));
        let t = o.wait(timeout, &v);
        assert_eq!(o.room(t), 3);
        assert_eq!(o.push_av(&[], 0, &[]), strata_decklink::Pushed::Queued);
        assert_eq!(queue_depth(), strata_decklink::QUEUE_DEPTH);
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
