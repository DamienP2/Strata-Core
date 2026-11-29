//! Santé › Mires et analyse, le générateur : des mires (image, son, timecode) envoyées par le Core
//! vers n'importe quelle sortie — sortie SDI, flux ST 2110 envoyé, destination NDI, flux réseau —
//! ou dans un flux MXL qu'une appli lit. Chaque générateur écrit les flux MXL de sa destination,
//! que le Core envoie déjà (comme le ferait une appli) : image, son posé à l'instant de l'image
//! (calage exact), données (timecode ATC en ST 2110).
//!
//! - Réglages dans `testgen.json` ; un fil par générateur actif, tenu en accord avec eux.
//! - Une destination déjà écrite par une appli n'est pas prise : le générateur le dit.
pub mod dial;
pub mod picture;
pub mod sound;
pub mod text;

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mxl::{Mxl, Uuid, Video};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    hardware::{Direction, Essence, Function, HardwareConfig},
    state::Shared,
};

/// Un générateur de mire.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Generator {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Où l'envoyer : `sdi-out/<carte>/<n>`, `2110/<groupe>`, `ndi-out/<id>`, `stream-out/<id>` ou
    /// `mxl` (un flux MXL `testgen/<id>` pour les applis).
    pub target: String,
    /// Le format (« 1080i50 ») ; vide : la cadence maison en 1080 (un flux ST 2110 impose le sien).
    pub format: String,
    /// La mire : `bars75`, `bars100`, `smpte`, `ramp`, `checker`, `zoneplate`, `solid`, `black`,
    /// `lipsync` (éclair blanc et bip coupé, une fois par seconde), `avsync` (un curseur sur une
    /// échelle de ±500 ms, l'éclair et un bip court sur du silence : le calage de chaque canal).
    pub pattern: String,
    /// La couleur unie (`solid`), `#RRGGBB`.
    pub color: String,
    /// Le texte d'identification (vide : aucun) ; `{name}` et `{format}` y sont remplacés.
    pub ident: String,
    /// Le timecode maison incrusté.
    pub burn_tc: bool,
    /// L'heure du serveur incrustée.
    pub clock: bool,
    /// Un repère qui bouge : une image figée se voit.
    pub marker: bool,
    /// Le son : `1k`, `400`, `pink`, `silence`.
    pub tone: String,
    /// Le niveau (dBFS).
    pub level: f32,
    /// Les canaux (une destination ST 2110 impose ceux de ses flux de son).
    pub channels: u32,
    /// L'identification des canaux (le canal n coupé n fois toutes les 4 s).
    pub channel_ident: bool,
    /// Le canal n à n fois la fréquence (reconnu à l'oreille, au spectre, mesuré canal par canal).
    pub tone_per_channel: bool,
    /// Le timecode maison en ATC (flux de données d'un groupe ST 2110).
    pub atc: bool,
    /// Des sous-titres de test CEA-608 (CDP, ST 334-1) dans ce flux de données : l'heure, une
    /// ligne toutes les 2 s, en roll-up.
    pub test_captions: bool,
    /// Les incrustations, placées et dimensionnées librement. Absentes : celles des anciens
    /// réglages (`ident`, `burn_tc`, `clock`) à leur place habituelle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlays: Option<Vec<Overlay>>,
}

/// Une incrustation : un texte (`{name}` et `{format}` y sont remplacés), le timecode maison ou
/// l'heure du serveur, centré en (`x`, `y`) (part de la largeur et de la hauteur, 0 à 1), haut de
/// `size` (part de la hauteur de l'image).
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
            target: "mxl".into(),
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
            atc: true,
            test_captions: false,
            overlays: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TestgenConfig {
    pub generators: Vec<Generator>,
}

fn file(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("testgen.json")
}

