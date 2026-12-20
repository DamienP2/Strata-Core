//! Les destinations NDI : le Core envoie en NDI un flux MXL du serveur (celui qu'une appli écrit,
//! `ndi-out/<id>`, ou une entrée : SDI, ST 2110, flux réseau), image et son ensemble.
//!
//! - Une destination par fil d'exécution, tenue en accord avec les réglages.
//! - L'image : celle de la synchro d'image (à latence fixe derrière maintenant ; la précédente
//!   répétée quand la suivante manque), en UYVY 8 bits. Envoyée à pas régulier par son fil, sur
//!   une échéance absolue par image (un retard de quelques images est rattrapé, au-delà les
//!   créneaux passés sont sautés et comptés), avec son timecode nominal ; le fil passe avant les
//!   encodages et les applis (`MEDIA_NICE`). Sans image depuis une seconde, du noir au format
//!   maison (la source NDI reste visible).
//! - Le son suit l'image : les échantillons posés avec elle (comme les flux réseau), tous les
//!   canaux du flux, en float plan par plan ; sans son, rien (NDI n'en exige pas).
//! - Sans bibliothèque NDI, ou une qui ne sait pas envoyer : la destination le dit et réessaie,
//!   rien d'autre n'est bloqué.
//! - Changer sa source ne recrée pas la source NDI (les récepteurs ne la perdent pas) : le fil
//!   garde l'image d'avant jusqu'à la première de la nouvelle source, puis bascule à la frontière
//!   d'image (`handover`).
use serde::{Deserialize, Serialize};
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

use super::ndi;

/// Une destination NDI (Réglages › NDI › Destinations).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct NdiOutput {
    pub id: String,
    /// Le nom de la source NDI (les récepteurs voient « MACHINE (nom) »).
    pub name: String,
    pub enabled: bool,
    /// Ce qui part : vide, le flux `ndi-out/<id>` qu'une appli écrit ; sinon un flux du serveur
    /// (`sdi/<carte>/<n>`, `2110/<flux>`, `stream-in/<id>`).
    pub source: String,
    /// Les groupes NDI de la source, séparés par des virgules ; vide : le groupe public.
    pub groups: String,
    /// La key de l'image (le flux `…/key` d'une appli, alpha en luma) : envoyée en alpha (UYVA).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Le plugin à qui elle est réservée (lui seul la lance et l'arrête) ; vide : elle envoie
    /// `source`, choisie dans le Core.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plugin: String,
    /// Ancien : le plugin qui l'avait ouverte lui-même. Lu une fois au démarrage (devient `plugin`).
    #[serde(skip_serializing)]
    pub app: Option<String>,
}

impl NdiOutput {
    /// Le flux vidéo envoyé (son son : `<flux>/audio`).
    pub fn flow(&self) -> String {
        if self.source.trim().is_empty() {
            out_flow(&self.id)
        } else {
            self.source.trim().to_string()
        }
    }
}

/// Le flux qu'une appli écrit pour une destination NDI.
pub fn out_flow(id: &str) -> String {
    format!("ndi-out/{id}")
}

/// Vérifie et nettoie les destinations (appelé par `HardwareConfig::check`).
pub fn check(list: &mut [NdiOutput]) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    for o in list.iter_mut() {
        o.name = o.name.trim().to_string();
        o.source = o.source.trim().to_string();
        o.key = o.key.trim().to_string();
        o.groups = o.groups.split(',').map(str::trim).filter(|g| !g.is_empty()).collect::<Vec<_>>().join(",");
        if o.id.is_empty() || o.id.len() > 64 || !o.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
            return Err(format!("{}: bad NDI destination id", o.name));
        }
        if !ids.insert(o.id.clone()) {
            return Err(format!("two NDI destinations have the id {}", o.id));
        }
        if o.name.is_empty() {
            return Err("each NDI destination needs a name".into());
        }
        // Un nom NDI : pas de caractère de contrôle, ni de parenthèse (NDI y met la machine).
        if o.name.len() > 100 || o.name.chars().any(|c| c.is_control() || "()".contains(c)) {
            return Err(format!("{}: an NDI name has no brackets and at most 100 characters", o.name));
        }
        if !names.insert(o.name.to_lowercase()) {
            return Err(format!("two NDI destinations are called {}", o.name));
        }
        if o.groups.len() > 200 || !o.groups.chars().all(|c| c.is_ascii_alphanumeric() || "-_ ,.".contains(c)) {
            return Err(format!("{}: NDI groups are names separated by commas", o.name));
        }
        if o.source.len() > 200 || o.source.chars().any(|c| c.is_control()) {
            return Err(format!("{}: bad source", o.name));
        }
    }
    Ok(())
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Starting,
    /// Le flux part en NDI.
    Live,
    /// Rien n'arrive : du noir (la source NDI reste là).
    Black,
    Error,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub id: String,
    pub state: State,
    /// « 1080i50 » : ce qui part.
    pub format: Option<String>,
    /// Images envoyées depuis le départ.
    pub frames: u64,
    /// Les récepteurs branchés sur la source.
    pub connections: Option<u32>,
    /// Le son du flux part avec l'image.
    pub audio: bool,
    /// Canaux de son envoyés.
    pub channels: usize,
    /// Synchro d'image : images répétées, sautées.
    pub repeats: u64,
    pub drops: u64,
    /// Créneaux d'envoi sautés : le fil en retard de plus de quelques images.
    pub late: u64,
    /// Préchauffe : la nouvelle source attendue (l'ancienne part encore jusqu'à sa première image).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<String>,
    pub error: Option<String>,
    /// Les mesures de fluidité de l'envoi (synchro d'image par cause, retard du fil sur ses
    /// échéances), refaites chaque seconde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluidity: Option<super::fluidity::Point>,
}

