//! Les sources écrites par une appli (MXL) : le Core ne les reçoit pas, il regarde leur écriture
//! tant qu'on lui demande leur état (la sonde, `/api/sources/status`), et en donne la réception
//! sous la même forme qu'une source reçue à la demande : images par seconde, images écrites,
//! images manquantes (un créneau passé sans image : un lecteur répète la précédente).
//! Un fil par source regardée, réveillé deux fois par image ; arrêté 20 s après la dernière
//! demande.
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use strata_mxl::{sync::Avail, Mxl, Uuid};

use super::ondemand::RxStatus;

/// Plus demandée depuis : plus regardée.
const IDLE: Duration = Duration::from_secs(20);

struct Watch {
    last: Mutex<Instant>,
    status: Mutex<RxStatus>,
    done: AtomicBool,
}

static WATCHES: Mutex<Option<HashMap<String, Arc<Watch>>>> = Mutex::new(None);

/// L'écriture du flux vidéo `video` d'une source d'appli (`key`), regardée au moins 20 s encore ;
/// `audio` : ses flux de son (le nombre de canaux).
pub fn status(mxl: Arc<Mxl>, key: &str, video: &str, audio: Option<&str>) -> RxStatus {
    let mut map = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(HashMap::new);
    map.retain(|_, w| !w.done.load(Ordering::Relaxed));
    if let Some(w) = map.get(key) {
        *w.last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        return w.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
    }
    let w = Arc::new(Watch {
        last: Mutex::new(Instant::now()),
        status: Mutex::new(RxStatus { state: "starting".into(), ..RxStatus::default() }),
        done: AtomicBool::new(false),
    });
    let (id, aid) = (super::flow_of(video), audio.map(super::flow_of));
    let w2 = w.clone();
    let spawned = std::thread::Builder::new().name("app-flow-watch".into()).spawn(move || {
        watch(&w2, &mxl, id, aid);
        w2.done.store(true, Ordering::Relaxed);
    });
    if spawned.is_err() {
        w.done.store(true, Ordering::Relaxed);
    }
    let st = w.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
    map.insert(key.to_string(), w);
    st
}

/// Quelque chose s'écrit-il dans ce flux en ce moment ? Un écrivain peut garder son flux ouvert sans
/// plus rien y mettre (un player au noir) : jugé sur le dernier grain, vieux d'une seconde au plus.
pub fn fresh(mxl: &Mxl, id: Uuid, video: bool) -> bool {
    if !mxl.is_active(id) {
        return false;
    }
    if !video {
        return mxl.audio_reader(id).is_ok_and(|r| r.written().is_some_and(|h| r.now().saturating_sub(h) <= 48_000));
    }
    mxl.video_reader(id).is_ok_and(|r| {
        let (num, den) = r.grain_rate();
        r.head().is_some_and(|h| r.now_index().saturating_sub(h) <= num / den.max(1))
    })
}

/// Compte les images de l'écrivain dans une fenêtre glissante d'une seconde.
#[derive(Default)]
struct Count {
    /// L'image à regarder ensuite (son premier grain).
    pos: Option<u64>,
    frames: u64,
    missing: u64,
}

impl Count {
    /// Les images entières jusqu'à `head` (le dernier grain écrit) ; `step` : grains par image ;
    /// `far` : au-delà de ce retard (en grains), on repart de la tête sans compter.
    fn advance(&mut self, head: u64, step: u64, far: u64, avail: impl Fn(u64) -> Avail) {
        let step = step.max(1);
        let top = (head + 1).saturating_sub(step) / step * step;
        let pos = match self.pos {
            Some(p) if top.saturating_sub(p) <= far => p,
            // Le premier regard, ou trop de retard (le flux a repris) : depuis la tête.
            _ => top + step,
        };
        let mut p = pos;
        while p <= top {
            match avail(p) {
                Avail::Ready => self.frames += 1,
                Avail::Missing => self.missing += 1,
                // Déjà écrasée (ce regard a trop tardé) : ni vue ni manquante.
                Avail::TooOld => {}
                Avail::NotYet => break,
            }
            p += step;
        }
        self.pos = Some(p);
    }
}