impl TestgenConfig {
    pub fn load(data_dir: &Path) -> TestgenConfig {
        std::fs::read_to_string(file(data_dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        let tmp = file(data_dir).with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap_or_default())?;
        std::fs::rename(tmp, file(data_dir))
    }

    /// Vérifie et nettoie les réglages.
    pub fn check(&mut self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        let mut targets = std::collections::HashSet::new();
        for g in &mut self.generators {
            g.name = g.name.trim().to_string();
            g.ident = g.ident.trim().chars().take(48).collect();
            if g.id.is_empty() || g.id.len() > 64 || !g.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
                return Err(format!("{}: bad generator id", g.name));
            }
            if !ids.insert(g.id.clone()) {
                return Err(format!("two generators have the id {}", g.id));
            }
            if g.name.is_empty() {
                return Err("each generator needs a name".into());
            }
            if !picture::PATTERNS.contains(&g.pattern.as_str()) {
                return Err(format!("{}: unknown test pattern {}", g.name, g.pattern));
            }
            if !sound::TONES.contains(&g.tone.as_str()) {
                return Err(format!("{}: unknown test sound {}", g.name, g.tone));
            }
            if !g.format.is_empty() && crate::hardware::parse_format(&g.format).is_none() {
                return Err(format!("{}: unknown format {}", g.name, g.format));
            }
            if g.pattern == "solid" && picture::hex(&g.color).is_none() {
                return Err(format!("{}: the colour is #RRGGBB", g.name));
            }
            if !g.target.chars().all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c)) || g.target.len() > 200 {
                return Err(format!("{}: bad destination", g.name));
            }
            if g.enabled && g.target != "mxl" && !targets.insert(g.target.clone()) {
                return Err(format!("{}: another generator already sends to this destination", g.name));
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

/// Une destination possible : ce qu'on y écrit, et son nom.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub target: String,
    pub label: String,
    /// `sdi`, `2110`, `ndi`, `stream`, `mxl`.
    pub kind: &'static str,
    /// Le format imposé (ST 2110 : celui du flux).
    pub format: Option<String>,
    /// Les canaux imposés (ST 2110 : ceux des flux de son du groupe).
    pub channels: Option<u32>,
}

/// Le groupe d'un flux ST 2110 (lui-même s'il n'en a pas).
fn group_of(f: &crate::hardware::Flow) -> &str {
    if f.group.is_empty() {
        &f.id
    } else {
        &f.group
    }
}

/// Les destinations des générateurs d'après les réglages du serveur.
pub fn targets(hw: &HardwareConfig, streams: &crate::streams::StreamsConfig) -> Vec<Target> {
    let mut v = Vec::new();
    for c in &hw.cards {
        for (i, k) in c.connectors.iter().enumerate() {
            if k.function == Function::Output {
                let label = if k.name.is_empty() { format!("{} · SDI {}", c.name, i + 1) } else { format!("{} · SDI {} · {}", c.name, i + 1, k.name) };
                v.push(Target { target: format!("sdi-out/{}/{}", c.id, i + 1), label, kind: "sdi", format: None, channels: None });
            }
        }
    }
    for f in hw.flows.iter().filter(|f| f.direction == Direction::Output && f.essence == Essence::Video) {
        let g = group_of(f);
        let channels: u32 = hw
            .flows
            .iter()
            .filter(|a| a.direction == Direction::Output && a.essence == Essence::Audio && group_of(a) == g)
            .map(|a| a.channels as u32)
            .max()
            .unwrap_or(0);
        let format = hw.video_of(f).map(|(w, h, r, i)| crate::streams::engine::format_name(&Video { width: w, height: h, rate: r, interlaced: i }));
        v.push(Target { target: format!("2110/{g}"), label: f.name.clone(), kind: "2110", format, channels: (channels > 0).then_some(channels) });
    }
    for o in hw.ndi_outputs.iter().filter(|o| o.source.is_empty()) {
        v.push(Target { target: crate::hardware::ndi_out::out_flow(&o.id), label: o.name.clone(), kind: "ndi", format: None, channels: None });
    }
    for o in streams.outputs.iter().filter(|o| o.source.trim().is_empty()) {
        v.push(Target { target: crate::streams::output_flow(&o.id), label: o.name.clone(), kind: "stream", format: None, channels: None });
    }
    v
}

/// Les flux MXL d'une destination.
#[derive(Clone, Debug, PartialEq)]
pub struct Flows {
    pub video: (Uuid, String),
    /// Chaque flux de son et ses canaux.
    pub audio: Vec<(Uuid, String, u32)>,
    /// Le flux de données (ATC) et sa cadence.
    pub data: Option<(Uuid, String)>,
    /// Le format imposé.
    pub format: Option<Video>,
}

fn named(name: String) -> (Uuid, String) {
    (strata_mxl::flow_id(&name), name)
}

/// Les flux qu'un générateur écrit pour sa destination.
pub fn flows_of(g: &Generator, hw: &HardwareConfig) -> Result<Flows, String> {
    let plain = |base: String, channels: u32| {
        let audio = crate::streams::audio_of(&base);
        Flows { video: named(base), audio: vec![(strata_mxl::flow_id(&audio), audio, channels)], data: None, format: None }
    };
    let t = g.target.as_str();
    if t == "mxl" {
        return Ok(plain(format!("testgen/{}", g.id), g.channels));
    }
    if let Some(group) = t.strip_prefix("2110/") {
        let in_group: Vec<_> = hw.flows.iter().filter(|f| f.direction == Direction::Output && group_of(f) == group).collect();
        let video = in_group.iter().find(|f| f.essence == Essence::Video).ok_or("this ST 2110 flow is no longer sent")?;
        let format = hw.video_of(video).map(|(w, h, r, i)| Video { width: w, height: h, rate: r, interlaced: i });
        return Ok(Flows {
            video: named(format!("2110/{}", video.id)),
            audio: in_group
                .iter()
                .filter(|f| f.essence == Essence::Audio)
                .map(|f| (strata_mxl::flow_id(&format!("2110/{}", f.id)), format!("2110/{}", f.id), f.channels as u32))
                .collect(),
            data: in_group.iter().find(|f| f.essence == Essence::Data).map(|f| named(format!("2110/{}", f.id))),
            format,
        });
    }
    if t.starts_with("sdi-out/") || t.starts_with("ndi-out/") || t.starts_with("stream-out/") {
        return Ok(plain(t.to_string(), g.channels));
    }
    Err("unknown destination".into())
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
}

/// Ce que tient un générateur en marche (relancé quand ça change).
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub gen: Generator,
    pub flows: Flows,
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
    /// Les erreurs de réglage (destination disparue), par générateur.
    problems: Mutex<HashMap<String, String>>,
}

