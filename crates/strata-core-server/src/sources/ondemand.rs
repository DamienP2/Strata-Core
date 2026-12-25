//! Les sources du réseau que le Core reçoit lui-même : les sources NDI (image pleine qualité, ou
//! le flux réduit, et son) et les flux audio AES67 / Dante annoncés par SAP. Une source active est
//! reçue en permanence (`keep_active`) ; une source inactive regardée dans le Core (un aperçu)
//! l'est le temps qu'on la regarde, puis arrêtée 20 s après. Écrites en MXL comme les autres.
//!
//! - NDI : l'image passe par une petite réserve (4 images) et part vers MXL à cadence fixe, le
//!   son suit au rythme des images : pas d'à-coups même si le réseau en a.
//! - AES67 : ffmpeg lit le flux d'après son SDP (RTP L24/L16) et rend du float32.
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io::Read,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use strata_mxl::{Mxl, Video};

use crate::hardware::ndi;
use crate::streams::ffmpeg;

/// Plus regardée depuis : arrêtée.
const IDLE: Duration = Duration::from_secs(20);

/// Ce que la sonde doit recevoir.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    Ndi(String),
    Aes67 { sdp: String, channels: u16 },
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct RxStatus {
    pub state: String,
    pub format: Option<String>,
    pub frames: u64,
    pub fps: f64,
    pub channels: u32,
    pub repeated: u64,
    pub error: Option<String>,
    /// Les mesures de fluidité de la réception (file, images répétées ou jetées, gigue du fil),
    /// refaites chaque seconde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluidity: Option<crate::hardware::fluidity::Point>,
}

struct Rx {
    want: Want,
    limits: super::meta::Limits,
    /// Regardée dans le Core sans être active : arrêtée seule une fois plus regardée.
    peek: AtomicBool,
    stop: AtomicBool,
    last: Mutex<Instant>,
    status: Mutex<RxStatus>,
    done: AtomicBool,
}

#[derive(Default)]
pub struct OnDemand {
    map: Mutex<HashMap<String, Arc<Rx>>>,
}

