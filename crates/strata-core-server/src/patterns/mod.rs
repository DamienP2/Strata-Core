//! Les mires du Core (Réglages › Flux › Sources › Mires) : des sources comme les autres. Chaque
//! mire en marche écrit son image et son son en MXL (`pattern/<id>`, `pattern/<id>/audio`) ;
//! on la sonde dans Probe, on l'enregistre dans LiveCut, on l'envoie depuis Destinations (une
//! sortie SDI, réseau ou NDI la prend comme source).
//!
//! Le dessin (mires, cadran, texte lissé) et le son viennent de l'ancien générateur de Probe.
//!
//! L'aperçu de la fenêtre de réglage est en direct (`/api/patterns/draft/<clé>/live`, en MJPEG) :
//! la page y pose les réglages pas encore enregistrés à mesure qu'on les change, le Core peint les
//! images de la mire avec eux (le même `Painter` qu'à l'antenne, en plus petit).
mod dial;
mod logo;
mod picture;
mod sound;
mod text;

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path as UrlPath, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::{get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mxl::{Mxl, Video};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    hardware::HardwareConfig,
    state::{AppState, Shared},
};

/// Une mire.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Generator {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Le format (« 1080i50 ») ; vide : la cadence interne du serveur en 1080.
    pub format: String,
    /// La mire : `bars75`, `bars100`, `smpte`, `ramp`, `checker`, `zoneplate`, `solid`, `black`,
    /// `syncdial` (le cadran : éclair et bip sur tous les canaux, une fois par seconde). Les
    /// anciennes `lipsync` et `avsync` deviennent le cadran.
    pub pattern: String,
    /// La couleur unie (`solid`), `#RRGGBB`.
    pub color: String,
    /// Le fond du cadran : `smpte` (RP 219) ou `bars75`.
    pub ground: String,
    /// Le texte d'identification (anciens réglages : voir `overlays`).
    pub ident: String,
    pub burn_tc: bool,
    pub clock: bool,
    /// Un repère qui bouge : une image figée se voit.
    pub marker: bool,
    /// Le son : `1k`, `400`, `pink`, `silence`.
    pub tone: String,
    /// Le niveau (dBFS).
    pub level: f32,
    pub channels: u32,
    /// L'identification des canaux : le son passe d'un canal à l'autre (l'ancien réglage d'une
    /// fréquence par canal, `tonePerChannel`, est ignoré).
    pub channel_ident: bool,
    /// Le son sur chaque canal (ms).
    pub ident_tone_ms: u32,
    /// Le silence entre deux canaux (ms).
    pub ident_gap_ms: u32,
    /// Les incrustations, placées et dimensionnées librement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlays: Option<Vec<Overlay>>,
}

/// Une incrustation : un texte (`{name}` et `{format}` y sont remplacés), le timecode maison,
/// l'heure du serveur ou une image (un logo), centrée en (`x`, `y`) (part de la largeur et de la
/// hauteur), haute de `size` (part de la hauteur).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Overlay {
    /// `text`, `timecode`, `clock`, `image`.
    pub kind: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// L'image (`image`) : son nom dans le dossier des images (`logo`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// L'image en mouvement : elle rebondit sur les bords (partie de (`x`, `y`)).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub moving: bool,
    /// Sa vitesse, en part de la hauteur de l'image par seconde.
    #[serde(skip_serializing_if = "is_zero")]
    pub speed: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// La vitesse d'une image en mouvement, par défaut.
const SPEED: f32 = 0.25;

impl Default for Overlay {
    fn default() -> Self {
        Overlay { kind: "text".into(), text: String::new(), x: 0.5, y: 0.5, size: 0.06, image: String::new(), moving: false, speed: 0.0 }
    }
}

impl Generator {
    /// Les incrustations : celles réglées, ou celles des anciens réglages.
    pub fn overlays(&self) -> Vec<Overlay> {
        if let Some(o) = &self.overlays {
            return o.clone();
        }
        let mut v = Vec::new();
        if !self.ident.is_empty() {
            v.push(Overlay { text: self.ident.clone(), size: 1.0 / 15.0, ..Overlay::default() });
        }
        if self.burn_tc {
            v.push(Overlay { kind: "timecode".into(), y: 0.83, size: 1.0 / 16.0, ..Overlay::default() });
        }
        if self.clock {
            v.push(Overlay { kind: "clock".into(), x: 0.88, y: 0.08, size: 1.0 / 22.0, ..Overlay::default() });
        }
        v
    }
}

impl Default for Generator {
    fn default() -> Self {
        Generator {
            id: String::new(),
            name: String::new(),
            enabled: true,
            format: String::new(),
            pattern: "bars75".into(),
            color: "#336699".into(),
            ground: "smpte".into(),
            ident: String::new(),
            burn_tc: true,
            clock: false,
            marker: true,
            tone: "1k".into(),
            level: -18.0,
            channels: 8,
            channel_ident: false,
            ident_tone_ms: 1000,
            ident_gap_ms: 250,
            overlays: None,
        }
    }
}

/// Le nom du flux d'image d'une mire (le son : `<flux>/audio`).
pub fn flow(id: &str) -> String {
    format!("pattern/{id}")
}