impl Engine {
    pub fn apply(&self, wanted: Vec<Wanted>, problems: HashMap<String, String>, mxl: Option<Arc<Mxl>>) {
        *self.problems.lock().unwrap() = problems;
        let wanted = if mxl.is_some() { wanted } else { Vec::new() };
        let stopped: Vec<Running> = {
            let mut run = self.running.lock().unwrap();
            let gone: Vec<String> = run.iter().filter(|(_, r)| !wanted.contains(&r.wanted)).map(|(k, _)| k.clone()).collect();
            gone.into_iter().filter_map(|k| run.remove(&k)).collect()
        };
        // Arrêtés d'abord : leurs flux sont libérés avant d'être repris.
        for r in stopped {
            r.halt();
        }
        let Some(mxl) = mxl else { return };
        let mut run = self.running.lock().unwrap();
        for w in wanted {
            if run.contains_key(&w.gen.id) {
                continue;
            }
            tracing::info!("test pattern {} started ({})", w.gen.name, w.gen.target);
            let status = Arc::new(Mutex::new(GenStatus::default()));
            let stop = Arc::new(AtomicBool::new(false));
            let thread = {
                let (w, status, stop, mxl) = (w.clone(), status.clone(), stop.clone(), mxl.clone());
                std::thread::Builder::new().name(format!("testgen-{}", w.gen.id)).spawn(move || run_gen(&w, &mxl, &stop, &status)).ok()
            };
            run.insert(w.gen.id.clone(), Running { wanted: w, stop, status, thread });
        }
    }

