//! La sonde en temps réel : l'image et le son d'une source, encodés par le Core en H.264 + AAC
//! basse latence (MP4 fragmenté, un fragment par image) et lus par le navigateur dans une
//! balise vidéo (MediaSource), comme LiveCut. L'image et le son arrivent ensemble : ils restent
//! calés.
//!
//! - Un encodeur par (source, largeur, avec ou sans son), partagé par ceux qui regardent ; arrêté
//!   5 s après le dernier.
//! - Le son : tous les canaux de la source, mixés en stéréo par le Core (impairs à gauche, pairs à
//!   droite), ou seulement ceux en solo (un seul : aux deux oreilles). Le solo change en direct,
//!   sans relancer l'encodeur.
//! - Sans image (son seul) : un flux de son seul.
use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use strata_mxl::{Mxl, Uuid, Video};

use super::{listen_mix, Source};
use crate::streams::{
    ffmpeg,
    live::{Channel, Hubs},
};

/// Les solos de chaque source (1 = le premier canal) : réglés par celui qui écoute.
pub type Solos = Arc<Mutex<HashMap<String, Vec<usize>>>>;

pub struct Monitor {
    pub channel: Arc<Channel>,
    viewers: AtomicUsize,
    idle_since: Mutex<Option<Instant>>,
    stop: AtomicBool,
    done: AtomicBool,
    source: Source,
    /// L'horloge du flux envoyé : (temps dans le flux, en s ; index MXL à 48 kHz du son à cet
    /// instant). Le navigateur en tire l'index du son qu'il joue, pour caler les vumètres.
    clock: Mutex<VecDeque<(f64, u64)>>,
    /// Le son est dans le flux.
    with_audio: bool,
}

/// Quelqu'un regarde : l'encodeur tourne tant qu'il en reste un.
pub struct Viewer(pub Arc<Monitor>);

impl Drop for Viewer {
    fn drop(&mut self) {
        if self.0.viewers.fetch_sub(1, Ordering::Relaxed) == 1 {
            *self.0.idle_since.lock().unwrap() = Some(Instant::now());
        }
    }
}

#[derive(Default)]
pub struct Monitors {
    map: Mutex<HashMap<String, Arc<Monitor>>>,
    hubs: Hubs,
}

impl Monitors {
    /// L'encodeur de cette source à cette largeur (lancé au besoin), et un regard de plus.
    pub fn watch(&self, src: Source, width: u32, audio: bool, mxl: Arc<Mxl>, solos: Solos) -> Viewer {
        let key = format!("{}|{width}|{}", src.key, audio as u8);
        let mut map = self.map.lock().unwrap();
        map.retain(|_, m| !m.done.load(Ordering::Relaxed));
        if let Some(m) = map.get(&key).filter(|m| m.source == src && !m.stop.load(Ordering::Relaxed)) {
            m.viewers.fetch_add(1, Ordering::Relaxed);
            return Viewer(m.clone());
        }
        if let Some(old) = map.remove(&key) {
            old.stop.store(true, Ordering::Relaxed);
        }
        let m = Arc::new(Monitor {
            channel: self.hubs.channel(&key),
            viewers: AtomicUsize::new(1),
            idle_since: Mutex::new(None),
            stop: AtomicBool::new(false),
            done: AtomicBool::new(false),
            source: src,
            clock: Mutex::new(VecDeque::new()),
            with_audio: audio,
        });
        let m2 = m.clone();
        let _ = std::thread::Builder::new().name(format!("probe-{key}")).spawn(move || {
            run(&m2, width, audio, &mxl, &solos);
            m2.channel.reset();
            m2.done.store(true, Ordering::Relaxed);
        });
        map.insert(key, m.clone());
        Viewer(m)
    }