/// Le flux des données (timecode) d'une mire, d'après celui de son image.
pub fn data_of(flow: &str) -> String {
    format!("{flow}/data")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PatternsConfig {
    pub generators: Vec<Generator>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("patterns.json")
}

/// Une écriture des mires à la fois (lire, changer, écrire).
pub fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

impl PatternsConfig {
    pub fn load(data_dir: &Path) -> PatternsConfig {
        let mut c: PatternsConfig = (*crate::cached::json::<PatternsConfig>(&file(data_dir))).clone();
        c.migrate();
        c
    }

    /// Les mires retirées (calage image/son, Synchro AV) : le cadran de synchro, qui fait la même
    /// mesure (éclair et bip au même instant, canal par canal).
    fn migrate(&mut self) {
        for g in &mut self.generators {
            if matches!(g.pattern.as_str(), "lipsync" | "avsync") {
                g.pattern = "syncdial".into();
            }
        }
    }

    /// Les images qu'emploient les mires.
    fn images(&self) -> Vec<String> {
        self.generators.iter().flat_map(|g| g.overlays.iter().flatten()).filter(|o| o.kind == "image").map(|o| o.image.clone()).collect()
    }

    pub(crate) fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        strata_core::files::write_json(&file(data_dir), self, false)
    }

    /// Vérifie et nettoie les réglages.
    pub fn check(&mut self) -> Result<(), String> {
        self.migrate();
        let mut ids = std::collections::HashSet::new();
        for g in &mut self.generators {
            g.name = g.name.trim().to_string();
            g.ident = g.ident.trim().chars().take(48).collect();
            if g.id.is_empty() || g.id.len() > 64 || !g.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
                return Err(format!("{}: bad test pattern id", g.name));
            }
            if !ids.insert(g.id.clone()) {
                return Err(format!("two test patterns have the id {}", g.id));
            }
            if g.name.is_empty() {
                return Err("each test pattern needs a name".into());
            }
            if !picture::PATTERNS.contains(&g.pattern.as_str()) {
                return Err(format!("{}: unknown test pattern {}", g.name, g.pattern));
            }
            if !sound::TONES.contains(&g.tone.as_str()) {
                return Err(format!("{}: unknown test sound {}", g.name, g.tone));
            }
            if !g.format.is_empty() && video_of(&g.format).is_none() {
                return Err(format!("{}: unknown format {}", g.name, g.format));
            }
            if !picture::DIAL_GROUNDS.contains(&g.ground.as_str()) {
                return Err(format!("{}: unknown background {}", g.name, g.ground));
            }
            if g.pattern == "solid" && picture::hex(&g.color).is_none() {
                return Err(format!("{}: the colour is #RRGGBB", g.name));
            }
            g.level = g.level.clamp(-60.0, 0.0);
            g.channels = g.channels.clamp(1, 16);
            g.ident_tone_ms = g.ident_tone_ms.clamp(100, 10_000);
            g.ident_gap_ms = g.ident_gap_ms.min(10_000);
            if let Some(list) = g.overlays.as_mut() {
                if list.len() > 12 {
                    return Err(format!("{}: 12 overlays at most", g.name));
                }
                for o in list.iter_mut() {
                    if !matches!(o.kind.as_str(), "text" | "timecode" | "clock" | "image") {
                        return Err(format!("{}: unknown overlay {}", g.name, o.kind));
                    }
                    o.text = o.text.trim().chars().take(80).collect();
                    o.x = o.x.clamp(0.0, 1.0);
                    o.y = o.y.clamp(0.0, 1.0);
                    if o.kind == "image" {
                        if !logo::valid_name(&o.image) {
                            return Err(format!("{}: bad overlay image", g.name));
                        }
                        o.text.clear();
                        o.size = o.size.clamp(0.02, 1.0);
                        o.speed = if o.speed > 0.0 { o.speed.clamp(0.02, 2.0) } else { SPEED };
                    } else {
                        o.size = o.size.clamp(0.015, 0.3);
                        o.image.clear();
                        o.moving = false;
                        o.speed = 0.0;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Une vidéo d'après son nom (« 1080i50 »).
fn video_of(s: &str) -> Option<Video> {
    crate::hardware::parse_format(s).map(|(width, height, rate, interlaced)| Video { width, height, rate, interlaced })
}

// ---------- Le moteur ----------

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GenState {
    #[default]
    Starting,
    Running,
    Error,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenStatus {
    pub state: GenState,
    pub format: Option<String>,
    pub frames: u64,
    pub error: Option<String>,
    /// Les mesures de fluidité de la mire (retard du fil sur l'instant de chaque image, images
    /// laissées vides), refaites chaque seconde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluidity: Option<crate::hardware::fluidity::Point>,
}

/// Ce que tient une mire en marche (relancée quand ça change).
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub gen: Generator,
    pub video: Video,
    pub house: strata_core::timecode::HouseClock,
    pub timezone: String,
    pub tai_offset: u32,
    /// Le dossier des données (les images incrustées).
    pub data_dir: PathBuf,
}

struct Running {
    wanted: Wanted,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<GenStatus>>,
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
pub struct Engine {
    running: Mutex<HashMap<String, Running>>,
    /// Les aperçus en direct des fenêtres de réglage, par clé (donnée par la page).
    drafts: Mutex<HashMap<String, Arc<Mutex<Draft>>>>,
}

impl Engine {
    pub fn apply(&self, wanted: Vec<Wanted>, mxl: Option<Arc<Mxl>>) {
        let wanted = if mxl.is_some() { wanted } else { Vec::new() };
        let stopped: Vec<Running> = {
            let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let gone: Vec<String> = run.iter().filter(|(_, r)| !wanted.contains(&r.wanted)).map(|(k, _)| k.clone()).collect();
            gone.into_iter().filter_map(|k| run.remove(&k)).collect()
        };
        // Arrêtées d'abord : leurs flux sont libérés avant d'être repris.
        for r in stopped {
            r.halt();
        }
        let Some(mxl) = mxl else { return };
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        for w in wanted {
            if run.contains_key(&w.gen.id) {
                continue;
            }
            tracing::info!("mire {} lancée", w.gen.name);
            let status = Arc::new(Mutex::new(GenStatus::default()));
            let stop = Arc::new(AtomicBool::new(false));
            let thread = {
                let (w, status, stop, mxl) = (w.clone(), status.clone(), stop.clone(), mxl.clone());
                std::thread::Builder::new()
                    .name(format!("pattern-{}", w.gen.id))
                    .spawn(move || {
                        let _use = crate::sources::usage::this_thread(&format!("pattern/{}", w.gen.id));
                        let _busy = crate::hardware::MediaBusy::hold();
                        run_gen(&w, &mxl, &stop, &status)
                    })
                    .ok()
            };
            run.insert(w.gen.id.clone(), Running { wanted: w, stop, status, thread });
        }
    }

    pub fn stop_all(&self) {
        self.apply(Vec::new(), None);
    }

    /// Les mesures de fluidité des mires en marche : (identifiant, format, mesures).
    pub fn fluidity(&self) -> Vec<(String, Option<String>, crate::hardware::fluidity::Point)> {
        let run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        run.iter()
            .filter_map(|(id, r)| {
                let s = r.status.lock().unwrap_or_else(|e| e.into_inner());
                Some((id.clone(), s.format.clone(), s.fluidity.clone()?))
            })
            .collect()
    }

    pub fn status_of(&self, id: &str) -> Option<GenStatus> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// L'horloge maison, le fuseau et l'écart TAI du serveur ; la vidéo d'une mire sans format.
fn clock_of(s: &AppState) -> (strata_core::timecode::HouseClock, String, u32, Video) {
    let hw = HardwareConfig::load(&s.data_dir);
    (hw.clock.house.clone(), s.config.load().timezone.clone(), hw.ptp.tai_offset, hw.idle_video())
}

/// Tient les mires en accord avec leurs réglages.
pub fn reconcile(s: &AppState) {
    let cfg = PatternsConfig::load(&s.data_dir);
    let (house, timezone, tai_offset, idle) = clock_of(s);
    // La règle d'activation (`flows::rule`) : une mire tourne épinglée (allumée), reliée ou lue ;
    // en veille sinon.
    let rule = crate::flows::applying(s);
    let wanted = cfg
        .generators
        .iter()
        .filter(|g| rule.runs(&format!("pattern/{}", g.id), g.enabled))
        .map(|g| Wanted {
            gen: g.clone(),
            video: video_of(&g.format).unwrap_or(idle),
            house: house.clone(),
            timezone: timezone.clone(),
            tai_offset,
            data_dir: s.data_dir.clone(),
        })
        .collect();
    s.patterns.apply(wanted, crate::hardware::mxl_of(s));
}

fn now_unix_ns() -> i128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128)
}

fn run_gen(w: &Wanted, mxl: &Mxl, stop: &AtomicBool, status: &Mutex<GenStatus>) {
    let set = |f: &dyn Fn(&mut GenStatus)| f(&mut status.lock().unwrap_or_else(|e| e.into_inner()));
    let format = crate::streams::engine::format_name(&w.video);
    set(&|s| s.format = Some(format.clone()));
    while !stop.load(Ordering::Relaxed) {
        let r = generate(w, mxl, stop, &set);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if let Err(e) = r {
            set(&|s| {
                s.state = GenState::Error;
                s.error = Some(e.clone());
            });
        }
        let until = Instant::now() + Duration::from_secs(3);
        while !stop.load(Ordering::Relaxed) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

type Setter<'a> = &'a dyn Fn(&dyn Fn(&mut GenStatus));

/// Une image incrustée, mise à sa taille ; en mouvement, sa course.
struct Placed {
    sprite: logo::Sprite,
    mover: Option<logo::Mover>,
    /// Sa vitesse (pixels par seconde).
    speed: f32,
}

/// Ce qui dessine une image de mire : la mire (calculée une fois), puis ce qui change à chaque
/// image (éclair et aiguille du cadran, repère, incrustations, timecode, heure, logo en
/// mouvement). Le même pour l'antenne et pour l'aperçu de la fenêtre de réglage.
pub struct Painter {
    base: picture::Frame,
    width: usize,
    height: usize,
    s: usize,
    fps: f32,
    /// Les instants par image : 2 en entrelacé (chaque trame a le sien).
    fields: u64,
    per_second: u64,
    marker: bool,
    /// Les incrustations, textes résolus (`{name}`, `{format}`), et leurs images.
    overlays: Vec<(Overlay, Option<Placed>)>,
    dial: Option<dial::Dial>,
}

impl Painter {
    pub fn new(g: &Generator, v: &strata_mxl::Video, data_dir: &Path) -> Painter {
        let (width, height) = (v.width as usize, v.height as usize);
        let format_name = crate::streams::engine::format_name(v);
        let fps = v.rate.0.max(1) as f32 / v.rate.1.max(1) as f32;
        let overlays = g
            .overlays()
            .into_iter()
            .map(|o| Overlay { text: o.text.replace("{name}", &g.name).replace("{format}", &format_name), ..o })
            .filter(|o| o.kind != "text" || !o.text.is_empty())
            .enumerate()
            .filter_map(|(i, o)| {
                if o.kind != "image" {
                    return Some((o, None));
                }
                // Une image disparue : rien.
                let img = logo::load(data_dir, &o.image)?;
                let sprite = logo::Sprite::new(&img, ((o.size * height as f32).round() as usize).max(2));
                let (x, y) = Self::corner(&o, &sprite, width, height);
                let mover = o.moving.then(|| logo::Mover::new(x as f32, y as f32, i as u32 + 1));
                let speed = if o.speed > 0.0 { o.speed } else { SPEED } * height as f32;
                Some((o, Some(Placed { sprite, mover, speed })))
            })
            .collect();
        Painter {
            base: match g.pattern.as_str() {
                "syncdial" => picture::dial(&g.ground, width, height),
                p => picture::pattern(p, width, height, &g.color),
            },
            fields: 1 + v.interlaced as u64,
            width,
            height,
            s: picture::scale(height),
            fps,
            per_second: (v.rate.0.max(1) as u64).div_ceil(v.rate.1.max(1) as u64),
            marker: g.marker,
            overlays,
            dial: (g.pattern == "syncdial").then(|| dial::Dial::new(width, height)),
        }
    }

    /// Le coin haut gauche d'une image centrée en (`x`, `y`), gardée dans le cadre.
    fn corner(o: &Overlay, sp: &logo::Sprite, w: usize, h: usize) -> (i64, i64) {
        let x = (o.x * w as f32) as i64 - sp.w as i64 / 2;
        let y = (o.y * h as f32) as i64 - sp.h as i64 / 2;
        (x.min(w as i64 - sp.w as i64).max(0), y.min(h as i64 - sp.h as i64).max(0))
    }

    /// L'image `n` en entrelacé, chaque trame à son instant : les mouvements y sont deux fois plus
    /// fluides. `other` : une image de travail, pour la trame du bas.
    fn paint_fields(&mut self, frame: &mut picture::Frame, other: &mut picture::Frame, frames: u8, tc: &str, clock: &str, n: u64) -> bool {
        let flash = self.paint_field(frame, frames, tc, clock, n, 0);
        self.paint_field(other, frames, tc, clock, n, 1);
        let stride = frame.stride();
        for (a, b) in frame.data.chunks_exact_mut(2 * stride).zip(other.data.chunks_exact(2 * stride)) {
            a[stride..].copy_from_slice(&b[stride..]);
        }
        flash
    }

    /// L'image `n` (son timecode : `frames` dans la seconde, `tc` en texte ; l'heure `clock`).
    /// Vrai si c'est l'image de l'éclair (le son y bipe).
    pub fn paint(&mut self, frame: &mut picture::Frame, frames: u8, tc: &str, clock: &str, n: u64) -> bool {
        self.paint_field(frame, frames, tc, clock, n, 0)
    }

    /// La même, à l'instant de sa trame `field` (0, ou 1 en entrelacé).
    fn paint_field(&mut self, frame: &mut picture::Frame, frames: u8, tc: &str, clock: &str, n: u64, field: u64) -> bool {
        let (width, height, s) = (self.width, self.height, self.s);
        // Le cadran : l'éclair la première image de chaque seconde (le bip au même instant).
        let flash = self.dial.is_some() && frames == 0;
        frame.data.copy_from_slice(&self.base.data);
        if let Some(d) = &self.dial {
            // L'aiguille : au 0 à l'éclair, à droite après (le son qui arrive en retard).
            let t = (frames as u64 * self.fields + field) as f32 * 1000.0 / (self.per_second.max(1) * self.fields) as f32;
            let rel = if t < 500.0 { t } else { t - 1000.0 };
            d.paint(frame, rel, flash);
        }
        if self.marker {
            // Un carré qui fait l'aller en deux secondes, en bas : une image figée se voit.
            let period = 2 * self.per_second * self.fields;
            let pos = ((n * self.fields + field) % period) as usize;
            let x = (width - 6 * s) * pos / period as usize;
            frame.fill(x, height - 14 * s, x + 6 * s, height - 8 * s, picture::grey(1.0));
        }
        let white = picture::grey(1.0);
        // Les images en mouvement avancent d'une trame à l'autre.
        let (fps, moment) = (self.fps * self.fields as f32, n * self.fields + field);
        for (o, placed) in &mut self.overlays {
            if let Some(p) = placed {
                let (x, y) = match &mut p.mover {
                    Some(m) => {
                        m.step(moment, fps, p.speed, width.saturating_sub(p.sprite.w) as f32, height.saturating_sub(p.sprite.h) as f32);
                        (m.x.round() as i64, m.y.round() as i64)
                    }
                    None => Self::corner(o, &p.sprite, width, height),
                };
                p.sprite.draw(frame, x, y);
                continue;
            }
            let (face, value) = match o.kind.as_str() {
                "timecode" => (text::Face::Mono, tc),
                "clock" => (text::Face::Mono, clock),
                _ => (text::Face::Sans, o.text.as_str()),
            };
            let px = ((o.size * height as f32) as u32).max(10);
            let (tw, th) = text::measure(face, px, value);
            let x = ((o.x * width as f32) as usize).saturating_sub(tw / 2).min(width.saturating_sub(tw));
            let y = ((o.y * height as f32) as usize).saturating_sub(th / 2).min(height.saturating_sub(th));
            text::plate(frame, x, y, face, px, value, white);
        }
        flash
    }
}

/// L'heure du serveur dans son fuseau (« 09:41:12 »).
fn clock_text(timezone: &str) -> String {
    let t = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::get(timezone).unwrap_or(jiff::tz::TimeZone::UTC));
    format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
}

/// L'identification des canaux d'une mire.
fn ident_of(g: &Generator) -> Option<sound::Ident> {
    g.channel_ident.then_some(sound::Ident { tone_ms: g.ident_tone_ms, gap_ms: g.ident_gap_ms })
}

/// Le timecode d'une image dans son grain (entrelacé : la première trame ; rien dans la seconde).
fn write_timecode(dw: &mut strata_mxl::DataWriter, tc: &strata_core::timecode::Timecode, at: u64, interlaced: bool) -> Result<(), String> {
    let atc = [strata_mxl::anc::atc_packet(tc.hours, tc.minutes, tc.seconds, tc.frames, tc.drop_frame)];
    if !interlaced {
        return dw.write_at(at, &atc, 0);
    }
    dw.write_at(at, &atc, 2)?;
    dw.write_at(at + 1, &[], 3)
}

fn generate(w: &Wanted, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let g = &w.gen;
    let v = w.video;
    let name = flow(&g.id);
    let vid = strata_mxl::flow_id(&name);
    let aid = strata_mxl::flow_id(&crate::streams::audio_of(&name));
    let label = format!("Mire {}", g.name);
    let mut vw = mxl.video_writer(vid, &label, &v)?;
    let mut aw = mxl.audio_writer(aid, &label, g.channels)?;
    // Le timecode en données (ATC), à la cadence des grains de l'image.
    let mut dw = mxl.data_writer(strata_mxl::flow_id(&data_of(&name)), &label, (v.rate.0 * (1 + v.interlaced as u32), v.rate.1))?;
    let mut snd = sound::Sound::new(&g.tone, g.level, g.channels as usize, ident_of(g)).beeping(g.pattern == "syncdial");
    let mut painter = Painter::new(g, &v, &w.data_dir);
    let blank = || picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
    let mut frame = blank();
    let mut lower = v.interlaced.then(blank);
    let (num, den) = (v.rate.0.max(1) as u64, v.rate.1.max(1) as u64);
    // Les images sur la grille de MXL : l'image `at` est peinte au début de son grain et posée à
    // son index (pas « à la suite » de la précédente, qui avance d'un grain quand une image finit
    // d'être écrite après la frontière).
    let step = 1 + v.interlaced as u64;
    let mut at = vw.index_at(mxl.now_ns()) + step;
    let mut acc = 0u64;
    let mut tick = Instant::now();
    let mut rec = crate::hardware::fluidity::Recorder::default();
    // Un fil de cadence : une image peinte par grain, puis il dort (pas en temps réel : `rt::paced`).
    rec.wake.realtime = crate::hardware::rt::paced();
    let period = Duration::from_nanos(1_000_000_000 * den / num);
    for n in 0u64.. {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let now = mxl.now_ns();
        if vw.time_of(at) > now + 1_000_000_000 {
            // L'heure revenue en arrière : on repart de maintenant.
            at = vw.index_at(now) + step;
        }
        let due = vw.time_of(at);
        if due > now {
            crate::hardware::rt::sleep(Duration::from_nanos((due - now).min(1_000_000_000)));
        } else if vw.index_at(now) > at + 2 * step {
            // Plus de deux images de retard (machine chargée, heure qui a sauté) : on repart de
            // maintenant.
            at = vw.index_at(now);
        }
        // Le retard du réveil sur l'instant du grain.
        rec.wake.note(Duration::from_nanos(mxl.now_ns().saturating_sub(due)), period);
        // Le timecode de l'image elle-même (l'instant de son grain, 1 ms après son début), pas celui
        // du réveil : un réveil en retard ne fait ni sauter ni répéter l'aiguille.
        let late = mxl.now_ns() as i128 - vw.time_of(at) as i128;
        let instant = now_unix_ns() - late + 1_000_000;
        let tc = strata_core::timecode::house_timecode(instant, &w.house, strata_core::timecode::TcRate::of_rate(v.rate), &w.timezone, w.tai_offset);
        let clock = clock_text(&w.timezone);
        let flash = match lower.as_mut() {
            Some(l) => painter.paint_fields(&mut frame, l, tc.frames, &tc.to_string(), &clock, n),
            None => painter.paint(&mut frame, tc.frames, &tc.to_string(), &clock, n),
        };
        vw.write_uyvy_at(&frame.data, frame.stride(), at)?;
        write_timecode(&mut dw, &tc, at, v.interlaced)?;
        at += step;
        // Le son de cette image, posé à son instant (calage exact) ; le bip du cadran à l'éclair.
        acc += sound::RATE * den;
        let k = (acc / num) as usize;
        acc %= num;
        if let Some(at) = vw.last_frame_audio_index() {
            aw.write_at(at, &snd.next(k, flash))?;
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let flow = crate::hardware::fluidity::InputTiming { dropped: vw.dropped(), holes: vw.holes(), ahead: Some(vw.ahead()), ..Default::default() };
            let point = rec.point(None, None, Some(flow));
            set(&|st| {
                st.fluidity = Some(point.clone());
                st.state = GenState::Running;
                st.frames = n + 1;
                st.error = None;
            });
        }
    }
    Ok(())
}

// ---------- L'aperçu en direct des réglages ----------

/// La hauteur de l'aperçu en direct (peint à cette taille : léger pour le serveur).
const DRAFT_HEIGHT: u32 = 540;
/// Un aperçu que personne ne regarde ni ne change depuis : oublié.
const DRAFT_IDLE: Duration = Duration::from_secs(30);

/// Le peintre d'un aperçu : pour quels réglages, son image, sa vidéo.
type DraftPainter = (Generator, Painter, picture::Frame, Video);

/// Les réglages d'une fenêtre de réglage, pas encore enregistrés, et de quoi les peindre.
struct Draft {
    gen: Generator,
    asked: Instant,
    start: Instant,
    /// Le peintre des réglages `gen` (refait quand ils changent).
    painter: Option<DraftPainter>,
    /// L'horloge maison, le fuseau, l'écart TAI, la vidéo sans format (relus toutes les 5 s).
    clock: Option<(Instant, strata_core::timecode::HouseClock, String, u32, Video)>,
}

/// La vidéo de l'aperçu : celle de la mire, réduite à `DRAFT_HEIGHT` de haut (même cadence).
fn draft_video(v: Video) -> Video {
    if v.height <= DRAFT_HEIGHT {
        return v;
    }
    let width = ((v.width as u64 * DRAFT_HEIGHT as u64 / v.height as u64) as u32 + 1) & !1;
    Video { width, height: DRAFT_HEIGHT, ..v }
}

impl Engine {
    fn draft(&self, key: &str) -> Option<Arc<Mutex<Draft>>> {
        self.drafts.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
    }

    /// Pose (ou change) les réglages de l'aperçu `key` ; oublie ceux qu'on ne regarde plus.
    fn set_draft(&self, key: &str, gen: Generator) {
        let mut map = self.drafts.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, d| d.try_lock().map_or(true, |d| d.asked.elapsed() < DRAFT_IDLE));
        if let Some(d) = map.get(key) {
            let mut d = d.lock().unwrap_or_else(|e| e.into_inner());
            d.gen = gen;
            d.asked = Instant::now();
            return;
        }
        if map.len() < 32 {
            map.insert(key.to_string(), Arc::new(Mutex::new(Draft { gen, asked: Instant::now(), start: Instant::now(), painter: None, clock: None })));
        }
    }

    fn drop_draft(&self, key: &str) {
        self.drafts.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
    }
}

/// Une image de l'aperçu `key`, peinte maintenant (timecode et heure de maintenant), en JPEG.
fn draft_frame(s: &AppState, key: &str) -> Result<Arc<Vec<u8>>, String> {
    let d = s.patterns.draft(key).ok_or("no preview")?;
    let mut d = d.lock().unwrap_or_else(|e| e.into_inner());
    d.asked = Instant::now();
    if d.clock.as_ref().is_none_or(|c| c.0.elapsed() > Duration::from_secs(5)) {
        let (house, tz, tai, idle) = clock_of(s);
        d.clock = Some((Instant::now(), house, tz, tai, idle));
    }
    let Some((_, house, tz, tai, idle)) = d.clock.clone() else { return Err("no preview".into()) };
    let Draft { gen, start, painter, .. } = &mut *d;
    if painter.as_ref().is_none_or(|(g, ..)| g != gen) {
        let v = draft_video(video_of(&gen.format).unwrap_or(idle));
        let p = Painter::new(gen, &v, &s.data_dir);
        let frame = match painter.take() {
            Some((_, _, f, old)) if old == v => f,
            _ => picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0)),
        };
        *painter = Some((gen.clone(), p, frame, v));
    }
    let Some((_, p, frame, v)) = painter.as_mut() else { return Err("no preview".into()) };
    let tc = strata_core::timecode::house_timecode(now_unix_ns(), &house, strata_core::timecode::TcRate::of_rate(v.rate), &tz, tai);
    let n = (start.elapsed().as_secs_f64() * v.rate.0.max(1) as f64 / v.rate.1.max(1) as f64) as u64;
    p.paint(frame, tc.frames, &tc.to_string(), &clock_text(&tz), n);
    crate::hardware::capture::jpeg(&frame.data, v.width, v.height, frame.stride(), v.width).map(Arc::new)
}

// ---------- L'API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/patterns", get(read).put(write))
        .route("/api/patterns/draft/{key}", put(set_draft).delete(drop_draft))
        .route("/api/patterns/draft/{key}/live", get(live_draft))
        .route("/api/patterns/images", post(add_image).layer(DefaultBodyLimit::max(logo::MAX_BYTES + 4096)))
        .route("/api/patterns/images/{name}", get(image))
}

fn view(s: &AppState) -> Value {
    let cfg = PatternsConfig::load(&s.data_dir);
    let gens: Vec<Value> = cfg
        .generators
        .iter()
        .map(|g| {
            let mut v = json!(g);
            v["status"] = json!(if g.enabled { s.patterns.status_of(&g.id) } else { None });
            v["source"] = json!(flow(&g.id));
            v
        })
        .collect();
    json!({ "generators": gens, "mxl": crate::hardware::mxl_of(s).is_some() })
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || view(&s2)).await?))
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut cfg): Json<PatternsConfig>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    cfg.check().map_err(bad)?;
    let s2 = s.clone();
    let v = blocking(move || {
        {
            let _w = write_lock();
            cfg.save(&s2.data_dir).map_err(|e| e.to_string())?;
            logo::sweep(&s2.data_dir, &cfg.images());
        }
        reconcile(&s2);
        Ok::<_, String>(view(&s2))
    })
    .await?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    tracing::info!("mires changées par {}", me.username);
    Ok(Json(v))
}