/// Ce que tient une destination en marche : relancée quand son identité change (son nom, ses
/// groupes, le format du noir, une key ou non) ; sa source ([`Feed`]) change sans la relancer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub out: NdiOutput,
    /// Le format du noir quand rien n'arrive (le noir d'attente, en attendant le flux de l'appli).
    pub idle: Video,
    /// Le flux son MXL envoyé avec l'image : `<flux>/audio`, ou le premier son d'un flux ST 2110
    /// reçu (`2110/<son>`).
    pub sound: String,
}

/// Ce qu'envoie une destination en marche : changé à chaud ([`super::handover`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    /// Le flux vidéo MXL.
    pub flow: String,
    /// La key (alpha), vide : aucune.
    pub key: String,
    /// Le son.
    pub sound: String,
}

impl Wanted {
    pub fn feed(&self) -> Feed {
        Feed { flow: self.out.flow(), key: self.out.key.clone(), sound: self.sound.clone() }
    }

    /// La même source NDI en marche : seule sa source change (pas de relance).
    pub fn same_session(&self, o: &Wanted) -> bool {
        let id = |w: &Wanted| (w.out.id.clone(), w.out.name.clone(), w.out.groups.clone(), w.idle, w.out.key.is_empty());
        id(self) == id(o)
    }
}

/// Les destinations à tenir d'après les réglages.
pub fn wanted(cfg: &super::HardwareConfig) -> Vec<Wanted> {
    let idle = cfg.idle_video();
    // Allumée d'après la règle (`flows::effective_hw`) : une destination sans rien à envoyer attend
    // que son plugin la lance (Restream : « Go live »), sans noir ; épinglée, elle envoie du noir.
    cfg.ndi_outputs
        .iter()
        .filter(|o| o.enabled)
        .map(|o| {
            let flow = o.flow();
            let sound = cfg.feed_sounds(&flow).into_iter().next().unwrap_or_else(|| crate::streams::audio_of(&flow));
            Wanted { out: o.clone(), idle, sound }
        })
        .collect()
}

struct Running {
    wanted: Wanted,
    feed: super::handover::Target<Feed>,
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

#[derive(Default)]
pub struct NdiOutputs {
    running: Mutex<HashMap<String, Running>>,
}

impl NdiOutputs {
    /// Lance les destinations voulues, arrête les autres (sans MXL : aucune).
    pub fn reconcile(&self, mut wanted: Vec<Wanted>, mxl: Option<Arc<Mxl>>) {
        if mxl.is_none() {
            wanted.clear();
        }
        let stopped: Vec<Running> = {
            let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let gone: Vec<String> = run.iter().filter(|(_, r)| !wanted.iter().any(|w| w.same_session(&r.wanted))).map(|(k, _)| k.clone()).collect();
            let stopped = gone.into_iter().filter_map(|k| run.remove(&k)).collect();
            // Les gardées dont la source change : passée à leur fil, sans les relancer.
            for w in &wanted {
                if let Some(r) = run.get_mut(&w.out.id).filter(|r| r.wanted != *w) {
                    if r.feed.set(w.feed()) {
                        tracing::info!("destination NDI {} : envoie maintenant {}", w.out.name, w.out.flow());
                    }
                    r.wanted = w.clone();
                }
            }
            stopped
        };
        // Arrêtées d'abord (hors du verrou) : un nom changé libère l'ancienne source NDI.
        for r in stopped {
            tracing::info!("destination NDI {} arrêtée", r.wanted.out.name);
            r.halt();
        }
        let Some(mxl) = mxl else { return };
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        for w in wanted {
            if run.contains_key(&w.out.id) {
                continue;
            }
            tracing::info!("destination NDI {} lancée", w.out.name);
            run.insert(w.out.id.clone(), start(w, mxl.clone()));
        }
    }