    pub fn stop_all(&self) {
        self.apply(Vec::new(), HashMap::new(), None);
    }

    pub fn status_of(&self, id: &str) -> Option<GenStatus> {
        if let Some(p) = self.problems.lock().unwrap().get(id) {
            return Some(GenStatus { state: GenState::Error, error: Some(p.clone()), ..GenStatus::default() });
        }
        self.running.lock().unwrap().get(id).map(|r| r.status.lock().unwrap().clone())
    }

    /// Les flux MXL écrits par les générateurs en marche (l'analyseur et l'aperçu les lisent).
    pub fn video_flow(&self, id: &str) -> Option<String> {
        self.running.lock().unwrap().get(id).map(|r| r.wanted.flows.video.1.clone())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Tient les générateurs en accord avec leurs réglages.
pub fn reconcile(s: &crate::state::AppState) {
    let cfg = TestgenConfig::load(&s.data_dir);
    let hw = HardwareConfig::load(&s.data_dir);
    let timezone = s.config.load().timezone.clone();
    let mut wanted = Vec::new();
    let mut problems = HashMap::new();
    for g in cfg.generators.iter().filter(|g| g.enabled) {
        let flows = match flows_of(g, &hw) {
            Ok(f) => f,
            Err(e) => {
                problems.insert(g.id.clone(), e);
                continue;
            }
        };
        let video = flows
            .format
            .or_else(|| crate::hardware::parse_format(&g.format).map(|(w, h, r, i)| Video { width: w, height: h, rate: r, interlaced: i }))
            .unwrap_or_else(|| hw.idle_video());
        wanted.push(Wanted { gen: g.clone(), flows, video, house: hw.clock.house.clone(), timezone: timezone.clone(), tai_offset: hw.ptp.tai_offset });
    }
    s.testgen.apply(wanted, problems, crate::hardware::mxl_of(s));
}

fn now_unix_ns() -> i128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128)
}