/// Une clé d'aperçu (donnée par la page) : lettres, chiffres, tirets.
fn draft_key(key: &str) -> ApiResult<()> {
    if key.is_empty() || key.len() > 64 || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(bad("bad preview key"));
    }
    Ok(())
}

/// Les réglages de l'aperçu en direct (pas encore enregistrés), vérifiés comme à l'enregistrement.
async fn set_draft(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(key): UrlPath<String>,
    Json(mut g): Json<Generator>,
) -> ApiResult<StatusCode> {
    require(me.admin)?;
    draft_key(&key)?;
    // Une nouvelle mire n'a encore ni identifiant ni, parfois, de nom.
    if g.id.is_empty() {
        g.id = "draft".into();
    }
    if g.name.trim().is_empty() {
        g.name = "—".into();
    }
    let mut one = PatternsConfig { generators: vec![g] };
    one.check().map_err(bad)?;
    s.patterns.set_draft(&key, one.generators.remove(0));
    Ok(StatusCode::NO_CONTENT)
}

async fn drop_draft(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(key): UrlPath<String>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    s.patterns.drop_draft(&key);
    Ok(StatusCode::NO_CONTENT)
}

/// L'aperçu en direct (MJPEG, 25 images par seconde au plus), tant que la page le lit.
async fn live_draft(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(key): UrlPath<String>) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    draft_key(&key)?;
    if s.patterns.draft(&key).is_none() {
        return Err((StatusCode::NOT_FOUND, "no preview".into()));
    }
    Ok(crate::hardware::preview::mjpeg(move || draft_frame(&s, &key)))
}

