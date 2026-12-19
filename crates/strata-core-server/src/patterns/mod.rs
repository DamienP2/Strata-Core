//! Les mires du Core (Réglages › Flux › Sources › Mires) : des sources comme les autres. Chaque
//! mire en marche écrit son image et son son en MXL (`pattern/<id>`, `pattern/<id>/audio`) ;
//! on la sonde dans Probe, on l'enregistre dans LiveCut, on l'envoie depuis Destinations (une
//! sortie SDI, réseau ou NDI la prend comme source).
//!
//! Le dessin (mires, cadran, texte lissé) et le son viennent de l'ancien générateur de Probe.
mod dial;
mod picture;
mod sound;
mod text;

use axum::{
    extract::State,
    http::{header, StatusCode},
    response::IntoResponse,
    routing::{get, post},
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
    /// `lipsync` (éclair blanc et bip coupé, une fois par seconde), `avsync`, `syncdial`.
    pub pattern: String,
    /// La couleur unie (`solid`), `#RRGGBB`.
    pub color: String,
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
    /// L'identification des canaux (le canal n coupé n fois toutes les 4 s).
    pub channel_ident: bool,
    /// Le canal n à n fois la fréquence.
    pub tone_per_channel: bool,
    /// Les incrustations, placées et dimensionnées librement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlays: Option<Vec<Overlay>>,
}

/// Une incrustation : un texte (`{name}` et `{format}` y sont remplacés), le timecode maison ou
/// l'heure du serveur, centré en (`x`, `y`) (part de la largeur et de la hauteur), haut de `size`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Overlay {
    /// `text`, `timecode`, `clock`.
    pub kind: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

impl Default for Overlay {
    fn default() -> Self {
        Overlay { kind: "text".into(), text: String::new(), x: 0.5, y: 0.5, size: 0.06 }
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
            let y = if self.pattern == "avsync" { 0.18 } else { 0.5 };
            v.push(Overlay { kind: "text".into(), text: self.ident.clone(), x: 0.5, y, size: 1.0 / 15.0 });
        }
        if self.burn_tc {
            v.push(Overlay { kind: "timecode".into(), text: String::new(), x: 0.5, y: 0.83, size: 1.0 / 16.0 });
        }
        if self.clock {
            v.push(Overlay { kind: "clock".into(), text: String::new(), x: 0.88, y: 0.08, size: 1.0 / 22.0 });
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
            ident: String::new(),
            burn_tc: true,
            clock: false,
            marker: true,
            tone: "1k".into(),
            level: -18.0,
            channels: 8,
            channel_ident: false,
            tone_per_channel: false,
            overlays: None,
        }
    }
}