fn run_gen(w: &Wanted, mxl: &Mxl, stop: &AtomicBool, status: &Mutex<GenStatus>) {
    let set = |f: &dyn Fn(&mut GenStatus)| f(&mut status.lock().unwrap());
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
        // Réessaie (une appli qui écrivait la destination a pu s'arrêter).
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

fn generate(w: &Wanted, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let g = &w.gen;
    let v = w.video;
    // Une destination déjà écrite (une appli) n'est pas prise.
    if mxl.is_active(w.flows.video.0) {
        return Err("an app already writes this destination".into());
    }
    let label = format!("Mire {} (Strata Core)", g.name);
    let mut vw = mxl.video_writer(w.flows.video.0, &label, &v)?;
    let mut audio: Vec<(strata_mxl::AudioWriter, sound::Sound)> = Vec::new();
    for (id, _, ch) in &w.flows.audio {
        if mxl.is_active(*id) {
            continue;
        }
        let aw = mxl.audio_writer(*id, &label, *ch)?;
        audio.push((
            aw,
            sound::Sound::new(&g.tone, g.level, *ch as usize, g.channel_ident)
                .beeping(g.pattern == "avsync" || g.pattern == "syncdial")
                .per_channel(g.tone_per_channel),
        ));
    }
    let grains = if v.interlaced { (v.rate.0 * 2, v.rate.1) } else { v.rate };
    let mut data = match (&w.flows.data, g.atc || g.test_captions) {
        (Some((id, _)), true) if !mxl.is_active(*id) => Some(mxl.data_writer(*id, &label, grains)?),
        _ => None,
    };
    let mut cc = g.test_captions.then(crate::captions::Encoder::default);
    let cdp_rate = crate::captions::cdp_rate(v.rate);
    let mut cc_line = Instant::now() - Duration::from_secs(10);
    let mut cc_count = 0u32;
    let painter = Painter::new(g, &v);
    let mut frame = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
    let (num, den) = (v.rate.0.max(1) as u64, v.rate.1.max(1) as u64);
    let start = Instant::now();
    let mut acc = 0u64;
    let mut tick = Instant::now();
    for n in 0u64.. {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let tc = strata_core::timecode::house_timecode(now_unix_ns(), &w.house, strata_core::timecode::TcRate::of_rate(v.rate), &w.timezone, w.tai_offset);
        let t = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::get(&w.timezone).unwrap_or(jiff::tz::TimeZone::UTC));
        let clock = format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second());
        let flash = painter.paint(&mut frame, tc.frames, &tc.to_string(), &clock, n);
        vw.write_uyvy(&frame.data, frame.stride())?;
        // Le son de cette image, posé à son instant (calage exact) ; silence pendant l'éclair.
        acc += sound::RATE * den;
        let k = (acc / num) as usize;
        acc %= num;
        if let Some(at) = vw.last_frame_audio_index() {
            for (aw, snd) in audio.iter_mut() {
                let pcm = snd.next(k, flash);
                aw.write_at(at, &pcm)?;
            }
        }
        if let Some(d) = data.as_mut() {
            let mut packets = Vec::new();
            if g.atc {
                packets.push(strata_mxl::anc::atc_packet(tc.hours, tc.minutes, tc.seconds, tc.frames, tc.drop_frame));
            }
            if let Some(e) = cc.as_mut() {
                // Une ligne toutes les 2 s : l'heure, et une phrase avec des accents.
                if cc_line.elapsed() >= Duration::from_secs(2) {
                    cc_line = Instant::now();
                    cc_count += 1;
                    e.line(&if cc_count % 2 == 1 { format!("STRATA {clock}") } else { "Sous-titres de test à l'écran".to_string() });
                }
                packets.push(e.cdp(cdp_rate, n as u16));
            }
            if v.interlaced {
                d.write(&packets, 2)?;
                d.write(&[], 3)?;
            } else {
                d.write(&packets, 0)?;
            }
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            set(&|st| {
                st.state = GenState::Running;
                st.frames = n + 1;
                st.error = None;
            });
        }
        let due = start + Duration::from_nanos((n + 1) * 1_000_000_000 * den / num);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    Ok(())
}

// ---------- L'API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/testgen", get(read).put(write))
        .route("/api/testgen/{id}/preview.jpg", get(preview))
        .route("/api/testgen/still.jpg", axum::routing::post(still))
}