fn watch(w: &Watch, mxl: &Mxl, id: Uuid, aid: Option<Uuid>) {
    let set = |f: &dyn Fn(&mut RxStatus)| f(&mut w.status.lock().unwrap_or_else(|e| e.into_inner()));
    let mut reader: Option<strata_mxl::VideoReader> = None;
    let mut channels = 0u32;
    let mut count = Count::default();
    let mut checked = Instant::now() - Duration::from_secs(1);
    // Les images d'il y a une seconde (le débit).
    let mut window: std::collections::VecDeque<(Instant, u64)> = std::collections::VecDeque::new();
    while w.last.lock().unwrap_or_else(|e| e.into_inner()).elapsed() < IDLE {
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            if mxl.is_active(id) {
                if reader.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(reader.take());
                    reader = mxl.video_reader(id).ok();
                    count.pos = None;
                    channels = aid.filter(|a| mxl.is_active(*a)).and_then(|a| mxl.audio_reader(a).ok()).map_or(0, |r| r.channels as u32);
                }
            } else {
                reader = None;
            }
        }
        let Some(r) = reader.as_ref() else {
            set(&|s| {
                s.state = "waiting".into();
                s.fps = 0.0;
            });
            window.clear();
            std::thread::sleep(Duration::from_millis(250));
            continue;
        };
        let (num, den) = r.grain_rate();
        let step = 1 + r.video.interlaced as u64;
        if let Some(head) = r.head() {
            count.advance(head, step, num / den.max(1) * 2, |i| r.avail(i));
            let fresh = r.now_index().saturating_sub(head) <= num / den.max(1);
            let now = Instant::now();
            window.push_back((now, count.frames));
            while window.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(1)) {
                window.pop_front();
            }
            let fps = match window.front() {
                Some((t, n)) if now.duration_since(*t) >= Duration::from_millis(500) => (count.frames - n) as f64 / now.duration_since(*t).as_secs_f64(),
                _ => 0.0,
            };
            let format = crate::hardware::playout::format_of(&r.video);
            set(&|s| {
                s.state = if fresh { "running" } else { "waiting" }.into();
                s.format = Some(format.clone());
                s.frames = count.frames;
                s.repeated = count.missing;
                s.fps = (fps * 100.0).round() / 100.0;
                s.channels = channels;
                s.error = None;
            });
        }
        // Deux regards par image.
        let period = Duration::from_secs_f64(den as f64 * step as f64 / num.max(1) as f64);
        std::thread::sleep((period / 2).clamp(Duration::from_millis(5), Duration::from_millis(50)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_pictures_and_holes() {
        let mut c = Count::default();
        let ready = |hole: u64| move |i: u64| if i == hole { Avail::Missing } else { Avail::Ready };
        // Premier regard : rien de compté, on part de la tête.
        c.advance(100, 1, 100, ready(0));
        assert_eq!((c.frames, c.missing, c.pos), (0, 0, Some(101)));
        c.advance(110, 1, 100, ready(105));
        assert_eq!((c.frames, c.missing), (9, 1));
        // Entrelacé : une image par paire de trames ; la tête au milieu d'une image l'attend.
        let mut c = Count::default();
        c.advance(9, 2, 100, ready(u64::MAX));
        assert_eq!(c.pos, Some(10));
        c.advance(14, 2, 100, ready(u64::MAX));
        assert_eq!((c.frames, c.pos), (2, Some(14)));
        // Trop de retard : on repart de la tête.
        c.advance(1000, 2, 100, ready(u64::MAX));
        assert_eq!((c.frames, c.pos), (2, Some(1000)));
    }

    /// Avec la vraie bibliothèque (`STRATA_MXL_LIB=…/libmxl.so … -- --ignored`) : une appli
    /// factice écrit du 720p50 à l'heure, une image sur dix manquante.
    #[test]
    #[ignore]
    fn watches_an_app_writing_50p() {
        let dir = std::env::temp_dir().join(format!("strata-written-{}", std::process::id()));
        let mxl = Arc::new(Mxl::open_at(&dir).unwrap());
        let v = strata_mxl::Video { width: 1280, height: 720, rate: (50, 1), interlaced: false };
        let name = "test/written/50p";
        let id = strata_mxl::flow_id(name);
        let mut w = mxl.video_writer(id, "test", &v).unwrap();
        let frame = vec![128u8; 1280 * 2 * 720];
        let m2 = mxl.clone();
        let writer = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(4);
            let mut last = None;
            while Instant::now() < end {
                let i = w.index_at(m2.now_ns());
                if last != Some(i) {
                    last = Some(i);
                    if !i.is_multiple_of(10) {
                        w.write_uyvy_at(&frame, 2560, i).unwrap();
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        std::thread::sleep(Duration::from_millis(300));
        let first = status(mxl.clone(), "mxl/test", name, None);
        assert_eq!(first.state, "starting");
        std::thread::sleep(Duration::from_secs(3));
        let st = status(mxl.clone(), "mxl/test", name, None);
        writer.join().unwrap();
        eprintln!("{st:?}");
        assert_eq!(st.state, "running");
        assert_eq!(st.format.as_deref(), Some("720p50"));
        assert!((140..=152).contains(&(st.frames + st.repeated)), "{st:?}");
        assert!((13..=17).contains(&st.repeated), "{st:?}");
        assert!((43.0..=47.0).contains(&st.fps), "{st:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