    pub fn stop_all(&self) {
        self.reconcile(Vec::new(), None);
    }

    pub fn status_of(&self, id: &str) -> Option<Status> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// L'état de chaque destination en marche.
    pub fn list(&self) -> Vec<Status> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).values().map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone()).collect()
    }
}

impl Drop for NdiOutputs {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn start(w: Wanted, mxl: Arc<Mxl>) -> Running {
    let status = Arc::new(Mutex::new(Status { id: w.out.id.clone(), ..Status::default() }));
    let stop = Arc::new(AtomicBool::new(false));
    let feed = super::handover::Target::new(w.feed());
    let thread = {
        let (w, status, stop, feed) = (w.clone(), status.clone(), stop.clone(), feed.clone());
        std::thread::Builder::new()
            .name(format!("ndi-out-{}", w.out.id))
            .spawn(move || {
                let _busy = super::MediaBusy::hold();
                // Avant les encodages et les applis quand le processeur manque ; les fils que NDI
                // crée pour cette source (ouverte ici) en héritent.
                super::st2110io::set_thread_nice(super::st2110io::MEDIA_NICE);
                run(&w, &feed, &mxl, &stop, &status)
            })
            .ok()
    };
    Running { wanted: w, feed, stop, status, thread }
}

/// Attend `d`, ou moins si on arrête.
fn pause(stop: &AtomicBool, d: Duration) {
    let end = Instant::now() + d;
    while !stop.load(Ordering::Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn run(w: &Wanted, feed: &super::handover::Target<Feed>, mxl: &Mxl, stop: &AtomicBool, status: &Mutex<Status>) {
    let set = |f: &dyn Fn(&mut Status)| f(&mut status.lock().unwrap_or_else(|e| e.into_inner()));
    while !stop.load(Ordering::Relaxed) {
        let sender = match ndi::can_send().and_then(|_| ndi::Sender::open(&w.out.name, &w.out.groups)) {
            Ok(s) => s,
            Err(e) => {
                set(&|s| {
                    s.state = State::Error;
                    s.error = Some(e.clone());
                });
                // La bibliothèque peut être installée entre-temps.
                pause(stop, Duration::from_secs(10));
                continue;
            }
        };
        set(&|s| s.error = None);
        send(w, feed, mxl, &sender, stop, &set);
    }
}

/// Une image noire UYVY.
fn black_uyvy(v: &Video) -> Vec<u8> {
    (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect::<Vec<u8>>().repeat(v.height as usize)
}

/// La taille d'une image envoyée : UYVY, et son plan alpha avec une key.
fn frame_len(v: &Video, alpha: bool) -> usize {
    let (w, h) = (v.width as usize, v.height as usize);
    w * 2 * h + if alpha { w * h } else { 0 }
}

/// Le plan alpha (0…255) d'une key UYVY : sa luma, de la plage légale (16…235) à la pleine.
fn alpha_of(key_uyvy: &[u8], plane: &mut [u8]) {
    for (a, px) in plane.iter_mut().zip(key_uyvy.as_chunks::<2>().0) {
        *a = ((px[1].saturating_sub(16) as u32 * 255 + 109) / 219).min(255) as u8;
    }
}

/// Le son entrelacé `ch` canaux en plans (un par canal), dans `out` (réutilisé).
fn planar(interleaved: &[f32], ch: usize, out: &mut Vec<f32>) {
    let n = interleaved.len() / ch.max(1);
    out.clear();
    out.resize(n * ch, 0.0);
    for (k, frame) in interleaved.chunks_exact(ch.max(1)).enumerate() {
        for (c, x) in frame.iter().enumerate() {
            out[c * n + k] = *x;
        }
    }
}

/// Change l'état d'une destination.
type Setter<'a> = &'a dyn Fn(&dyn Fn(&mut Status));

/// L'heure TAI du serveur (celle de MXL), en ns.
fn tai_now() -> u64 {
    super::fluidity::tai_ns().max(0) as u64
}

/// Dort jusqu'à l'instant `t` de l'heure TAI (déjà passé : rend la main tout de suite ; une
/// seconde au plus : si l'heure recule pendant l'attente, l'appelant refait ses comptes).
fn sleep_until(t: u64) {
    let now = tai_now();
    if t > now {
        super::rt::sleep(Duration::from_nanos((t - now).min(1_000_000_000)));
    }
}

/// Un retard rattrapé (images envoyées d'affilée) jusqu'à ce nombre d'images ; au-delà, les
/// créneaux passés sont sautés.
const CATCH_UP: u64 = 3;

/// L'horloge d'une destination : la grille des images de MXL (l'heure TAI du serveur). L'image n
/// part à la frontière d'image `k0 + n` de cette grille, et se lit une demi-période avant : au
/// milieu d'un grain, loin de la frontière où « l'image de maintenant » change. La phase est
/// donc choisie (elle n'est plus celle, quelconque, de l'instant du démarrage) et la cadence est
/// celle de MXL : la lecture ne glisse pas contre les flux. Le timecode de chaque image est
/// nominal (unités de 100 ns, depuis l'heure du départ).
struct Pacer {
    rate: (u64, u64),
    /// La frontière d'image de la première image, comptée sur la grille (depuis l'époque TAI).
    k0: u64,
    /// L'heure du départ, en 100 ns depuis 1970.
    tc0: i64,
    /// L'image à envoyer, comptée depuis le départ.
    n: u64,
}

impl Pacer {
    /// Part de la prochaine frontière d'image après `now` (l'heure TAI, en ns).
    fn new(rate: (u32, u32), now: u64) -> Pacer {
        let tc0 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as i64);
        let rate = (rate.0.max(1) as u64, rate.1.max(1) as u64);
        let k0 = (now as u128 * rate.0 as u128 / (1_000_000_000 * rate.1 as u128)) as u64 + 1;
        Pacer { rate, k0, tc0, n: 0 }
    }

    /// `n` images, en ns.
    fn ns(&self, n: u64) -> u128 {
        n as u128 * 1_000_000_000 * self.rate.1 as u128 / self.rate.0 as u128
    }

    fn period(&self) -> Duration {
        Duration::from_nanos(self.ns(1) as u64)
    }

    /// L'échéance de l'image à envoyer (l'heure TAI, en ns).
    fn due(&self) -> u64 {
        self.ns(self.k0 + self.n) as u64
    }

    /// Le timecode de l'image à envoyer.
    fn timecode(&self) -> i64 {
        self.tc0 + (self.ns(self.n) / 100) as i64
    }

    /// De combien de tours l'image à envoyer est en retard à l'instant `now` où on la lit (lue
    /// une demi-période avant son échéance quand tout va bien : 0) : son « maintenant » pour la
    /// synchro d'image est celui de son tour, pas celui du rattrapage.
    fn behind(&self, now: u64) -> u64 {
        let p = self.ns(1).max(1) as u64;
        ((now + p).saturating_sub(self.due()) / p).min(CATCH_UP + 1)
    }

    /// L'image est partie (à `now`) : la suivante. En retard de plus de `CATCH_UP` images, les
    /// créneaux passés sont sautés (l'échéance et le timecode restent sur la grille) ; rend
    /// combien.
    fn sent(&mut self, now: u64) -> u64 {
        self.n += 1;
        let behind = now.saturating_sub(self.due()) as u128;
        let missed = (behind / self.ns(1).max(1)) as u64;
        if missed <= CATCH_UP {
            return 0;
        }
        self.n += missed;
        missed
    }
}

/// Envoie jusqu'à l'arrêt, en suivant le format de la source (le noir au format maison).
fn send(w: &Wanted, target: &super::handover::Target<Feed>, mxl: &Mxl, sender: &ndi::Sender, stop: &AtomicBool, set: Setter) {
    // Par `sources::flow_of` : un flux d'appli (`uuid:<id>`) est lu par son identifiant.
    let of = crate::sources::flow_of;
    let ids = |f: &Feed| (of(&f.flow), of(&f.sound), (!f.key.is_empty()).then(|| of(&f.key)));
    // La source à l'antenne, et celle qui la remplacera dès sa première image.
    let mut hand = super::handover::Handover::new(target.get());
    let mut next: Option<strata_mxl::VideoReader> = None;
    let (mut vid, mut aid, mut kid) = ids(hand.current());
    let mut reader: Option<strata_mxl::VideoReader> = None;
    let mut areader: Option<strata_mxl::AudioReader> = None;
    // La key (alpha) : lue au même grain que l'image (une key ou non : fixé pour la session).
    let alpha = kid.is_some();
    let mut kreader: Option<strata_mxl::VideoReader> = None;
    let mut kv210: Vec<u8> = Vec::new();
    let mut kuyvy: Vec<u8> = Vec::new();
    let mut fmt = w.idle;
    let mut v210: Vec<u8> = Vec::new();
    let mut uyvy = black_uyvy(&fmt);
    let mut is_black = true;
    let mut last_live = Instant::now() - Duration::from_secs(10);
    let mut audio_at: Option<u64> = None;
    let (mut abuf, mut pbuf): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    let mut acc = 0u64;
    let mut frames = 0u64;
    let mut checked = Instant::now() - Duration::from_secs(1);
    let mut tick = Instant::now() - Duration::from_secs(1);
    let mut pace = Pacer::new(fmt.rate, tai_now());
    let mut late = 0u64;
    let mut sync = strata_mxl::FrameSync::new();
    let mut rec = super::fluidity::Recorder::default();
    // Le fil de cadence, à la priorité des fils média (`rt::paced`).
    rec.wake.realtime = super::rt::paced();
    // Ce que le journal a dit du son envoyé : les canaux annoncés, l'image partie sans son depuis.
    let mut told_sound: Option<usize> = None;
    let mut mute_since: Option<Instant> = None;
    let mut told_mute = false;
    while !stop.load(Ordering::Relaxed) {
        // Les flux, revus deux fois par seconde (chaque vérification ouvre un fichier).
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            // Une autre source voulue : son lecteur ouvert à côté ; la bascule à sa première
            // image (l'ancienne part jusque-là).
            hand.want(&target.get(), Instant::now());
            match hand.pending().map(|f| of(&f.flow)) {
                Some(nid) if mxl.is_active(nid) => {
                    if next.as_ref().is_none_or(|r| mxl.stale(nid, r.stamp)) {
                        next = mxl.video_reader(nid).ok();
                    }
                }
                _ => next = None,
            }
            let ready = next.as_ref().is_some_and(|r| r.with_latest(Duration::from_secs(1), |_, _| ()).is_some());
            if hand.settle(ready, Instant::now()) {
                (vid, aid, kid) = ids(hand.current());
                kid = kid.filter(|_| alpha);
                reader = next.take();
                (areader, kreader, audio_at) = (None, None, None);
                sync = strata_mxl::FrameSync::new();
                tracing::info!("destination NDI {} : passée sur {}", w.out.name, hand.current().flow);
            }
            if mxl.is_active(vid) {
                if reader.as_ref().is_none_or(|r| mxl.stale(vid, r.stamp)) {
                    drop(reader.take());
                    reader = mxl.video_reader(vid).ok();
                }
            } else {
                reader = None;
            }
            if let Some(kid) = kid {
                if mxl.is_active(kid) {
                    if kreader.as_ref().is_none_or(|r| mxl.stale(kid, r.stamp)) {
                        drop(kreader.take());
                        kreader = mxl.video_reader(kid).ok();
                    }
                } else {
                    kreader = None;
                }
            }
            if mxl.is_active(aid) {
                if areader.as_ref().is_none_or(|r| mxl.stale(aid, r.stamp)) {
                    drop(areader.take());
                    areader = mxl.audio_reader(aid).ok();
                }
            } else {
                areader = None;
            }
            // Une autre forme : la source NDI suit (NDI accepte le changement en cours de route).
            let want = reader.as_ref().map(|r| r.video).unwrap_or(w.idle);
            if want != fmt || uyvy.len() != frame_len(&fmt, alpha) {
                fmt = want;
                uyvy = black_uyvy(&fmt);
                if alpha {
                    uyvy.resize(frame_len(&fmt, true), 0);
                }
                is_black = true;
                acc = 0;
                pace = Pacer::new(fmt.rate, tai_now());
            }
        }
        let period = pace.period();
        // L'heure a reculé de plus de deux secondes : la grille repart de maintenant.
        if pace.due() > tai_now() + 2_000_000_000 {
            pace = Pacer::new(fmt.rate, tai_now());
        }
        // L'image se prépare une demi-image avant son échéance (au milieu d'un grain de MXL),
        // part à l'échéance.
        sleep_until(pace.due().saturating_sub(period.as_nanos() as u64 / 2));
        // L'image de ce tour : à latence fixe derrière le « maintenant » de son tour (synchro
        // d'image) ; des images rattrapées d'affilée après un retard se suivent sans saut.
        let back = pace.behind(tai_now());
        let pick =
            reader.as_ref().filter(|r| r.video == fmt).and_then(|r| r.frame_sync_at(&mut sync, period * 3, back).filter(|p| r.grain_into(p.first, &mut v210)));
        if let Some(pick) = pick {
            let stride = strata_mxl::v210_stride(fmt.width);
            let line = fmt.width as usize * 2;
            for (src, dst) in v210.chunks_exact(stride).zip(uyvy.chunks_exact_mut(line)) {
                strata_mxl::v210_to_uyvy(src, dst, fmt.width as usize);
            }
            if alpha {
                let at = reader.as_ref().and_then(|r| r.last_read_grain());
                let k = kreader.as_ref().filter(|k| k.video == fmt);
                // Écrite juste après l'image : on lui laisse quelques ms.
                let mut got = false;
                if let (Some(at), Some(k)) = (at, k) {
                    for _ in 0..5 {
                        if k.grain_into(at, &mut kv210) {
                            got = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                let (w0, h0) = (fmt.width as usize, fmt.height as usize);
                let plane = &mut uyvy[line * h0..];
                if got {
                    kuyvy.resize(line * h0, 0);
                    for (src, dst) in kv210.chunks_exact(stride).zip(kuyvy.chunks_exact_mut(line)) {
                        strata_mxl::v210_to_uyvy(src, dst, w0);
                    }
                    alpha_of(&kuyvy, plane);
                } else {
                    // Sans key : opaque.
                    plane.fill(255);
                }
            }
            is_black = false;
            last_live = Instant::now();
            // Le son continu, recalé sur l'instant de l'image quand il s'en écarte de plus d'une
            // image et demie (une image répétée ne fait pas répéter le son).
            let slack = 72_000 * fmt.rate.1.max(1) as u64 / fmt.rate.0.max(1) as u64;
            if let Some(at) = reader.as_ref().and_then(|r| r.last_frame_audio_index()).filter(|_| pick.new) {
                if audio_at.is_none_or(|a| a.abs_diff(at) > slack) {
                    audio_at = Some(at);
                }
            }
        } else if !is_black && last_live.elapsed() > Duration::from_secs(1) {
            uyvy = black_uyvy(&fmt);
            if alpha {
                // Le noir d'attente : transparent.
                uyvy.resize(frame_len(&fmt, true), 0);
            }
            is_black = true;
        }
        let live = last_live.elapsed() <= Duration::from_secs(1);
        // Le son de cette image (48 000 × durée, au fil des fractions), posé avec elle.
        acc += 48_000 * fmt.rate.1.max(1) as u64;
        let n = (acc / fmt.rate.0.max(1) as u64) as usize;
        acc %= fmt.rate.0.max(1) as u64;
        let mut channels = 0;
        let mut samples = 0;
        if let Some(r) = areader.as_mut() {
            let ch = r.channels.max(1);
            let got = match audio_at {
                Some(at) => {
                    // Écrit juste après l'image : on lui laisse quelques ms.
                    let mut ok = r.read_at(at, n, &mut abuf);
                    for _ in 0..4 {
                        if ok {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(2));
                        ok = r.read_at(at, n, &mut abuf);
                    }
                    audio_at = Some(at + n as u64);
                    ok
                }
                None => r.next_interleaved(n).map(|s| abuf = s).is_some(),
            };
            if !got {
                abuf.clear();
                abuf.resize(n * ch, 0.0);
            }
            planar(&abuf, ch, &mut pbuf);
            channels = ch;
            samples = n;
        }
        // À l'échéance : le son puis l'image, au même timecode (l'instant nominal de l'image).
        sleep_until(pace.due());
        rec.wake.note(Duration::from_nanos(tai_now().saturating_sub(pace.due())), period);
        let tc = pace.timecode();
        if channels > 0 {
            sender.audio(&mut pbuf, channels, samples, tc);
        }
        // Le journal : le son qui part (une fois, et à chaque changement de canaux), ou l'image
        // qui part sans son depuis 10 s (une fois, jusqu'à ce qu'il revienne).
        if channels > 0 {
            mute_since = None;
            if told_sound != Some(channels) {
                told_sound = Some(channels);
                told_mute = false;
                tracing::info!("destination NDI {} : son {} canaux 48 kHz envoyé ({})", w.out.name, channels, hand.current().sound);
            }
        } else if live {
            let since = *mute_since.get_or_insert_with(Instant::now);
            if !told_mute && since.elapsed() > Duration::from_secs(10) {
                told_mute = true;
                told_sound = None;
                tracing::warn!("destination NDI {} : image envoyée sans son depuis 10 s (aucun son dans {})", w.out.name, hand.current().sound);
            }
        }
        sender.video(&uyvy, fmt.width, fmt.height, fmt.width as usize * 2, fmt.rate, fmt.interlaced, alpha, tc);
        frames += 1;
        late += pace.sent(tai_now());
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let connections = sender.connections();
            let format = super::playout::format_of(&fmt);
            let read = super::fluidity::ReadTiming::of(&sync, reader.as_ref().map_or(0, |r| r.ring_frames()));
            // Les créneaux sautés par le fil : des images que le récepteur n'a pas eues.
            let skipped = super::fluidity::InputTiming { lost: late, ..Default::default() };
            let point = rec.point(Some(read), None, Some(skipped));
            let pending = hand.pending().map(|f| f.flow.clone());
            set(&|s| {
                s.pending = pending.clone();
                s.fluidity = Some(point.clone());
                s.state = if live { State::Live } else { State::Black };
                s.format = Some(format.clone());
                s.frames = frames;
                s.connections = connections;
                s.audio = channels > 0;
                s.channels = channels;
                s.repeats = sync.repeats;
                s.drops = sync.drops;
                s.late = late;
                s.error = None;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(id: &str, name: &str) -> NdiOutput {
        NdiOutput { id: id.into(), name: name.into(), enabled: true, ..NdiOutput::default() }
    }

    #[test]
    fn checks_names_ids_and_groups() {
        let mut l = vec![out("prog", " Programme "), out("clean", "Clean")];
        l[1].groups = " regie , plateau,,".into();
        check(&mut l).unwrap();
        assert_eq!(l[0].name, "Programme");
        assert_eq!(l[1].groups, "regie,plateau");
        assert!(check(&mut [out("a", "X"), out("a", "Y")]).is_err(), "same id");
        assert!(check(&mut [out("a", "X"), out("b", "x")]).is_err(), "same name");
        assert!(check(&mut [out("a", "Prog (1)")]).is_err(), "brackets");
        assert!(check(&mut [out("a b", "X")]).is_err(), "bad id");
        assert!(check(&mut [out("a", "")]).is_err(), "no name");
        let mut g = [out("a", "X")];
        g[0].groups = "a;rm".into();
        assert!(check(&mut g).is_err());
    }

    #[test]
    fn flow_of_a_destination() {
        let mut o = out("prog", "Prog");
        assert_eq!(o.flow(), "ndi-out/prog");
        o.source = "sdi/card/1".into();
        assert_eq!(o.flow(), "sdi/card/1");
    }

    #[test]
    fn a_new_source_brings_its_sound() {
        use crate::hardware::{Direction, Essence, Flow, HardwareConfig};
        let rx =
            |id: &str, essence: Essence| Flow { id: id.into(), group: "cam1".into(), direction: Direction::Input, essence, enabled: true, ..Flow::default() };
        let mut cfg = HardwareConfig {
            flows: vec![rx("cam1", Essence::Video), rx("cam1-audio", Essence::Audio)],
            ndi_outputs: vec![NdiOutput { source: "pattern/bars".into(), ..out("prog", "Prog") }],
            ..HardwareConfig::default()
        };
        let before = wanted(&cfg).remove(0);
        assert_eq!(before.sound, "pattern/bars/audio");
        // Reliée à un receiver ST 2110 : son son est celui du receiver, passé au fil avec l'image
        // (la même source NDI, sans relance).
        cfg.ndi_outputs[0].source = "2110/cam1".into();
        let after = wanted(&cfg).remove(0);
        assert!(before.same_session(&after));
        assert_eq!(after.feed(), Feed { flow: "2110/cam1".into(), key: String::new(), sound: "2110/cam1-audio".into() });
        // Le fil bascule sur la nouvelle image et son son ensemble ; un son seul qui change aussi.
        let t0 = std::time::Instant::now();
        let mut h = crate::hardware::handover::Handover::new(before.feed());
        h.want(&after.feed(), t0);
        assert!(h.settle(true, t0));
        assert_eq!(h.current().sound, "2110/cam1-audio");
        let resound = Feed { sound: "2110/cam1-audio2".into(), ..after.feed() };
        h.want(&resound, t0);
        assert_eq!(h.pending(), Some(&resound), "only the sound changed: still taken over");
        // Un flux d'appli : lu par son identifiant (pas son nom haché).
        let id = "uuid:6f1c2a2e-1111-4a4a-9b9b-0123456789ab";
        assert_eq!(crate::sources::flow_of(id).to_string(), id.trim_start_matches("uuid:"));
    }

    #[test]
    fn audio_goes_planar() {
        let mut p = Vec::new();
        planar(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 2, &mut p);
        assert_eq!(p, [1.0, 3.0, 5.0, 2.0, 4.0, 6.0]);
    }

    #[test]
    fn key_luma_becomes_alpha() {
        let mut a = [0u8; 3];
        alpha_of(&[128, 16, 128, 235, 128, 126], &mut a);
        assert_eq!(a, [0, 255, 128]);
        let v = Video { width: 4, height: 2, rate: (25, 1), interlaced: false };
        assert_eq!(frame_len(&v, true), 4 * 2 * 2 + 4 * 2);
    }

    #[test]
    fn the_pacer_keeps_its_grid() {
        const MS: u64 = 1_000_000;
        // Démarré 7 ms après une frontière d'image : la première image part à la suivante.
        let now = 1_000_000 * 20 * MS + 7 * MS;
        let mut p = Pacer::new((50, 1), now);
        let t0 = p.due();
        assert_eq!(t0, 1_000_001 * 20 * MS);
        assert_eq!(p.period(), Duration::from_millis(20));
        // Lue une demi-période avant l'échéance, au milieu d'un grain : pas en retard.
        assert_eq!(p.behind(t0 - 10 * MS), 0);
        assert_eq!(p.behind(t0 - 19 * MS), 0);
        // Lue 25 ms trop tard (une période et quart) : l'image d'il y a un tour ; au plus quatre.
        assert_eq!((p.behind(t0 + 15 * MS), p.behind(t0 + 35 * MS), p.behind(t0 + 3000 * MS)), (1, 2, 4));
        let tc0 = p.timecode();
        // À l'heure : une image par créneau, 20 ms de timecode chacune.
        for k in 1..=10u64 {
            assert_eq!(p.sent(t0 + (20 * k - 19) * MS), 0);
        }
        assert_eq!(p.due(), t0 + 200 * MS);
        assert_eq!(p.timecode() - tc0, 200 * 10_000);
        // Un peu en retard (50 ms) : rattrapé, rien de sauté.
        assert_eq!(p.sent(t0 + 250 * MS), 0);
        assert_eq!(p.due(), t0 + 220 * MS);
        // Très en retard (une demi-seconde) : les créneaux passés sautés, toujours sur la grille.
        let skipped = p.sent(t0 + 745 * MS);
        assert_eq!(skipped, 25);
        assert_eq!(p.due(), t0 + 740 * MS);
        assert_eq!(p.timecode() - tc0, 740 * 10_000);
        // 59,94 : pas de dérive (180 000 images : 3003 s tout juste), toujours sur une frontière.
        let mut q = Pacer::new((60000, 1001), 0);
        let first = q.due();
        q.n = 180_000;
        assert_eq!(q.due() - first, 3_003_000 * MS);
        assert_eq!(
            (strata_mxl::grain_at(q.due() - 1, (60000, 1001), false), strata_mxl::grain_at(q.due() + 1, (60000, 1001), false)),
            (q.k0 + q.n - 1, q.k0 + q.n)
        );
    }

    #[test]
    fn a_new_source_does_not_recreate_the_ndi_source() {
        let w = |source: &str| Wanted {
            out: NdiOutput { source: source.into(), ..out("prog", "Prog") },
            idle: Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true },
            sound: format!("{source}/audio"),
        };
        let (a, b) = (w("sdi/c0/1"), w("pattern/bars"));
        assert!(a.same_session(&b), "only its source changes: kept");
        assert_ne!(a.feed(), b.feed());
        let mut renamed = b.clone();
        renamed.out.name = "Programme".into();
        assert!(!a.same_session(&renamed), "another NDI name: a new source");
        let mut keyed = b.clone();
        keyed.out.key = "air/key".into();
        assert!(!a.same_session(&keyed), "with a key: another layout");
    }

    #[test]
    fn black_is_uyvy() {
        let v = Video { width: 4, height: 2, rate: (25, 1), interlaced: false };
        assert_eq!(black_uyvy(&v), [128, 16, 128, 16, 128, 16, 128, 16].repeat(2));
    }
}