impl OnDemand {
    /// La source est voulue : reçue (lancée au besoin) au moins 20 s encore. `peek` : seulement
    /// regardée dans le Core (elle n'est pas active).
    pub fn touch(&self, key: &str, want: Want, limits: super::meta::Limits, peek: bool, mxl: Arc<Mxl>, data_dir: &std::path::Path) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, r| !r.done.load(Ordering::Relaxed));
        if let Some(r) = map.get(key).filter(|r| r.want == want && r.limits == limits) {
            *r.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
            if !peek {
                r.peek.store(false, Ordering::Relaxed);
            }
            return;
        }
        if let Some(old) = map.remove(key) {
            old.stop.store(true, Ordering::Relaxed);
        }
        let rx = Arc::new(Rx {
            want,
            limits,
            peek: AtomicBool::new(peek),
            stop: AtomicBool::new(false),
            last: Mutex::new(Instant::now()),
            status: Mutex::new(RxStatus { state: "starting".into(), ..Default::default() }),
            done: AtomicBool::new(false),
        });
        let (r2, k2, dir) = (rx.clone(), key.to_string(), data_dir.to_path_buf());
        let _ = std::thread::Builder::new().name(format!("probe-in-{k2}")).spawn(move || {
            // Ce qu'elle prend (Sources › Consommation).
            let _use = super::usage::this_thread(&k2);
            match r2.want.clone() {
                Want::Ndi(name) => run_ndi(&r2, &k2, &name, &mxl),
                Want::Aes67 { sdp, channels } => run_aes67(&r2, &k2, &sdp, channels, &mxl, &dir),
            }
            r2.done.store(true, Ordering::Relaxed);
        });
        map.insert(key.to_string(), rx);
    }

    /// L'état de chaque source reçue, par sa clé.
    pub fn statuses(&self) -> Vec<(String, RxStatus)> {
        let map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        map.iter().map(|(k, rx)| (k.clone(), rx.status.lock().unwrap_or_else(|e| e.into_inner()).clone())).collect()
    }

    pub fn status(&self, key: &str) -> Option<RxStatus> {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).get(key).map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// Arrête ce qui n'est plus voulu (sauf un aperçu en cours dans le Core, qui s'arrête seul).
    pub fn keep_only(&self, keep: impl Fn(&str) -> bool) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|k, r| {
            let ok = keep(k) || r.peek.load(Ordering::Relaxed);
            if !ok {
                r.stop.store(true, Ordering::Relaxed);
            }
            ok
        });
    }

    pub fn stop_all(&self) {
        for r in self.map.lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, r)| r) {
            r.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Rx {
    fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.last.lock().unwrap_or_else(|e| e.into_inner()).elapsed() > IDLE
    }

    fn set(&self, f: impl FnOnce(&mut RxStatus)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

/// Les sources NDI vues sur le réseau, tenues à jour par un fil (la recherche NDI attend :
/// jamais dans une requête).
pub fn ndi_names() -> Vec<String> {
    // Plus demandée (NDI coupé, aucune entrée NDI) : on ne cherche plus.
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    const FOLLOW: Duration = Duration::from_secs(60);
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    static CACHE: OnceLock<Arc<Mutex<Vec<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        let c = Arc::new(Mutex::new(Vec::new()));
        let c2 = c.clone();
        let _ = std::thread::Builder::new().name("ndi-find".into()).spawn(move || loop {
            if ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| t.elapsed() > FOLLOW) {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            match ndi::sources(1500) {
                Ok(list) => *c2.lock().unwrap_or_else(|e| e.into_inner()) = list,
                // Pas de bibliothèque NDI : rien à chercher, on réessaie de temps en temps.
                Err(_) => std::thread::sleep(Duration::from_secs(25)),
            }
            std::thread::sleep(Duration::from_secs(5));
        });
        c
    });
    cache.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// La profondeur visée de la réserve d'une source NDI, en images : ce qui attend, en régime, au
/// moment d'en sortir une. Deux : une image de marge contre la gigue du réseau, 40 à 80 ms de
/// latence en 25 i/s.
const NDI_DEPTH: usize = 2;
/// La réserve restée au-dessus de sa profondeur visée pendant ce temps : une image est sautée
/// (la source va plus vite que l'heure du serveur, ou une rafale a laissé de la latence).
const NDI_SETTLE: Duration = Duration::from_secs(10);

/// Du son d'une autre fréquence ramené à 48 kHz (celle de MXL), par interpolation linéaire,
/// continue d'un paquet à l'autre (une source NDI à 44,1 kHz, 96 kHz…).
#[derive(Default)]
struct To48k {
    rate: u32,
    ch: usize,
    /// La position du prochain échantillon rendu, en échantillons de la source, comptée depuis le
    /// premier du paquet suivant (−1 : le dernier du paquet d'avant, gardé dans `last`).
    pos: f64,
    last: Vec<f32>,
}

impl To48k {
    /// Les échantillons entrelacés `pcm` (`ch` canaux à `rate` Hz), à 48 kHz, ajoutés à `out`.
    fn push(&mut self, rate: u32, ch: usize, pcm: &[f32], out: &mut VecDeque<f32>) {
        if ch == 0 || rate == 0 {
            return;
        }
        if rate == 48_000 {
            out.extend(pcm);
            return;
        }
        if rate != self.rate || ch != self.ch {
            *self = To48k { rate, ch, pos: 0.0, last: Vec::new() };
        }
        let n = pcm.len() / ch;
        if n == 0 {
            return;
        }
        let step = rate as f64 / 48_000.0;
        let frame = |i: i64| -> &[f32] {
            if i < 0 {
                &self.last
            } else {
                &pcm[i as usize * ch..(i as usize + 1) * ch]
            }
        };
        let mut pos = self.pos;
        // Sans paquet d'avant, on part du premier échantillon de celui-ci.
        if self.last.is_empty() && pos < 0.0 {
            pos = 0.0;
        }
        while pos <= (n - 1) as f64 {
            let i = pos.floor() as i64;
            let t = (pos - i as f64) as f32;
            let (a, b) = (frame(i), if i + 1 < n as i64 { frame(i + 1) } else { frame(i) });
            out.extend(a.iter().zip(b).map(|(a, b)| a + (b - a) * t));
            pos += step;
        }
        self.pos = pos - n as f64;
        self.last = pcm[(n - 1) * ch..n * ch].to_vec();
    }
}

fn run_ndi(rx: &Rx, key: &str, name: &str, mxl: &Mxl) {
    let vid = strata_mxl::flow_id(key);
    let aid = strata_mxl::flow_id(&crate::streams::audio_of(key));
    let label = format!("NDI {name} (Strata Core)");
    while !rx.over() {
        let mut recv = match ndi::FullReceiver::open(name, rx.limits.bandwidth == "low") {
            Ok(r) => r,
            Err(e) => {
                rx.set(|s| {
                    s.state = "error".into();
                    s.error = Some(e.clone());
                });
                std::thread::sleep(Duration::from_secs(3));
                continue;
            }
        };
        rx.set(|s| {
            s.state = "waiting".into();
            s.error = None;
        });
        let mut vw: Option<(strata_mxl::VideoWriter, Video)> = None;
        let mut aw: Option<(strata_mxl::AudioWriter, usize)> = None;
        let mut frames: VecDeque<Vec<u8>> = VecDeque::new();
        let mut audio: VecDeque<f32> = VecDeque::new();
        let mut last: Option<Vec<u8>> = None;
        let (mut written, mut repeated, mut window, mut window_start) = (0u64, 0u64, 0u64, Instant::now());
        // Le prochain grain à écrire (son index) : les images partent vers MXL sur sa grille,
        // une par grain, chacune à l'instant du sien (jamais en avance).
        let mut slot: Option<u64> = None;
        let mut primed = false;
        // Le moins qu'il y ait eu en réserve, au moment de sortir une image, depuis `settle`.
        let (mut low, mut settle) = (usize::MAX, Instant::now());
        let mut acc = 0u64;
        let mut heard = Instant::now();
        // Ce que le journal a déjà dit du son de cette source (une fois par réception).
        let opened = Instant::now();
        let (mut told_audio, mut told_silence, mut told_writer) = (false, false, false);
        let mut resample = To48k::default();
        // Les mesures de fluidité : le retard du fil sur ses échéances, la file, ce qui en tombe.
        let mut rec = crate::hardware::fluidity::Recorder::default();
        let mut depth = crate::hardware::fluidity::Extreme::max();
        let mut overflow = 0u64;
        // Une cadence plafonnée saute des images exprès : elles ne sont pas des pertes.
        let counted = (rx.limits.max_fps == 0) as u64;
        // Le fil de cadence, à la priorité des fils média (`rt::paced`).
        rec.wake.realtime = crate::hardware::rt::paced();
        while !rx.over() {
            // Ce qui arrive, jusqu'à l'instant du prochain grain.
            let due = slot.zip(vw.as_ref()).map(|(at, (w, _))| w.time_of(at));
            let wait = match due {
                Some(due) if primed => (due.saturating_sub(mxl.now_ns()) / 1_000_000).min(40) as u32,
                _ => 40,
            };
            match recv.capture(wait) {
                ndi::Capture::Video { width, height, rate, uyvy } => {
                    heard = Instant::now();
                    // Une cadence plafonnée : écrite plus lentement (des images sautées).
                    let rate = rx.limits.apply(Video { width, height, rate, interlaced: false }).rate;
                    let v = Video { width, height, rate, interlaced: false };
                    if vw.as_ref().is_none_or(|(_, cur)| *cur != v) {
                        drop(vw.take());
                        match mxl.video_writer(vid, &label, &v) {
                            Ok(w) => vw = Some((w, v)),
                            Err(e) => {
                                rx.set(|s| s.error = Some(e.clone()));
                                continue;
                            }
                        }
                        frames.clear();
                        primed = false;
                        slot = None;
                        rx.set(|s| s.format = Some(crate::streams::engine::format_name(&v)));
                    }
                    frames.push_back(uyvy);
                    while frames.len() > 12 {
                        frames.pop_front();
                        overflow += counted;
                    }
                    if !primed && frames.len() >= NDI_DEPTH {
                        primed = true;
                        slot = None;
                        (low, settle) = (usize::MAX, Instant::now());
                    }
                }
                ndi::Capture::Audio { rate, channels, pcm } => {
                    heard = Instant::now();
                    if !told_audio {
                        told_audio = true;
                        let again = if told_silence { " (après une absence)" } else { "" };
                        if rate == 48_000 {
                            tracing::info!("NDI {name} : audio {channels} canaux 48 kHz reçu{again}");
                        } else {
                            tracing::info!("NDI {name} : audio {channels} canaux {rate} Hz reçu, ramené à 48 kHz{again}");
                        }
                    }
                    if (8_000..=192_000).contains(&rate) && channels > 0 {
                        if aw.as_ref().is_none_or(|(_, c)| *c != channels) {
                            drop(aw.take());
                            aw = match mxl.audio_writer(aid, &label, channels as u32) {
                                Ok(w) => Some((w, channels)),
                                Err(e) => {
                                    if !told_writer {
                                        told_writer = true;
                                        tracing::warn!("NDI {name} : son reçu mais pas écrit en MXL ({e})");
                                    }
                                    None
                                }
                            };
                            audio.clear();
                            resample = To48k::default();
                            rx.set(|s| s.channels = channels as u32);
                        }
                        resample.push(rate, channels, &pcm, &mut audio);
                        let max = 48_000 * channels;
                        while audio.len() > max {
                            audio.pop_front();
                        }
                    }
                }
                ndi::Capture::Nothing => {}
            }
            if heard.elapsed() > Duration::from_secs(5) {
                rx.set(|s| s.state = "waiting".into());
            }
            // L'image arrive, le son jamais : dit une fois.
            if !told_audio && !told_silence && vw.is_some() && opened.elapsed() > Duration::from_secs(10) {
                told_silence = true;
                tracing::warn!("NDI {name} : image reçue, aucun audio reçu depuis 10 s");
            }
            let Some((w, v)) = vw.as_mut() else { continue };
            if !primed {
                continue;
            }
            let step = 1 + v.interlaced as u64;
            let now = mxl.now_ns();
            let mut at = *slot.get_or_insert_with(|| w.index_at(now) + step);
            if now < w.time_of(at) {
                continue;
            }
            let period = Duration::from_secs_f64(v.rate.1 as f64 / v.rate.0.max(1) as f64);
            rec.wake.note(Duration::from_nanos(now - w.time_of(at)), period);
            // Plus de deux images de retard (machine chargée), ou l'heure revenue en arrière : on
            // repart du grain de maintenant.
            if w.index_at(now) > at + 2 * step || w.time_of(at) > now + 1_000_000_000 {
                at = w.index_at(now);
            }
            slot = Some(at + step);
            depth.note(frames.len() as u32);
            low = low.min(frames.len());
            match frames.pop_front() {
                Some(f) => {
                    last = Some(f);
                    window += 1;
                }
                // La réserve vide : l'image d'avant est répétée, et la réserve y gagne une image
                // de marge (celle qui arrive attendra un tour).
                None => repeated += 1,
            }
            // La réserve restée trop pleine : une image sautée, la latence revient à sa visée.
            if settle.elapsed() >= NDI_SETTLE {
                if low > NDI_DEPTH {
                    if let Some(f) = frames.pop_front() {
                        last = Some(f);
                        overflow += counted;
                    }
                }
                (low, settle) = (usize::MAX, Instant::now());
            }
            // Jamais plus que ceci (une rafale ; plus court encore quand la cadence est plafonnée :
            // les images en trop sont sautées).
            let keep = if rx.limits.max_fps > 0 { 2 } else { 8 };
            while frames.len() > keep {
                frames.pop_front();
                overflow += counted;
            }
            if let Some(f) = last.as_ref() {
                let _ = w.write_uyvy_at(f, v.width as usize * 2, at);
                written += 1;
            }
            // Le son de cette image.
            acc += 48_000 * v.rate.1 as u64;
            let n = (acc / v.rate.0.max(1) as u64) as usize;
            acc %= v.rate.0.max(1) as u64;
            if let Some((a, ch)) = aw.as_mut() {
                let want = n * *ch;
                let mut pcm: Vec<f32> = audio.drain(..want.min(audio.len())).collect();
                pcm.resize(want, 0.0);
                let _ = match w.last_frame_audio_index() {
                    Some(at) => a.write_at(at, &pcm),
                    None => a.write_interleaved(&pcm),
                };
            }
            if window_start.elapsed() >= Duration::from_secs(1) {
                let fps = window as f64 / window_start.elapsed().as_secs_f64();
                let flow = crate::hardware::fluidity::InputTiming {
                    lost: overflow,
                    dropped: w.dropped(),
                    holes: w.holes(),
                    repeated,
                    queue: Some(frames.len() as u32),
                    queue_max: depth.get(),
                    ahead: Some(w.ahead()),
                    drift_ppm: None,
                };
                let point = rec.point(None, None, Some(flow));
                rx.set(|s| {
                    s.fluidity = Some(point);
                    s.state = if heard.elapsed() < Duration::from_secs(2) { "running".into() } else { "waiting".into() };
                    s.frames = written;
                    s.fps = (fps * 10.0).round() / 10.0;
                    s.repeated = repeated;
                });
                window = 0;
                window_start = Instant::now();
            }
        }
    }
    rx.set(|s| s.state = "stopped".into());
}

fn run_aes67(rx: &Rx, key: &str, sdp: &str, channels: u16, mxl: &Mxl, data_dir: &std::path::Path) {
    let aid = strata_mxl::flow_id(&crate::streams::audio_of(key));
    let ch = channels.max(1) as usize;
    let dir = data_dir.join("tmp");
    let _ = std::fs::create_dir_all(&dir);
    // Un fichier par réception : l'ancienne, qui finit, n'efface pas celui de la nouvelle.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let file = dir.join(format!("sap-{}-{}.sdp", strata_mxl::flow_id(key), SEQ.fetch_add(1, Ordering::Relaxed)));
    if std::fs::write(&file, sdp).is_err() {
        rx.set(|s| s.error = Some("cannot write the SDP".into()));
        return;
    }
    let label = format!("AES67 {key} (Strata Core)");
    // L'ancienne réception peut tenir encore un instant son flux (d'un autre nombre de canaux).
    let started = Instant::now();
    let mut aw = loop {
        match mxl.audio_writer(aid, &label, ch as u32) {
            Ok(w) => break w,
            Err(_) if started.elapsed() < Duration::from_secs(5) && !rx.over() => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => {
                rx.set(|s| s.error = Some(e));
                let _ = std::fs::remove_file(&file);
                return;
            }
        }
    };
    rx.set(|s| s.channels = ch as u32);
    while !rx.over() {
        let args: Vec<String> = [
            "-protocol_whitelist",
            "file,udp,rtp",
            "-thread_queue_size",
            "1024",
            "-i",
            &file.to_string_lossy(),
            "-map",
            "0:a:0",
            "-c:a",
            "pcm_f32le",
            "-ar",
            "48000",
            "-f",
            "f32le",
            "pipe:1",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut p = match ffmpeg::spawn(&args, false, true, ffmpeg::Fd3::None) {
            Ok(p) => p,
            Err(e) => {
                rx.set(|s| s.error = Some(e.clone()));
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
        };
        let _use = super::usage::process(key, p.child.id());
        let Some(mut out) = p.child.stdout.take() else { break };
        // Le flux lu par un fil (la lecture bloque) ; ici, l'écriture et l'arrêt.
        let (tx, rxq) = std::sync::mpsc::sync_channel::<Vec<u8>>(64);
        let reader = std::thread::spawn(move || {
            let mut buf = vec![0u8; 480 * 4 * 64];
            loop {
                match out.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut carry: Vec<u8> = Vec::new();
        let (mut samples, mut window_start) = (0u64, Instant::now());
        rx.set(|s| {
            s.state = "waiting".into();
            s.error = None;
        });
        loop {
            if rx.over() {
                break;
            }
            match rxq.recv_timeout(Duration::from_millis(500)) {
                Ok(b) => {
                    carry.extend_from_slice(&b);
                    let whole = carry.len() / (4 * ch) * (4 * ch);
                    let pcm: Vec<f32> = carry[..whole].as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect();
                    carry.drain(..whole);
                    samples += (pcm.len() / ch) as u64;
                    let _ = aw.write_interleaved(&pcm);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if window_start.elapsed() >= Duration::from_secs(1) {
                let got = samples;
                rx.set(|s| {
                    s.state = if got > 0 { "running".into() } else { "waiting".into() };
                    s.frames = got;
                    s.format = Some(format!("{ch} ch · 48 kHz"));
                });
                samples = 0;
                window_start = Instant::now();
            }
        }
        p.stop();
        let _ = reader.join();
        if !rx.over() {
            let why = p.log.lock().unwrap_or_else(|e| e.into_inner()).last_error();
            rx.set(|s| {
                s.state = "error".into();
                s.error = why.clone();
            });
            std::thread::sleep(Duration::from_secs(3));
        }
    }
    let _ = std::fs::remove_file(&file);
    rx.set(|s| s.state = "stopped".into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_at_48k_passes_through() {
        let mut r = To48k::default();
        let mut out = VecDeque::new();
        r.push(48_000, 2, &[0.1, 0.2, 0.3, 0.4], &mut out);
        assert_eq!(out, [0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn audio_at_44k1_is_brought_to_48k_without_seams() {
        // Une rampe (un canal, puis le même en négatif) : une seconde à 44,1 kHz.
        let src: Vec<f32> = (0..44_100).flat_map(|k| [k as f32, -(k as f32)]).collect();
        let mut whole = VecDeque::new();
        To48k::default().push(44_100, 2, &src, &mut whole);
        // Par paquets de tailles quelconques : le même son.
        let mut cut = VecDeque::new();
        let mut r = To48k::default();
        for part in src.chunks(2 * 1000).flat_map(|c| c.chunks(2 * 333)) {
            r.push(44_100, 2, part, &mut cut);
        }
        assert_eq!(whole.len(), cut.len());
        assert!(whole.iter().zip(&cut).all(|(a, b)| (a - b).abs() < 1e-3));
        // 48 000 échantillons à 1 près, la rampe tenue (pas de saut entre paquets).
        let n = cut.len() / 2;
        assert!(n.abs_diff(48_000) <= 1, "{n}");
        let left: Vec<f32> = cut.iter().step_by(2).copied().collect();
        let right: Vec<f32> = cut.iter().skip(1).step_by(2).copied().collect();
        let slope = 44_100.0 / 48_000.0;
        assert!(left.windows(2).all(|w| (w[1] - w[0] - slope).abs() < 1e-2));
        assert!(left.iter().zip(&right).all(|(l, r)| (l + r).abs() < 1e-3));
    }
}