/// Le nom du flux d'image d'une mire (le son : `<flux>/audio`).
pub fn flow(id: &str) -> String {
    format!("pattern/{id}")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PatternsConfig {
    pub generators: Vec<Generator>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("patterns.json")
}

impl PatternsConfig {
    pub fn load(data_dir: &Path) -> PatternsConfig {
        strata_core::files::read_json(&file(data_dir)).unwrap_or_default()
    }

    pub(crate) fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        strata_core::files::write_json(&file(data_dir), self, false)
    }

    /// Vérifie et nettoie les réglages.
    pub fn check(&mut self) -> Result<(), String> {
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
            if g.pattern == "solid" && picture::hex(&g.color).is_none() {
                return Err(format!("{}: the colour is #RRGGBB", g.name));
            }
            g.level = g.level.clamp(-60.0, 0.0);
            g.channels = g.channels.clamp(1, 16);
            if let Some(list) = g.overlays.as_mut() {
                if list.len() > 12 {
                    return Err(format!("{}: 12 overlays at most", g.name));
                }
                for o in list.iter_mut() {
                    if !matches!(o.kind.as_str(), "text" | "timecode" | "clock") {
                        return Err(format!("{}: unknown overlay {}", g.name, o.kind));
                    }
                    o.text = o.text.trim().chars().take(80).collect();
                    o.x = o.x.clamp(0.0, 1.0);
                    o.y = o.y.clamp(0.0, 1.0);
                    o.size = o.size.clamp(0.015, 0.3);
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
            tracing::info!("test pattern {} started", w.gen.name);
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
        .map(|g| Wanted { gen: g.clone(), video: video_of(&g.format).unwrap_or(idle), house: house.clone(), timezone: timezone.clone(), tai_offset })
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

/// Ce qui dessine une image de mire : la mire (calculée une fois), puis ce qui change à chaque
/// image (éclair, curseur, repère, identification, timecode, heure). Le même pour l'antenne et
/// pour l'aperçu de la fenêtre de réglage.
pub struct Painter {
    base: picture::Frame,
    width: usize,
    height: usize,
    s: usize,
    av: picture::AvScale,
    pattern: String,
    per_second: u64,
    marker: bool,
    /// Les incrustations, textes résolus (`{name}`, `{format}`).
    overlays: Vec<Overlay>,
    dial: Option<dial::Dial>,
}

impl Painter {
    pub fn new(g: &Generator, v: &strata_mxl::Video) -> Painter {
        let (width, height) = (v.width as usize, v.height as usize);
        let format_name = crate::streams::engine::format_name(v);
        Painter {
            base: picture::pattern(&g.pattern, width, height, &g.color),
            width,
            height,
            s: picture::scale(height),
            av: picture::av_scale(width, height),
            pattern: g.pattern.clone(),
            per_second: (v.rate.0.max(1) as u64).div_ceil(v.rate.1.max(1) as u64),
            marker: g.marker,
            overlays: g
                .overlays()
                .into_iter()
                .map(|o| Overlay { text: o.text.replace("{name}", &g.name).replace("{format}", &format_name), ..o })
                .filter(|o| o.kind != "text" || !o.text.is_empty())
                .collect(),
            dial: (g.pattern == "syncdial").then(|| dial::Dial::new(width, height)),
        }
    }

    /// L'image `n` (son timecode : `frames` dans la seconde, `tc` en texte ; l'heure `clock`).
    /// Vrai si c'est l'image de l'éclair (le son s'y coupe ou y bipe).
    pub fn paint(&self, frame: &mut picture::Frame, frames: u8, tc: &str, clock: &str, n: u64) -> bool {
        let (width, height, s) = (self.width, self.height, self.s);
        let avsync = self.pattern == "avsync";
        let syncdial = self.dial.is_some();
        // La mire de calage : un éclair blanc la première image de chaque seconde.
        let flash = (self.pattern == "lipsync" || avsync || syncdial) && frames == 0;
        if flash && self.pattern == "lipsync" {
            frame.fill(0, 0, width, height, picture::grey(1.0));
        } else {
            frame.data.copy_from_slice(&self.base.data);
        }
        if avsync {
            // Le curseur : au 0 à l'éclair, à droite après (le son qui arrive en retard), à
            // gauche avant.
            let t = frames as i64 * 1000 / self.per_second.max(1) as i64;
            let rel = if t < 500 { t } else { t - 1000 };
            let av = &self.av;
            let x = av.x0 as i64 + (av.x1 - av.x0) as i64 * (rel + 500) / 1000;
            let x = x.max(0) as usize;
            frame.fill(x.saturating_sub(s), av.y.saturating_sub(av.tick * 4), x + s, av.y + av.tick * 2, picture::ycc(1.0, 0.8, 0.0));
            if flash {
                // L'éclair : un carré blanc au centre (là où l'analyseur regarde).
                let half = height / 8;
                frame.fill(width / 2 - half, height / 2 - half, width / 2 + half, height / 2 + half, picture::grey(1.0));
            }
        }
        if let Some(d) = &self.dial {
            // L'aiguille : au 0 à l'éclair, à droite après (le son qui arrive en retard).
            let t = frames as i64 * 1000 / self.per_second.max(1) as i64;
            let rel = if t < 500 { t } else { t - 1000 };
            d.paint(frame, rel as f32, flash);
        }
        if self.pattern == "lipsync" && !flash {
            // Un trait qui avance d'un bord à l'autre en une seconde : on voit où en est l'éclair.
            let x = width * frames as usize / self.per_second.max(1) as usize;
            frame.fill(x, height / 3, x + 2 * s, height * 2 / 3, picture::grey(0.9));
        }
        if self.marker && (!flash || syncdial) {
            // Un carré qui fait l'aller en deux secondes, en bas : une image figée se voit.
            let period = 2 * self.per_second;
            let pos = (n % period) as usize;
            let x = (width - 6 * s) * pos / period as usize;
            frame.fill(x, height - 14 * s, x + 6 * s, height - 8 * s, picture::grey(1.0));
        }
        // L'éclair plein écran reste blanc partout : c'est lui que l'analyseur cherche.
        if flash && self.pattern == "lipsync" {
            return flash;
        }
        let white = picture::grey(1.0);
        for o in &self.overlays {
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

fn generate(w: &Wanted, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let g = &w.gen;
    let v = w.video;
    let name = flow(&g.id);
    let vid = strata_mxl::flow_id(&name);
    let aid = strata_mxl::flow_id(&crate::streams::audio_of(&name));
    let label = format!("Mire {}", g.name);
    let mut vw = mxl.video_writer(vid, &label, &v)?;
    let mut aw = mxl.audio_writer(aid, &label, g.channels)?;
    let mut snd = sound::Sound::new(&g.tone, g.level, g.channels as usize, g.channel_ident)
        .beeping(g.pattern == "avsync" || g.pattern == "syncdial")
        .per_channel(g.tone_per_channel);
    let painter = Painter::new(g, &v);
    let mut frame = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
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
        let tc = strata_core::timecode::house_timecode(now_unix_ns(), &w.house, strata_core::timecode::TcRate::of_rate(v.rate), &w.timezone, w.tai_offset);
        let clock = clock_text(&w.timezone);
        let flash = painter.paint(&mut frame, tc.frames, &tc.to_string(), &clock, n);
        vw.write_uyvy_at(&frame.data, frame.stride(), at)?;
        at += step;
        // Le son de cette image, posé à son instant (calage exact) ; silence pendant l'éclair.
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

// ---------- L'API ----------

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/patterns", get(read).put(write)).route("/api/patterns/still.jpg", post(still))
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
        cfg.save(&s2.data_dir).map_err(|e| e.to_string())?;
        reconcile(&s2);
        Ok::<_, String>(view(&s2))
    })
    .await?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    tracing::info!("test patterns changed by {}", me.username);
    Ok(Json(v))
}

/// Une image d'un réglage pas encore enregistré, au timecode et à l'heure de maintenant.
async fn still(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(g): Json<Generator>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let s2 = s.clone();
    let jpeg = blocking(move || {
        let (house, timezone, tai, idle) = clock_of(&s2);
        let v = video_of(&g.format).unwrap_or(idle);
        let painter = Painter::new(&g, &v);
        let mut frame = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
        let tc = strata_core::timecode::house_timecode(now_unix_ns(), &house, strata_core::timecode::TcRate::of_rate(v.rate), &timezone, tai);
        // Pas l'image de l'éclair (on verrait du blanc) : une image dans la seconde.
        let frames = if tc.frames == 0 { 1 } else { tc.frames };
        painter.paint(&mut frame, frames, &tc.to_string(), &clock_text(&timezone), frames as u64);
        crate::hardware::capture::jpeg(&frame.data, v.width, v.height, frame.stride(), 960)
    })
    .await?
    .map_err(bad)?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], jpeg))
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
    fn a_still_is_drawn() {
        let g = Generator { pattern: "syncdial".into(), ..gen("a") };
        let v = video_of("720p50").unwrap();
        let p = Painter::new(&g, &v);
        let mut f = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
        p.paint(&mut f, 3, "10:00:00:03", "10:00:00", 3);
        assert!(crate::hardware::capture::jpeg(&f.data, v.width, v.height, f.stride(), 320).is_ok());
    }
}