fn view(s: &crate::state::AppState) -> Value {
    let cfg = TestgenConfig::load(&s.data_dir);
    let hw = HardwareConfig::load(&s.data_dir);
    let streams = crate::streams::StreamsConfig::load(&s.data_dir);
    let gens: Vec<Value> = cfg
        .generators
        .iter()
        .map(|g| {
            let mut v = json!(g);
            v["status"] = json!(if g.enabled { s.testgen.status_of(&g.id) } else { None });
            v["flow"] = json!(flows_of(g, &hw).ok().map(|f| f.video.0.to_string()));
            v
        })
        .collect();
    json!({
        "generators": gens,
        "targets": targets(&hw, &streams),
        "mxl": crate::hardware::mxl_of(s).is_some(),
    })
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || view(&s2)).await?))
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut cfg): Json<TestgenConfig>) -> ApiResult<Json<Value>> {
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

/// L'aperçu d'un réglage pas encore enregistré (la fenêtre de réglage) : une image de la mire
/// telle qu'elle partira, au format de sa destination, au timecode et à l'heure de maintenant.
async fn still(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(g): Json<Generator>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let s2 = s.clone();
    let jpeg = blocking(move || {
        let hw = HardwareConfig::load(&s2.data_dir);
        let timezone = s2.config.load().timezone.clone();
        let forced = flows_of(&g, &hw).ok().and_then(|f| f.format);
        let v = forced
            .or_else(|| crate::hardware::parse_format(&g.format).map(|(w, h, r, i)| Video { width: w, height: h, rate: r, interlaced: i }))
            .unwrap_or_else(|| hw.idle_video());
        let painter = Painter::new(&g, &v);
        let mut frame = picture::Frame::new(v.width as usize, v.height as usize, picture::grey(0.0));
        let tc =
            strata_core::timecode::house_timecode(now_unix_ns(), &hw.clock.house, strata_core::timecode::TcRate::of_rate(v.rate), &timezone, hw.ptp.tai_offset);
        let t = jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::get(&timezone).unwrap_or(jiff::tz::TimeZone::UTC));
        let clock = format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second());
        // Pas l'image de l'éclair (on verrait du blanc) : une image dans la seconde.
        let frames = if tc.frames == 0 { 1 } else { tc.frames };
        painter.paint(&mut frame, frames, &tc.to_string(), &clock, frames as u64);
        crate::hardware::capture::jpeg(&frame.data, v.width, v.height, frame.stride(), 960)
    })
    .await?
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "image/jpeg"), (axum::http::header::CACHE_CONTROL, "no-store")], jpeg))
}

async fn preview(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let s2 = s.clone();
    let jpeg = blocking(move || {
        let cfg = TestgenConfig::load(&s2.data_dir);
        let hw = HardwareConfig::load(&s2.data_dir);
        let g = cfg.generators.iter().find(|g| g.id == id).ok_or("no such generator")?;
        let flows = flows_of(g, &hw)?;
        let mxl = crate::hardware::mxl_of(&s2).ok_or("no MXL")?;
        s2.previews.jpeg(&format!("testgen/{id}"), || crate::hardware::preview::Feed::Mxl { mxl, id: flows.video.0, reader: None })
    })
    .await?
    .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "image/jpeg"), (axum::http::header::CACHE_CONTROL, "no-store")], (*jpeg).clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen(id: &str, target: &str) -> Generator {
        Generator { id: id.into(), name: id.to_uppercase(), target: target.into(), ..Generator::default() }
    }

    #[test]
    fn checks() {
        let mut c = TestgenConfig { generators: vec![gen("a", "mxl"), gen("b", "mxl")] };
        c.check().unwrap();
        let mut c = TestgenConfig { generators: vec![gen("a", "sdi-out/x/1"), gen("b", "sdi-out/x/1")] };
        assert!(c.check().is_err(), "same destination");
        let mut c = TestgenConfig { generators: vec![Generator { pattern: "rainbow".into(), ..gen("a", "mxl") }] };
        assert!(c.check().is_err());
        let mut c = TestgenConfig { generators: vec![Generator { level: 6.0, channels: 99, ..gen("a", "mxl") }] };
        c.check().unwrap();
        assert_eq!((c.generators[0].level, c.generators[0].channels), (0.0, 16));
    }

    #[test]
    fn flows_of_destinations() {
        let hw = HardwareConfig::default();
        let f = flows_of(&gen("pgm", "mxl"), &hw).unwrap();
        assert_eq!(f.video.1, "testgen/pgm");
        assert_eq!(f.audio[0].1, "testgen/pgm/audio");
        let f = flows_of(&gen("x", "sdi-out/card/3"), &hw).unwrap();
        assert_eq!(f.video.0, strata_mxl::flow_id("sdi-out/card/3"));
        assert!(flows_of(&gen("x", "2110/nope"), &hw).is_err());
    }
}