/// Une image à incruster (PNG, 8 Mo au plus) : rend son nom, sa largeur, sa hauteur.
async fn add_image(State(s): State<Shared>, CurrentUser(me): CurrentUser, body: Bytes) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let (name, w, h) = blocking(move || logo::store(&s2.data_dir, &body)).await?.map_err(bad)?;
    tracing::info!("image de mire {name} envoyée par {}", me.username);
    Ok(Json(json!({ "image": name, "width": w, "height": h })))
}

async fn image(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(name): UrlPath<String>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    if !logo::valid_name(&name) {
        return Err((StatusCode::NOT_FOUND, "no such image".into()));
    }
    let path = logo::dir(&s.data_dir).join(&name);
    let bytes = tokio::fs::read(path).await.map_err(|_| (StatusCode::NOT_FOUND, "no such image".to_string()))?;
    // Nommée par son empreinte : elle ne change jamais.
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen(id: &str) -> Generator {
        Generator { id: id.into(), name: id.to_uppercase(), ..Generator::default() }
    }

    #[test]
    fn checks() {
        let mut c = PatternsConfig { generators: vec![gen("a"), gen("b")] };
        c.check().unwrap();
        let mut c = PatternsConfig { generators: vec![gen("a"), gen("a")] };
        assert!(c.check().is_err(), "same id");
        let mut c = PatternsConfig { generators: vec![Generator { pattern: "rainbow".into(), ..gen("a") }] };
        assert!(c.check().is_err());
        let mut c = PatternsConfig { generators: vec![Generator { level: 6.0, channels: 99, ..gen("a") }] };
        c.check().unwrap();
        assert_eq!((c.generators[0].level, c.generators[0].channels), (0.0, 16));
    }

    #[test]
    fn a_pattern_is_a_source() {
        assert_eq!(flow("barres"), "pattern/barres");
        assert_eq!(crate::streams::audio_of(&flow("barres")), "pattern/barres/audio");
    }

    #[test]
    fn a_frame_is_drawn() {
        let g = Generator { pattern: "syncdial".into(), ..gen("a") };
        let v = video_of("720p50").unwrap();
        let mut p = Painter::new(&g, &v, Path::new("/nonexistent"));
        let mut f = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
        assert!(!p.paint(&mut f, 3, "10:00:00:03", "10:00:00", 3));
        assert!(crate::hardware::capture::jpeg(&f.data, v.width, v.height, f.stride(), 320).is_ok());
        // L'éclair (et le bip) à la première image de la seconde, comme avant.
        assert!(p.paint(&mut f, 0, "10:00:01:00", "10:00:01", 50));
    }

    /// Avec la vraie bibliothèque MXL (`STRATA_MXL_LIB`) : le timecode de la mire se relit.
    #[test]
    #[ignore]
    fn a_pattern_sends_its_timecode() {
        for format in ["1080i50", "720p50"] {
            let dir = std::env::temp_dir().join(format!("strata-pattern-tc-{format}-{}", std::process::id()));
            let mxl = Mxl::open_at(&dir).unwrap();
            let w = Wanted {
                gen: Generator { pattern: "syncdial".into(), ..gen("a") },
                video: video_of(format).unwrap(),
                house: Default::default(),
                timezone: "UTC".into(),
                tai_offset: 37,
                data_dir: dir.clone(),
            };
            let stop = AtomicBool::new(false);
            std::thread::scope(|t| {
                t.spawn(|| generate(&w, &mxl, &stop, &|_| {}).unwrap());
                std::thread::sleep(Duration::from_millis(500));
                let mut r = mxl.data_reader(strata_mxl::flow_id("pattern/a/data")).unwrap();
                let mut seen = Vec::new();
                let end = Instant::now() + Duration::from_secs(2);
                while Instant::now() < end {
                    while let Some((p, field)) = r.next_grain() {
                        assert_eq!(p.is_empty(), field == 3);
                        seen.extend(p.iter().filter_map(strata_mxl::anc::atc_timecode));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                stop.store(true, Ordering::Relaxed);
                seen.dedup();
                assert!((48..=52).contains(&seen.len()), "{format}: {} timecodes in two seconds", seen.len());
                assert!(seen.windows(2).all(|w| w[1].3 == (w[0].3 + 1) % 25), "{format}: {seen:?}");
            });
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn each_field_has_its_own_instant() {
        let g = Generator { pattern: "syncdial".into(), burn_tc: false, ..gen("a") };
        let paint = |format: &str, frames: u8, n: u64| {
            let v = video_of(format).unwrap();
            let mut p = Painter::new(&g, &v, Path::new("/nonexistent"));
            let blank = || picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
            let (mut f, mut l) = (blank(), blank());
            match v.interlaced {
                true => p.paint_fields(&mut f, &mut l, frames, "", "", n),
                false => p.paint(&mut f, frames, "", "", n),
            };
            f
        };
        // Les trames d'une image 1080i50 sont celles de deux images 1080p50 qui se suivent.
        let (i, a, b) = (paint("1080i50", 3, 3), paint("1080p50", 6, 6), paint("1080p50", 7, 7));
        let line = |f: &picture::Frame, y: usize| f.data[y * f.stride()..(y + 1) * f.stride()].to_vec();
        assert!(a.data != b.data);
        for y in 0..1080 {
            assert!(line(&i, y) == line(if y % 2 == 0 { &a } else { &b }, y), "line {y}");
        }
    }

    /// Le temps de peindre une image 1080i50 du cadran (à lancer à la main, en release).
    #[test]
    #[ignore]
    fn painting_time() {
        let g = Generator { pattern: "syncdial".into(), ..gen("a") };
        let v = video_of("1080i50").unwrap();
        let mut p = Painter::new(&g, &v, Path::new("/nonexistent"));
        let blank = || picture::Frame::new(1920, 1080, picture::grey(0.0));
        let (mut f, mut l) = (blank(), blank());
        let t = Instant::now();
        for n in 0..100u64 {
            p.paint_fields(&mut f, &mut l, (n % 25) as u8, "10:00:00:00", "10:00:00", n);
        }
        println!("{:?} par image", t.elapsed() / 100);
        if let Ok(dir) = std::env::var("STRATA_SHOT") {
            p.paint_fields(&mut f, &mut l, 5, "10:00:00:05", "10:00:00", 101);
            std::fs::write(format!("{dir}/cadran.uyvy"), &f.data).unwrap();
        }
    }

    #[test]
    fn old_sync_patterns_become_the_dial() {
        let mut c =
            PatternsConfig { generators: vec![Generator { pattern: "lipsync".into(), ..gen("a") }, Generator { pattern: "avsync".into(), ..gen("b") }] };
        c.check().unwrap();
        assert!(c.generators.iter().all(|g| g.pattern == "syncdial"));
        // L'ancien réglage d'une fréquence par canal est ignoré.
        let g: Generator = serde_json::from_value(json!({ "id": "a", "name": "A", "tonePerChannel": true, "channelIdent": true })).unwrap();
        assert!(g.channel_ident && (g.ident_tone_ms, g.ident_gap_ms) == (1000, 250));
        assert!(serde_json::to_value(&g).unwrap().get("tonePerChannel").is_none());
    }

    #[test]
    fn an_image_overlay_moves_and_is_checked() {
        let dir = std::env::temp_dir().join(format!("strata-patterns-{}", std::process::id()));
        // Un logo blanc opaque de 20 × 20.
        let mut png = Vec::new();
        {
            let mut e = ::png::Encoder::new(&mut png, 20, 20);
            e.set_color(::png::ColorType::Rgba);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[255u8; 20 * 20 * 4]).unwrap();
        }
        let (name, ..) = logo::store(&dir, &png).unwrap();
        let logo = Overlay { kind: "image".into(), image: name.clone(), x: 0.5, y: 0.5, size: 0.1, moving: true, ..Overlay::default() };
        let mut c = PatternsConfig { generators: vec![Generator { pattern: "black".into(), marker: false, overlays: Some(vec![logo.clone()]), ..gen("a") }] };
        c.check().unwrap();
        assert_eq!(c.generators[0].overlays.as_ref().unwrap()[0].speed, SPEED);
        assert_eq!(c.images(), vec![name.clone()]);
        let mut bad_name = c.clone();
        bad_name.generators[0].overlays.as_mut().unwrap()[0].image = "../../etc/passwd".into();
        assert!(bad_name.check().is_err());
        // En mouvement : le logo n'est pas au même endroit deux secondes plus tard.
        let v = video_of("720p50").unwrap();
        let mut p = Painter::new(&c.generators[0], &v, &dir);
        let mut f = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
        let white = |f: &picture::Frame| f.data.as_chunks::<2>().0.iter().position(|c| c[1] > 200);
        p.paint(&mut f, 1, "", "", 0);
        let a = white(&f);
        assert!(a.is_some());
        p.paint(&mut f, 1, "", "", 100);
        assert!(white(&f).is_some() && white(&f) != a);
        // Fixe : toujours au même endroit.
        c.generators[0].overlays.as_mut().unwrap()[0].moving = false;
        let mut p = Painter::new(&c.generators[0], &v, &dir);
        p.paint(&mut f, 1, "", "", 0);
        let a = white(&f);
        p.paint(&mut f, 1, "", "", 100);
        assert_eq!(white(&f), a);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_live_preview_is_small_and_follows_the_settings() {
        assert_eq!(draft_video(video_of("1080i50").unwrap()).height, 540);
        assert_eq!(draft_video(video_of("1080i50").unwrap()).width, 960);
        assert_eq!(draft_video(video_of("2160p50").unwrap()).width, 960);
        assert_eq!(draft_video(video_of("576i50").unwrap()).height, 540);
        let e = Engine::default();
        e.set_draft("k1", gen("a"));
        assert!(e.draft("k1").is_some());
        e.set_draft("k1", Generator { pattern: "black".into(), ..gen("a") });
        assert_eq!(e.draft("k1").unwrap().lock().unwrap().gen.pattern, "black");
        e.drop_draft("k1");
        assert!(e.draft("k1").is_none());
        assert!(draft_key("ab-12").is_ok() && draft_key("../x").is_err() && draft_key("").is_err());
    }
}