    /// L'horloge du flux de cette source qu'on écoute (avec le son), ses derniers points.
    pub fn clock_of(&self, source: &str) -> Vec<(f64, u64)> {
        let map = self.map.lock().unwrap();
        map.values()
            .filter(|m| m.source.key == source && m.with_audio && !m.done.load(Ordering::Relaxed))
            .map(|m| m.clock.lock().unwrap().iter().rev().take(8).rev().copied().collect::<Vec<_>>())
            .find(|c| !c.is_empty())
            .unwrap_or_default()
    }

    pub fn stop_all(&self) {
        for m in self.map.lock().unwrap().drain().map(|(_, m)| m) {
            m.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Monitor {
    /// Plus personne depuis 5 s, ou arrêtée.
    fn finished(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
            || (self.viewers.load(Ordering::Relaxed) == 0 && self.idle_since.lock().unwrap().is_some_and(|t| t.elapsed() > Duration::from_secs(5)))
    }
}

/// Les options de ffmpeg : l'image v210 (si elle est là) et le son stéréo float32 en entrée, du
/// H.264 sans images B et de l'AAC en MP4 fragmenté (un fragment par image) en sortie.
pub fn monitor_args(video: Option<&Video>, width: u32, audio: bool) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    if let Some(v) = video {
        a.extend(s(&["-f", "v210", "-video_size"]));
        a.push(format!("{}x{}", v.width, v.height));
        a.push("-framerate".into());
        a.push(format!("{}/{}", v.rate.0, v.rate.1.max(1)));
        a.extend(s(&["-probesize", "32", "-analyzeduration", "0", "-thread_queue_size", "8", "-i", "pipe:0"]));
    }
    if audio {
        a.extend(s(&["-f", "f32le", "-ar", "48000", "-ac", "2", "-probesize", "32", "-analyzeduration", "0", "-thread_queue_size", "64", "-i", "pipe:3"]));
    }
    if let Some(v) = video {
        a.extend(s(&["-map", "0:v"]));
        if audio {
            a.extend(s(&["-map", "1:a"]));
        }
        let mut vf = vec!["format=yuv422p".to_string()];
        if v.interlaced {
            vf.push("setfield=tff".into());
            vf.push("bwdif=mode=send_frame".into());
        }
        let w = (width.min(v.width).max(160) / 2) * 2;
        vf.push(format!("scale={w}:-2:flags=fast_bilinear"));
        vf.push("format=yuv420p".into());
        a.extend(["-vf".into(), vf.join(",")]);
        let fps = (v.rate.0 / v.rate.1.max(1)).max(1);
        let kbps = (w as u64 * 4).clamp(800, 6000);
        a.extend(s(&["-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency", "-profile:v", "baseline", "-sc_threshold", "0"]));
        a.extend(["-g".into(), fps.to_string(), "-keyint_min".into(), fps.to_string()]);
        a.extend(["-b:v".into(), format!("{kbps}k"), "-maxrate".into(), format!("{kbps}k"), "-bufsize".into(), format!("{}k", kbps / 2)]);
    } else if audio {
        a.extend(s(&["-map", "0:a"]));
    }
    if audio {
        a.extend(s(&["-c:a", "aac", "-b:a", "160k", "-ar", "48000", "-ac", "2"]));
    }
    a.extend(s(&["-f", "mp4", "-movflags", "frag_keyframe+empty_moov+default_base_moof", "-frag_duration", "40000", "-flush_packets", "1", "pipe:1"]));
    a
}

/// Les lecteurs de la source, rouverts quand un flux apparaît, disparaît ou est recréé.
struct Readers {
    vid: Option<Uuid>,
    aids: Vec<Uuid>,
    video: Option<strata_mxl::VideoReader>,
    audio: Vec<Option<strata_mxl::AudioReader>>,
}

impl Readers {
    fn new(src: &Source) -> Readers {
        let aids: Vec<Uuid> = src.audio.iter().map(|a| super::flow_of(a)).collect();
        Readers { vid: src.video.as_deref().map(super::flow_of), audio: aids.iter().map(|_| None).collect(), aids, video: None }
    }

    fn refresh(&mut self, mxl: &Mxl) {
        if let Some(id) = self.vid {
            if !mxl.is_active(id) {
                self.video = None;
            } else if self.video.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                drop(self.video.take());
                self.video = mxl.video_reader(id).ok();
            }
        }
        for (i, id) in self.aids.iter().enumerate() {
            if !mxl.is_active(*id) {
                self.audio[i] = None;
            } else if self.audio[i].as_ref().is_none_or(|r| mxl.stale(*id, r.stamp)) {
                drop(self.audio[i].take());
                self.audio[i] = mxl.audio_reader(*id).ok();
            }
        }
    }

    fn channels(&self) -> usize {
        self.audio.iter().flatten().map(|r| r.channels).sum()
    }

    /// Les `n` échantillons à partir de `at`, tous les flux de son côte à côte, mixés en stéréo
    /// selon les solos. None : pas (encore) là.
    fn stereo(&self, at: u64, n: usize, solo: &[usize], buf: &mut Vec<f32>) -> Option<Vec<f32>> {
        let total = self.channels();
        if total == 0 {
            return None;
        }
        let mut frame = vec![0f32; n * total];
        let mut base = 0;
        for r in self.audio.iter().flatten() {
            if !r.read_at(at, n, buf) {
                return None;
            }
            for k in 0..n {
                frame[k * total + base..k * total + base + r.channels].copy_from_slice(&buf[k * r.channels..(k + 1) * r.channels]);
            }
            base += r.channels;
        }
        let solo: Vec<usize> = solo.iter().filter(|c| **c >= 1 && **c <= total).map(|c| c - 1).collect();
        let mut out = Vec::with_capacity(n * 2);
        for f in frame.chunks_exact(total) {
            let (l, r) = listen_mix(f, &solo);
            out.push(l);
            out.push(r);
        }
        Some(out)
    }

    /// Le dernier échantillon écrit par tous les flux de son.
    fn written(&self) -> Option<u64> {
        self.audio.iter().flatten().filter_map(|r| r.written()).min()
    }
}

fn run(m: &Monitor, width: u32, audio: bool, mxl: &Mxl, solos: &Solos) {
    let mut readers = Readers::new(&m.source);
    let mut failures = 0u32;
    while !m.finished() {
        readers.refresh(mxl);
        let video = readers.video.as_ref().map(|r| r.video);
        // Une image attendue mais absente : on attend qu'elle vienne.
        if readers.vid.is_some() && video.is_none() {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let with_audio = audio && !readers.aids.is_empty();
        if video.is_none() && !with_audio {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let started = Instant::now();
        let r = encode(m, width, with_audio, video, &mut readers, mxl, solos);
        if m.finished() {
            break;
        }
        if let Err(e) = r {
            failures += 1;
            if started.elapsed() > Duration::from_secs(10) {
                failures = 1;
            }
            tracing::warn!("analyzer {}: live picture: {e}", m.source.label);
            std::thread::sleep(Duration::from_millis(500 * failures.min(10) as u64));
        }
    }
}

fn encode(m: &Monitor, width: u32, audio: bool, video: Option<Video>, readers: &mut Readers, mxl: &Mxl, solos: &Solos) -> Result<(), String> {
    let args = monitor_args(video.as_ref(), width, audio);
    let mut p = ffmpeg::spawn(&args, video.is_some(), true, if audio { ffmpeg::Fd3::Write } else { ffmpeg::Fd3::None })?;
    let stdout = p.child.stdout.take().ok_or("no encoder output")?;
    let channel = m.channel.clone();
    let reader_thread = std::thread::spawn(move || channel.feed(stdout));
    // L'image et le son, écrits par deux fils : ffmpeg lit ses deux entrées à son rythme.
    let (vtx, vrx) = mpsc::sync_channel::<Arc<Vec<u8>>>(2);
    let (atx, arx) = mpsc::sync_channel::<Vec<u8>>(64);
    let vwriter = p.child.stdin.take().map(|mut w| {
        std::thread::spawn(move || {
            while let Ok(f) = vrx.recv() {
                if w.write_all(&f).is_err() {
                    break;
                }
            }
        })
    });
    let awriter = p.fd3.take().map(|mut w| {
        std::thread::spawn(move || {
            while let Ok(b) = arx.recv() {
                if w.write_all(&b).is_err() {
                    break;
                }
            }
        })
    });
    let period = match &video {
        Some(v) => Duration::from_secs_f64(v.rate.1.max(1) as f64 / v.rate.0.max(1) as f64),
        None => Duration::from_millis(20),
    };
    let rate = video.map_or((50, 1), |v| (v.rate.0.max(1) as u64, v.rate.1.max(1) as u64));
    let mut pool: Vec<Arc<Vec<u8>>> = (0..3).map(|_| Arc::new(Vec::new())).collect();
    let mut last: Option<Arc<Vec<u8>>> = None;
    let mut audio_at: Option<u64> = None;
    let mut next_grain: Option<u64> = None;
    let mut acc = 0u64;
    let mut buf = Vec::new();
    let mut next = Instant::now();
    let mut checked = Instant::now();
    // Le son envoyé depuis le début de ce flux (en échantillons) : le temps du flux.
    let mut sent = 0u64;
    let mut ticks = 0u32;
    m.clock.lock().unwrap().clear();
    let result: Result<(), String>;
    loop {
        if m.finished() {
            result = Ok(());
            break;
        }
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            readers.refresh(mxl);
            // L'image a changé de forme (ou est partie) : on relance l'encodeur.
            if readers.video.as_ref().map(|r| r.video) != video {
                result = Ok(());
                break;
            }
        }
        if let (Some(r), Some(v)) = (readers.video.as_ref(), video.as_ref()) {
            // Les images une par une, dans l'ordre, à quelques images derrière l'écrivain :
            // chacune montrée une fois (ni doublée ni sautée quand les deux horloges se
            // croisent), le son lu à l'instant exact de chacune.
            let (gn, gd) = r.grain_rate();
            let per = if v.interlaced { 2 } else { 1 };
            if let Some(head) = r.head() {
                let behind = per * LAG_FRAMES;
                let lead = |h: u64| (h.saturating_sub(behind)) / per * per;
                match next_grain {
                    // Trop loin derrière (l'encodeur a calé) ou devant l'écrivain (la source
                    // s'est arrêtée puis a repris) : on se recale.
                    Some(g) if g + per * 4 * LAG_FRAMES < head || g > head + per * 2 * LAG_FRAMES => next_grain = Some(lead(head)),
                    None => next_grain = Some(lead(head)),
                    _ => {}
                }
            }
            if let Some(g) = next_grain {
                let slot = pool.iter_mut().find(|b| Arc::strong_count(b) == 1 && !last.as_ref().is_some_and(|l| Arc::ptr_eq(b, l)));
                let mut got = false;
                if let Some(b) = slot {
                    if r.grain_into(g, Arc::get_mut(b).expect("only owner")) {
                        last = Some(b.clone());
                        got = true;
                    }
                }
                if got || r.head().is_some_and(|h| h >= g + 2 * per) {
                    // Le son de cette image : à l'instant de son premier grain.
                    audio_at = Some((g as u128 * 48_000 * gd as u128 / gn.max(1) as u128) as u64);
                    next_grain = Some(g + per);
                } else {
                    // Pas encore écrite (on a rattrapé l'écrivain) : on l'attend, l'image d'avant
                    // reste, sans son pour cette période.
                    audio_at = None;
                }
            }
            let frame = last.clone().unwrap_or_else(|| Arc::new(black(v)));
            if let Err(mpsc::TrySendError::Disconnected(_)) = vtx.try_send(frame) {
                result = Err(p.log.lock().unwrap().last_error().unwrap_or_else(|| "the encoder stopped".into()));
                break;
            }
        }
        if audio {
            // Le son de cette période (48 000 × durée, au fil des fractions).
            acc += 48_000 * rate.1;
            let n = (acc / rate.0) as usize;
            acc %= rate.0;
            if video.is_none() {
                // Son seul : 100 ms derrière ce qui est écrit, à la suite.
                if let Some(w) = readers.written() {
                    if audio_at.is_none_or(|a| w.abs_diff(a) > 9_600) {
                        audio_at = Some(w.saturating_sub(4_800));
                    }
                }
            }
            // Un point de l'horloge du flux, cinq fois par seconde.
            if let Some(at) = audio_at {
                ticks += 1;
                if ticks % 10 == 1 {
                    let mut c = m.clock.lock().unwrap();
                    c.push_back((sent as f64 / 48_000.0, at));
                    while c.len() > 64 {
                        c.pop_front();
                    }
                }
            }
            sent += n as u64;
            let solo = solos.lock().unwrap().get(&m.source.key).cloned().unwrap_or_default();
            let pcm = audio_at.and_then(|at| readers.stereo(at, n, &solo, &mut buf)).unwrap_or_else(|| vec![0f32; n * 2]);
            if video.is_none() {
                if let Some(a) = audio_at.as_mut() {
                    *a += n as u64;
                }
            }
            let bytes: Vec<u8> = pcm.iter().flat_map(|x| x.to_le_bytes()).collect();
            if let Err(mpsc::TrySendError::Disconnected(_)) = atx.try_send(bytes) {
                result = Err(p.log.lock().unwrap().last_error().unwrap_or_else(|| "the encoder stopped".into()));
                break;
            }
        }
        if !p.running() {
            result = Err(p.log.lock().unwrap().last_error().unwrap_or_else(|| "the encoder stopped".into()));
            break;
        }
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_secs(1) {
            next = now;
        }
    }
    drop(vtx);
    drop(atx);
    p.stop();
    if let Some(t) = vwriter {
        let _ = t.join();
    }
    if let Some(t) = awriter {
        let _ = t.join();
    }
    let _ = reader_thread.join();
    result
}

/// Les images de retard de la sonde sur l'écrivain : de quoi ne jamais lire une image pas
/// encore écrite (son son est posé juste après elle).
const LAG_FRAMES: u64 = 3;

/// Une image noire v210.
fn black(v: &Video) -> Vec<u8> {
    let stride = strata_mxl::v210_stride(v.width);
    let uyvy: Vec<u8> = (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect();
    let mut line = vec![0u8; stride];
    strata_mxl::uyvy_to_v210(&uyvy, &mut line, v.width as usize);
    line.repeat(v.height as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_follow_the_source() {
        let v = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        let a = monitor_args(Some(&v), 960, true).join(" ");
        assert!(a.contains("-f v210 -video_size 1920x1080 -framerate 25/1"), "{a}");
        assert!(a.contains("bwdif=mode=send_frame") && a.contains("scale=960:-2"), "{a}");
        assert!(a.contains("-map 0:v -map 1:a") && a.contains("-g 25") && a.contains("-c:a aac"), "{a}");
        assert!(a.ends_with("-frag_duration 40000 -flush_packets 1 pipe:1"), "{a}");
        let s = monitor_args(None, 960, true).join(" ");
        assert!(s.contains("-map 0:a") && !s.contains("v210") && !s.contains("libx264"), "{s}");
        let p = monitor_args(Some(&Video { width: 1280, height: 720, rate: (50, 1), interlaced: false }), 480, false).join(" ");
        assert!(!p.contains("aac") && !p.contains("bwdif") && p.contains("scale=480:-2"), "{p}");
    }
}
