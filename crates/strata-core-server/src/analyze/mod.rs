//! Santé › Mires et analyse, l'analyseur : n'importe quelle source du serveur (entrée SDI, flux
//! ST 2110 reçu avec ou sans image, flux réseau reçu, et ce qui part : sorties, destinations,
//! mires) analysée par le Core pendant qu'on la regarde — scopes, son, sonie R128, calage
//! image/son, données — et écoutée dans le navigateur (tous les canaux, ou ceux en solo).
//!
//! - Une session par source, lancée à la première demande, arrêtée 15 s après la dernière.
//! - L'écoute : le flux temps réel (live.rs), image et son ensemble dans une balise vidéo.
//! - Surveillée en continu (`watch`) : la session ne s'arrête plus, son historique et son journal
//!   continuent sans personne devant (jusqu'au redémarrage du Core ou à l'arrêt).
pub mod audio;
pub mod history;
pub mod live;
pub mod ondemand;
pub mod video;

use history::{History, Level};

use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use strata_mxl::Mxl;

use crate::{
    api::{blocking, require, ApiResult},
    auth::CurrentUser,
    hardware::{Direction, Essence, Function, HardwareConfig},
    state::Shared,
};

/// Une source analysable.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub key: String,
    pub label: String,
    /// `sdi`, `2110`, `audio` (son seul), `stream`, `ndi`, `mxl`.
    pub kind: &'static str,
    /// Reçue (`in`) ou envoyée (`out`).
    pub way: &'static str,
    pub video: Option<String>,
    pub audio: Vec<String>,
    pub data: Option<String>,
}

fn group_of(f: &crate::hardware::Flow) -> &str {
    if f.group.is_empty() {
        &f.id
    } else {
        &f.group
    }
}

/// Les sources du serveur.
pub fn sources(s: &crate::state::AppState) -> Vec<Source> {
    let hw = HardwareConfig::load(&s.data_dir);
    let streams = crate::streams::StreamsConfig::load(&s.data_dir);
    let testgen = crate::testgen::TestgenConfig::load(&s.data_dir);
    let mut v = Vec::new();
    let plain = |key: String, label: String, kind: &'static str, way: &'static str, base: String| Source {
        key,
        label,
        kind,
        way,
        audio: vec![crate::streams::audio_of(&base)],
        video: Some(base),
        data: None,
    };
    for c in &hw.cards {
        for (i, k) in c.connectors.iter().enumerate() {
            let name = if k.name.is_empty() { format!("{} · SDI {}", c.name, i + 1) } else { format!("{} · SDI {} · {}", c.name, i + 1, k.name) };
            match k.function {
                Function::Input => v.push(plain(format!("sdi/{}/{}", c.id, i + 1), name, "sdi", "in", format!("sdi/{}/{}", c.id, i + 1))),
                Function::Output => v.push(plain(format!("sdi-out/{}/{}", c.id, i + 1), name, "sdi", "out", format!("sdi-out/{}/{}", c.id, i + 1))),
                Function::Unused => {}
            }
        }
    }
    // Les flux ST 2110, groupe par groupe : avec une vidéo, ou du son seul.
    let mut seen = std::collections::HashSet::new();
    for f in hw.flows.iter().filter(|f| f.enabled) {
        let (g, dir) = (group_of(f).to_string(), f.direction);
        if !seen.insert((g.clone(), dir == Direction::Input)) {
            continue;
        }
        let members: Vec<_> = hw.flows.iter().filter(|x| x.enabled && x.direction == dir && group_of(x) == g).collect();
        let video = members.iter().find(|x| x.essence == Essence::Video);
        let label = video.map(|x| x.name.clone()).unwrap_or_else(|| members.first().map(|x| x.name.clone()).unwrap_or_default());
        v.push(Source {
            key: format!("2110{}/{g}", if dir == Direction::Input { "in" } else { "out" }),
            label,
            kind: if video.is_some() { "2110" } else { "audio" },
            way: if dir == Direction::Input { "in" } else { "out" },
            video: video.map(|x| format!("2110/{}", x.id)),
            audio: members.iter().filter(|x| x.essence == Essence::Audio).map(|x| format!("2110/{}", x.id)).collect(),
            data: members.iter().find(|x| x.essence == Essence::Data).map(|x| format!("2110/{}", x.id)),
        });
    }
    for i in &streams.inputs {
        v.push(plain(format!("stream-in/{}", i.id), i.name.clone(), "stream", "in", crate::streams::input_flow(&i.id)));
    }
    for o in streams.outputs.iter().filter(|o| o.source.trim().is_empty()) {
        v.push(plain(format!("stream-out/{}", o.id), o.name.clone(), "stream", "out", crate::streams::output_flow(&o.id)));
    }
    for o in hw.ndi_outputs.iter().filter(|o| o.source.is_empty()) {
        v.push(plain(format!("ndi-out/{}", o.id), o.name.clone(), "ndi", "out", o.flow()));
    }
    for g in testgen.generators.iter().filter(|g| g.target == "mxl") {
        v.push(plain(format!("testgen/{}", g.id), g.name.clone(), "mxl", "out", format!("testgen/{}", g.id)));
    }
    // Les sources NDI du réseau, reçues par la sonde quand on les regarde.
    for name in ondemand::ndi_names() {
        let key = format!("ndi-in/{name}");
        v.push(plain(key.clone(), name, "ndi", "in", key));
    }
    // Les flux audio annoncés (AES67, Dante en AES67) : reçus par la sonde aussi.
    for h in s.sap.heard().into_iter().filter(|h| h.channels.is_some() && !h.group.is_empty()) {
        let key = format!("aes67/{}:{}", h.group, h.port);
        let label = if h.name.is_empty() { format!("{}:{}", h.group, h.port) } else { h.name.clone() };
        v.push(Source { key: key.clone(), label, kind: "audio", way: "in", video: None, audio: vec![crate::streams::audio_of(&key)], data: None });
    }
    // Les flux MXL écrits par les applis (que le Core ne connaît pas autrement).
    v.extend(app_flows(s, &v));
    // Ce qui est reçu d'abord (ce qu'on vérifie le plus souvent).
    v.sort_by_key(|s| s.way != "in");
    v
}

/// L'identifiant MXL d'un flux de source : son nom Strata, ou `uuid:<id>` (un flux d'appli).
pub fn flow_of(name: &str) -> strata_mxl::Uuid {
    name.strip_prefix("uuid:").and_then(|u| u.parse().ok()).unwrap_or_else(|| strata_mxl::flow_id(name))
}

/// Les flux MXL actifs que les applis écrivent et qu'aucune source connue ne couvre, groupés
/// comme MXL les groupe (l'étiquette de groupe : une image et ses sons).
fn app_flows(s: &crate::state::AppState, known: &[Source]) -> Vec<Source> {
    let Some(mxl) = crate::hardware::mxl_of(s) else { return Vec::new() };
    let mut seen: std::collections::HashSet<strata_mxl::Uuid> = std::collections::HashSet::new();
    for k in known {
        seen.extend(k.video.iter().chain(k.audio.iter()).chain(k.data.iter()).map(|n| flow_of(n)));
    }
    let Ok(dir) = std::fs::read_dir(mxl.domain()) else { return Vec::new() };
    // groupe → (étiquette, image, sons)
    let mut groups: std::collections::BTreeMap<String, (String, Option<String>, Vec<String>)> = Default::default();
    for e in dir.flatten() {
        let path = e.path();
        let Some(id) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".mxl-flow")).and_then(|n| n.parse::<strata_mxl::Uuid>().ok())
        else {
            continue;
        };
        if seen.contains(&id) || !mxl.is_active(id) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path.join("flow_def.json")) else { continue };
        let Ok(def) = serde_json::from_str::<Value>(&text) else { continue };
        let label = def["label"].as_str().unwrap_or("").to_string();
        let group = def["tags"]["urn:x-nmos:tag:grouphint/v1.0"][0]
            .as_str()
            .map(|g| g.split(':').next().unwrap_or(g).to_string())
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| label.clone());
        let entry = groups.entry(group.clone()).or_insert_with(|| (group.clone(), None, Vec::new()));
        match def["format"].as_str() {
            Some("urn:x-nmos:format:video") if def["media_type"] == "video/v210" => entry.1 = Some(format!("uuid:{id}")),
            Some("urn:x-nmos:format:audio") => entry.2.push(format!("uuid:{id}")),
            _ => {}
        }
    }
    groups
        .into_values()
        .filter(|(_, v, a)| v.is_some() || !a.is_empty())
        .map(|(label, video, audio)| {
            let first = video.clone().or_else(|| audio.first().cloned()).unwrap_or_default();
            Source {
                key: format!("mxl/{}", first.trim_start_matches("uuid:")),
                label,
                kind: if video.is_some() { "mxl" } else { "audio" },
                way: "app",
                video,
                audio,
                data: None,
            }
        })
        .collect()
}

/// Une source que la sonde reçoit elle-même : la recevoir (encore) tant qu'on la regarde.
pub(crate) fn keep_receiving(app: &Shared, src: &Source) {
    let Some(mxl) = crate::hardware::mxl_of(app) else { return };
    let want = if let Some(name) = src.key.strip_prefix("ndi-in/") {
        ondemand::Want::Ndi(name.to_string())
    } else if src.key.starts_with("aes67/") {
        let Some(h) = app.sap.heard().into_iter().find(|h| format!("aes67/{}:{}", h.group, h.port) == src.key) else { return };
        ondemand::Want::Aes67 { sdp: h.sdp, channels: h.channels.unwrap_or(2) }
    } else {
        return;
    };
    app.analyzer.ondemand.touch(&src.key, want, mxl, &app.data_dir);
}

// ---------- Les sessions ----------

struct Session {
    source: Source,
    stop: AtomicBool,
    seen: Mutex<Instant>,
    snap: Mutex<Value>,
    reset: AtomicBool,
    /// Les canaux de la sonie demandés (0 = le premier) ; None : 1-2 (ou 1).
    group: Mutex<Option<Vec<usize>>>,
    done: AtomicBool,
    history: Mutex<History>,
    /// Surveillée en continu : pas d'arrêt faute de regard.
    pinned: AtomicBool,
    /// Les niveaux des dernières secondes, par tranches de 20 ms datées (vumètres calés sur le son
    /// que joue le navigateur).
    frames: Mutex<VecDeque<audio::LevelFrame>>,
}

/// Les tranches de niveaux gardées (6 s).
const KEPT_FRAMES: usize = 300;

#[derive(Default)]
pub struct Analyzer {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// L'image et le son en temps réel (MP4 fragmenté pour le navigateur).
    pub monitors: live::Monitors,
    /// Les canaux en solo de chaque source (le reste : le mixage).
    pub solos: live::Solos,
    /// Les sources reçues par la sonde elle-même (NDI, AES67).
    pub ondemand: ondemand::OnDemand,
}

impl Analyzer {
    fn session(&self, src: Source, mxl: Arc<Mxl>, app: Shared) -> Arc<Session> {
        let mut map = self.sessions.lock().unwrap();
        map.retain(|_, s| !s.done.load(Ordering::Relaxed));
        if let Some(s) = map.get(&src.key).filter(|s| s.source == src) {
            *s.seen.lock().unwrap() = Instant::now();
            return s.clone();
        }
        if let Some(old) = map.remove(&src.key) {
            old.stop.store(true, Ordering::Relaxed);
        }
        let s = Arc::new(Session {
            source: src.clone(),
            stop: AtomicBool::new(false),
            seen: Mutex::new(Instant::now()),
            snap: Mutex::new(json!({ "starting": true })),
            reset: AtomicBool::new(false),
            group: Mutex::new(None),
            done: AtomicBool::new(false),
            history: Mutex::new(History::default()),
            pinned: AtomicBool::new(false),
            frames: Mutex::new(VecDeque::new()),
        });
        let s2 = s.clone();
        let _ = std::thread::Builder::new().name(format!("analyze-{}", src.key)).spawn(move || {
            run(&s2, &mxl, &app);
            s2.done.store(true, Ordering::Relaxed);
        });
        map.insert(src.key, s.clone());
        s
    }

    /// Les sources surveillées en continu.
    pub fn watched(&self) -> Vec<String> {
        let map = self.sessions.lock().unwrap();
        let mut v: Vec<String> =
            map.iter().filter(|(_, s)| s.pinned.load(Ordering::Relaxed) && !s.done.load(Ordering::Relaxed)).map(|(k, _)| k.clone()).collect();
        v.sort();
        v
    }

    pub fn stop_all(&self) {
        self.monitors.stop_all();
        self.ondemand.stop_all();
        for s in self.sessions.lock().unwrap().drain().map(|(_, s)| s) {
            s.stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Une mesure du calage : l'éclair (l'index de son de son image) et le repère du son le plus
/// proche, jusqu'à ±400 ms.
const LIP_SPAN: u64 = 19_200;

/// Au-delà, le calage est signalé dans le journal (ms).
const LIP_TOLERANCE_MS: f64 = 5.0;

/// Les repères du son d'un canal pour le calage : où le son se coupe (mire Calage : un son
/// continu coupé à l'éclair) et où il reprend après un silence (mire Synchro AV : un bip à
/// l'éclair). Le canal surtout sonore se mesure sur ses coupures, le canal surtout muet sur ses
/// bips.
#[derive(Default)]
struct Edges {
    zero_run: u64,
    zero_start: u64,
    sounding: bool,
    cuts: VecDeque<u64>,
    beeps: VecDeque<u64>,
    /// La part du temps où le canal sonne (lissée).
    tonal: f32,
    /// Un bip qui commence : son premier échantillon non nul et les 30 ms qui suivent. Son début
    /// est le premier échantillon qui atteint le quart de son niveau : un son codé (AAC, MPEG)
    /// étale un peu d'énergie avant le bip (pré-écho), qu'on ne prend pas pour son début.
    pending: Option<(u64, Vec<f32>)>,
}

/// Les échantillons regardés après le début d'un bip (30 ms).
const ONSET_SPAN: usize = 1_440;

impl Edges {
    fn push(&mut self, at: u64, x: f32) {
        if let Some((start, buf)) = self.pending.as_mut() {
            buf.push(x);
            if buf.len() >= ONSET_SPAN {
                let peak = buf.iter().fold(0f32, |m, v| m.max(v.abs()));
                let first = buf.iter().position(|v| v.abs() >= peak * 0.25).unwrap_or(0);
                self.beeps.push_back(*start + first as u64);
                self.pending = None;
            }
        }
        if x.abs() < 1e-5 {
            if self.zero_run == 0 {
                self.zero_start = at;
            }
            self.zero_run += 1;
            if self.zero_run == 24 && self.sounding {
                self.cuts.push_back(self.zero_start);
                self.sounding = false;
            }
            self.tonal *= 0.999_98;
        } else {
            if self.zero_run >= 240 && self.pending.is_none() {
                self.pending = Some((at, vec![x]));
            }
            self.zero_run = 0;
            self.sounding = true;
            self.tonal = self.tonal * 0.999_98 + 0.000_02;
        }
        while self.cuts.len() > 8 {
            self.cuts.pop_front();
        }
        while self.beeps.len() > 8 {
            self.beeps.pop_front();
        }
    }

    /// Le décalage (ms) du repère le plus proche de l'éclair `at`.
    fn offset(&self, at: u64) -> Option<f64> {
        let list = if self.tonal > 0.5 { &self.cuts } else { &self.beeps };
        list.iter().copied().filter(|o| o.abs_diff(at) <= LIP_SPAN).min_by_key(|o| o.abs_diff(at)).map(|o| (o as f64 - at as f64) / 48.0)
    }
}

/// Le stéréo de l'écoute : tous les canaux (impairs à gauche, pairs à droite), ou ceux en solo
/// (un seul : aux deux oreilles).
pub fn listen_mix(frame: &[f32], solo: &[usize]) -> (f32, f32) {
    let pick: Vec<usize> = if solo.is_empty() { (0..frame.len()).collect() } else { solo.iter().copied().filter(|c| *c < frame.len()).collect() };
    match pick.len() {
        0 => (0.0, 0.0),
        1 => (frame[pick[0]], frame[pick[0]]),
        n => {
            let (mut l, mut r) = (0.0, 0.0);
            for (i, c) in pick.iter().enumerate() {
                if i % 2 == 0 {
                    l += frame[*c];
                } else {
                    r += frame[*c];
                }
            }
            let g = 1.0 / ((n as f32 / 2.0).max(1.0)).sqrt();
            ((l * g).clamp(-1.0, 1.0), (r * g).clamp(-1.0, 1.0))
        }
    }
}

/// Les mesures d'une seconde, accumulées entre deux échantillons de l'historique.
#[derive(Default)]
struct Second {
    peak: Option<f32>,
    clip: bool,
    silent: Vec<bool>,
}

/// Le suivi IP d'un flux ST 2110 (les compteurs de la seconde d'avant).
struct IpTrack {
    id: String,
    name: String,
    lost: Option<u64>,
    unrecovered: Option<u64>,
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn run(s: &Session, mxl: &Mxl, app: &Shared) {
    let src = &s.source;
    let mut sec = Second::default();
    let mut sampled = Instant::now();
    let mut last_format: Option<String> = None;
    let started = Instant::now();
    let hw = HardwareConfig::load(&app.data_dir);
    let mut ips: Vec<IpTrack> = src
        .video
        .iter()
        .chain(src.audio.iter())
        .chain(src.data.iter())
        .filter_map(|n| n.strip_prefix("2110/"))
        .filter_map(|id| hw.flows.iter().find(|f| f.id == id))
        .map(|f| IpTrack { id: f.id.clone(), name: f.name.clone(), lost: None, unrecovered: None })
        .collect();
    let video_flow = src.video.as_deref().and_then(|n| n.strip_prefix("2110/")).map(str::to_string);
    drop(hw);
    s.history.lock().unwrap().event(now_ms(), Level::Info, "started", json!({ "source": src.label }));
    let vid = src.video.as_deref().map(flow_of);
    let aids: Vec<strata_mxl::Uuid> = src.audio.iter().map(|a| flow_of(a)).collect();
    let did = src.data.as_deref().map(flow_of);
    let mut vr: Option<strata_mxl::VideoReader> = None;
    let mut ars: Vec<Option<strata_mxl::AudioReader>> = aids.iter().map(|_| None).collect();
    let mut dr: Option<strata_mxl::DataReader> = None;
    let mut meter: Option<audio::Meter> = None;
    let mut pos: Option<u64> = None;
    let mut checked = Instant::now() - Duration::from_secs(5);
    let mut snapped = Instant::now();
    let mut scoped = Instant::now() - Duration::from_secs(1);
    let mut levels: Vec<audio::Level> = Vec::new();
    let mut scopes: Option<video::Scopes> = None;
    let mut frame = Vec::new();
    let (mut last_sig, mut still_since): (Option<video::Signature>, Option<Instant>) = (None, None);
    let (mut last_head, mut was_flash) = (None, false);
    let mut flashes: VecDeque<u64> = VecDeque::new();
    // Les éclairs vus (candidats) : un éclair ne compte que s'il revient une seconde après le
    // précédent, comme celui de la mire (une image réelle n'a pas ce rythme).
    let mut candidates: VecDeque<u64> = VecDeque::new();
    // La dernière mesure brute de chaque canal : une mesure ne compte que si elle confirme la
    // précédente (à 2 ms près) ; la mire donne deux fois la même valeur, un programme jamais.
    let mut raw: Vec<Option<f64>> = Vec::new();
    let mut edges: Vec<Edges> = Vec::new();
    let mut framer = audio::Framer::default();
    let mut per_channel: Vec<Option<f64>> = Vec::new();
    let mut lip: VecDeque<f64> = VecDeque::new();
    let mut lip_seen: Option<Instant> = None;
    let (mut tc, mut captions, mut afd, mut scte): (Option<String>, Option<Instant>, Option<u8>, Option<String>) = (None, None, None, None);
    // Les sous-titres CEA-608 (CC1) décodés, comme à l'écran.
    let mut cc = crate::captions::Decoder::default();
    let mut buf = Vec::new();
    while !s.stop.load(Ordering::Relaxed) {
        let idle = s.seen.lock().unwrap().elapsed() > Duration::from_secs(15);
        if idle && !s.pinned.load(Ordering::Relaxed) {
            break;
        }
        // Les flux, revus chaque seconde.
        if checked.elapsed() >= Duration::from_secs(1) {
            checked = Instant::now();
            keep_receiving(app, src);
            if let Some(id) = vid {
                if !mxl.is_active(id) {
                    vr = None;
                } else if vr.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(vr.take());
                    vr = mxl.video_reader(id).ok();
                }
            }
            for (i, id) in aids.iter().enumerate() {
                if !mxl.is_active(*id) {
                    ars[i] = None;
                } else if ars[i].as_ref().is_none_or(|r| mxl.stale(*id, r.stamp)) {
                    drop(ars[i].take());
                    ars[i] = mxl.audio_reader(*id).ok();
                }
            }
            if let Some(id) = did {
                if !mxl.is_active(id) {
                    dr = None;
                } else if dr.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(dr.take());
                    dr = mxl.data_reader(id).ok();
                }
            }
            let total: usize = ars.iter().flatten().map(|r| r.channels).sum();
            if total == 0 {
                meter = None;
                pos = None;
            } else if meter.as_ref().is_none_or(|m| m.channels != total) {
                meter = Some(audio::Meter::new(total, if total >= 2 { vec![0, 1] } else { vec![0] }));
            }
        }
        if let (Some(m), Some(g)) = (meter.as_mut(), s.group.lock().unwrap().clone()) {
            let g: Vec<usize> = g.into_iter().filter(|c| *c < m.channels).collect();
            if !g.is_empty() && g != m.group() {
                m.set_group(g);
            }
        }
        if s.reset.swap(false, Ordering::Relaxed) {
            if let Some(m) = meter.as_mut() {
                m.reset();
            }
            lip.clear();
            per_channel.iter_mut().for_each(|o| *o = None);
        }
        // L'image : l'éclair de la mire de calage à chaque image, les scopes 5 fois par seconde.
        if let Some(r) = vr.as_ref() {
            let v = r.video;
            let period = Duration::from_secs_f64(v.rate.1.max(1) as f64 / v.rate.0.max(1) as f64);
            let head = r.head();
            if head != last_head {
                last_head = head;
                let stride = strata_mxl::v210_stride(v.width);
                let lines = v.grain_lines() as usize;
                let (w, cx) = (v.width as usize, v.width as usize / 2);
                // L'éclair de la mire : une plage blanche au centre (le carré de la Synchro AV,
                // l'image blanche du Calage), pas un point clair : neuf points, tous au blanc.
                let white = r.with_latest(period * 3, |a, _| {
                    let at = |row: usize, x: usize| video::luma_at(&a[row * stride..(row + 1) * stride], x);
                    let (dy, dx) = (lines / 20, w / 24);
                    [lines / 2 - dy, lines / 2, lines / 2 + dy].iter().all(|&row| [cx - dx, cx, cx + dx].iter().all(|&x| at(row, x) > 800))
                });
                if let Some(flash) = white {
                    if flash && !was_flash {
                        if let Some(at) = r.last_frame_audio_index() {
                            if candidates.iter().any(|c| (at.abs_diff(*c) as i64 - 48_000).abs() <= 1_200) {
                                flashes.push_back(at);
                            }
                            candidates.push_back(at);
                            while candidates.len() > 4 {
                                candidates.pop_front();
                            }
                        }
                    }
                    was_flash = flash;
                }
            }
            if scoped.elapsed() >= Duration::from_millis(200) {
                scoped = Instant::now();
                if r.latest_into(period * 3, &mut frame) {
                    let (sc, sig) = video::scopes(&frame, strata_mxl::v210_stride(v.width), v.width as usize, v.height as usize);
                    let same = last_sig.as_ref().is_some_and(|p| video::difference(p, &sig) < 0.5);
                    if same {
                        still_since.get_or_insert(Instant::now());
                    } else {
                        still_since = None;
                    }
                    last_sig = Some(sig);
                    scopes = Some(sc);
                } else {
                    scopes = None;
                }
            }
        } else {
            scopes = None;
        }
        // Le son : tous les flux lus ensemble, du même instant (calés par leurs horodatages).
        if let Some(m) = meter.as_mut() {
            let readers: Vec<&strata_mxl::AudioReader> = ars.iter().flatten().collect();
            let written = readers.iter().filter_map(|r| r.written()).min();
            if let Some(w) = written {
                let p = *pos.get_or_insert(w.saturating_sub(4_800));
                let p = if w.saturating_sub(p) > 9_600 { w.saturating_sub(4_800) } else { p };
                let n = (w + 1).saturating_sub(p).min(2_400) as usize;
                if n >= 240 {
                    let total = m.channels;
                    let mut chunk = vec![0f32; n * total];
                    let mut ok = true;
                    let mut base = 0;
                    for r in &readers {
                        if !r.read_at(p, n, &mut buf) {
                            ok = false;
                            break;
                        }
                        for k in 0..n {
                            for c in 0..r.channels {
                                chunk[k * total + base + c] = buf[k * r.channels + c];
                            }
                        }
                        base += r.channels;
                    }
                    if ok {
                        m.push(&chunk);
                        framer.push(p, &chunk, total, &mut |f| {
                            let mut q = s.frames.lock().unwrap();
                            q.push_back(f);
                            while q.len() > KEPT_FRAMES {
                                q.pop_front();
                            }
                        });
                        // Les repères de chaque canal (calage canal par canal).
                        if edges.len() != total {
                            edges = (0..total).map(|_| Edges { tonal: 1.0, ..Edges::default() }).collect();
                            per_channel = vec![None; total];
                        }
                        for k in 0..n {
                            for (c, e) in edges.iter_mut().enumerate() {
                                e.push(p + k as u64, chunk[k * total + c]);
                            }
                        }
                    }
                    pos = Some(p + n as u64);
                }
            }
        }
        // Le calage : chaque éclair avec le repère le plus proche, canal par canal.
        while let Some(&at) = flashes.front() {
            if pos.is_some_and(|p| p < at + LIP_SPAN) {
                break;
            }
            flashes.pop_front();
            raw.resize(edges.len(), None);
            for (c, e) in edges.iter().enumerate() {
                let o = e.offset(at);
                let confirmed = match (o, raw[c]) {
                    (Some(o), Some(p)) => (o - p).abs() <= 2.0,
                    _ => false,
                };
                raw[c] = o;
                if let (Some(o), true) = (o, confirmed) {
                    per_channel[c] = Some(o);
                    if c == 0 {
                        lip.push_back(o);
                        lip_seen = Some(Instant::now());
                        while lip.len() > 30 {
                            lip.pop_front();
                        }
                    }
                }
            }
        }
        while flashes.len() > 8 {
            flashes.pop_front();
        }
        // Les données (2110-40) : timecode, sous-titres, AFD, SCTE-104.
        if let Some(d) = dr.as_mut() {
            for _ in 0..128 {
                let Some((packets, _)) = d.next_grain() else { break };
                for p in &packets {
                    match (p.did, p.sdid) {
                        (0x60, 0x60) => {
                            if let Some((h, mi, se, fr, df)) = strata_mxl::anc::atc_timecode(p) {
                                tc = Some(format!("{h:02}:{mi:02}:{se:02}{}{fr:02}", if df { ';' } else { ':' }));
                            }
                        }
                        (0x61, 0x01) | (0x61, 0x02) => {
                            captions = Some(Instant::now());
                            for (a, b) in crate::captions::field1_pairs(p.sdid, &p.udw) {
                                cc.push(a, b);
                            }
                        }
                        (0x41, 0x05) => afd = p.udw.first().map(|b| (b >> 3) & 0x0f),
                        (0x41, 0x07) => scte = Some(jiff::Timestamp::now().strftime("%H:%M:%S").to_string()),
                        _ => {}
                    }
                }
            }
        }
        if snapped.elapsed() >= Duration::from_millis(200) {
            snapped = Instant::now();
            if let Some(m) = meter.as_mut() {
                levels = m.take_levels();
            } else {
                levels.clear();
            }
            // Pour l'historique : la crête de la seconde, la saturation, les canaux muets.
            for l in &levels {
                sec.peak = Some(sec.peak.map_or(l.peak, |p| p.max(l.peak)));
                sec.clip |= l.peak > -0.1;
            }
            if sec.silent.len() != levels.len() {
                sec.silent = vec![true; levels.len()];
            }
            for (i, l) in levels.iter().enumerate() {
                sec.silent[i] &= l.peak < -60.0;
            }
            let format = vr.as_ref().map(|r| crate::streams::engine::format_name(&r.video));
            let frozen = still_since.map(|t| t.elapsed().as_secs_f32()).filter(|t| *t >= 2.0 && !scopes.as_ref().is_some_and(|s| s.black));
            let silent: Vec<bool> = levels.iter().map(|l| l.peak < -60.0).collect();
            let snap = json!({
                "format": format,
                "video": scopes,
                "frozen": frozen,
                "audio": meter.as_ref().map(|m| json!({
                    "levels": levels,
                    "loudness": m.loudness(),
                    "phase": m.phase,
                    "spectrum": m.spectrum(),
                    "gonio": m.gonio(),
                    "silent": silent,
                    "clipping": levels.iter().map(|l| l.peak > -0.1).collect::<Vec<_>>(),
                })),
                "lipsync": {
                    "offset": lip.back().filter(|_| lip_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(5))),
                    "history": lip,
                    // Plus de mire depuis 5 s : plus de valeurs (elles ne disent plus rien).
                    "channels": if lip_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) { per_channel.clone() } else { vec![None; per_channel.len()] },
                    "detected": lip_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(5)),
                },
                "data": {
                    "timecode": tc,
                    "captions": captions.is_some_and(|t| t.elapsed() < Duration::from_secs(5)),
                    "ccText": if captions.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) { cc.text() } else { Vec::new() },
                    "afd": afd,
                    "scte104": scte,
                },
            });
            *s.snap.lock().unwrap() = snap;
        }
        // L'historique et le journal, chaque seconde.
        if sampled.elapsed() >= Duration::from_secs(1) {
            sampled = Instant::now();
            let t = now_ms();
            let mut h = s.history.lock().unwrap();
            let mut state = 0u32;
            let mut values: Vec<(&'static str, Option<f32>)> = Vec::new();
            // Laisse aux lecteurs le temps de s'ouvrir avant de crier à l'absence.
            let warm = started.elapsed() >= Duration::from_secs(3);
            let format = vr.as_ref().map(|r| crate::streams::engine::format_name(&r.video));
            if let Some(f) = &format {
                if last_format.as_ref().is_some_and(|l| l != f) {
                    h.event(t, Level::Info, "format", json!({ "from": last_format, "to": f }));
                }
                last_format = Some(f.clone());
            }
            if src.video.is_some() {
                let none = scopes.is_none();
                let black = scopes.as_ref().is_some_and(|v| v.black);
                let frozen = !black && still_since.is_some_and(|t| t.elapsed() >= Duration::from_secs(2));
                let gamut = scopes.as_ref().map_or(0.0, |v| v.gamut);
                if warm {
                    h.watch(t, none, Level::Error, "noPicture", "noPictureEnd", json!({}));
                }
                h.watch(t, black, Level::Warn, "black", "blackEnd", json!({}));
                h.watch(t, frozen, Level::Warn, "frozen", "frozenEnd", json!({}));
                h.watch(t, gamut > 1.0, Level::Warn, "gamut", "gamutEnd", json!({ "pct": (gamut * 10.0).round() / 10.0 }));
                state |= if none && warm { history::NO_PICTURE } else { 0 } | if black { history::BLACK } else { 0 } | if frozen { history::FROZEN } else { 0 };
                values.push(("luma", scopes.as_ref().map(|v| v.luma)));
            }
            if !src.audio.is_empty() {
                let none = meter.is_none();
                if warm {
                    h.watch(t, none, Level::Error, "noSound", "noSoundEnd", json!({}));
                }
                let silent: Vec<usize> = sec.silent.iter().enumerate().filter(|(_, x)| **x).map(|(i, _)| i + 1).collect();
                h.watch(t, !silent.is_empty(), Level::Warn, "silence", "silenceEnd", json!({ "channels": silent }));
                h.watch(t, sec.clip, Level::Warn, "clip", "clipEnd", json!({}));
                state |= if none && warm { history::NO_SOUND } else { 0 }
                    | if !silent.is_empty() { history::SILENCE } else { 0 }
                    | if sec.clip { history::CLIP } else { 0 };
                let l = meter.as_ref().map(|m| m.loudness());
                values.push(("momentary", l.as_ref().and_then(|l| l.momentary).map(|x| x as f32)));
                values.push(("shortTerm", l.as_ref().and_then(|l| l.short_term).map(|x| x as f32)));
                values.push(("peak", sec.peak));
            }
            if src.video.is_some() && !src.audio.is_empty() {
                let fresh = lip_seen.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
                let off = lip.back().copied().filter(|_| fresh);
                // Deux mesures de suite hors tolérance (une seule : la mire qui se relance).
                let out = fresh && lip.len() >= 2 && lip.iter().rev().take(2).all(|o| o.abs() > LIP_TOLERANCE_MS);
                h.watch(t, out, Level::Warn, "lipsync", "lipsyncEnd", json!({ "ms": off.map(|o| (o * 10.0).round() / 10.0) }));
                state |= if out { history::LIP } else { 0 };
                values.push(("lip", off.map(|o| o as f32)));
            }
            if !ips.is_empty() {
                let mut lost_s = 0u64;
                let mut down: Vec<String> = Vec::new();
                for f in ips.iter_mut() {
                    let Some(io) = app.st2110.status_of(&f.id) else { continue };
                    if !matches!(io.state, crate::hardware::st2110io::IoState::Running) {
                        down.push(f.name.clone());
                    }
                    let d = f.lost.map_or(0, |p| io.lost.saturating_sub(p));
                    let u = f.unrecovered.map_or(0, |p| io.unrecovered.saturating_sub(p));
                    if u > 0 {
                        h.event(t, Level::Error, "unrecovered", json!({ "flow": f.name, "n": u }));
                    } else if d > 0 {
                        h.event(t, Level::Warn, "loss", json!({ "flow": f.name, "n": d }));
                    }
                    lost_s += d.max(u);
                    f.lost = Some(io.lost);
                    f.unrecovered = Some(io.unrecovered);
                    if Some(&f.id) == video_flow.as_ref() || (video_flow.is_none() && values.iter().all(|(k, _)| *k != "late")) {
                        values.push(("late", io.rtp_late_us.map(|x| (x / 1000.0) as f32)));
                    }
                }
                if warm {
                    h.watch(t, !down.is_empty(), Level::Error, "flowDown", "flowDownEnd", json!({ "flows": down }));
                }
                let ptp = app.clock.read().ptp.clone();
                h.watch(t, !ptp.locked, Level::Error, "ptpUnlocked", "ptpUnlockedEnd", json!({ "state": ptp.port_state }));
                state |= if lost_s > 0 { history::LOSS } else { 0 } | if !ptp.locked { history::PTP } else { 0 };
                values.push(("loss", Some(lost_s as f32)));
                values.push(("ptp", ptp.offset_ns.map(|x| x as f32)));
            }
            h.sample(t / 1000, &values, state);
            sec = Second::default();
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

// ---------- L'API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/analyze/sources", get(list))
        .route("/api/analyze/state", get(state))
        .route("/api/analyze/reset", post(reset))
        .route("/api/analyze/preview.jpg", get(preview))
        .route("/api/analyze/history", get(history_of))
        .route("/api/analyze/live.mp4", get(live_mp4))
        .route("/api/analyze/solo", post(set_solo))
        .route("/api/analyze/overview", get(overview))
        .route("/api/analyze/watch", post(watch))
        .route("/api/analyze/events/clear", post(clear_events))
}

#[derive(Deserialize)]
struct Pick {
    source: String,
    #[serde(default)]
    solo: String,
    /// Les canaux de la sonie : `1-2`, `1-6`, `3`.
    #[serde(default)]
    loud: String,
    /// La surveillance continue : `1` la met, `0` l'enlève.
    #[serde(default)]
    on: String,
    /// L'image en temps réel : sa largeur (pixels).
    w: Option<u32>,
    /// `0` : l'image sans le son (la mosaïque).
    #[serde(default)]
    audio: String,
}

/// `1-2` → [0, 1] ; `3` → [2] ; `1,3` → [0, 2].
fn channels_of(s: &str) -> Vec<usize> {
    let mut v = Vec::new();
    for part in s.split(',') {
        let mut it = part.split('-').filter_map(|x| x.trim().parse::<usize>().ok());
        match (it.next(), it.next()) {
            (Some(a), Some(b)) if a >= 1 && b >= a && b <= 64 => v.extend(a - 1..b),
            (Some(a), None) if (1..=64).contains(&a) => v.push(a - 1),
            _ => {}
        }
    }
    v
}

fn find(s: &crate::state::AppState, key: &str) -> Result<Source, (StatusCode, String)> {
    sources(s).into_iter().find(|x| x.key == key).ok_or((StatusCode::NOT_FOUND, "no such source".into()))
}

fn mxl(s: &crate::state::AppState) -> Result<Arc<Mxl>, (StatusCode, String)> {
    crate::hardware::mxl_of(s).ok_or((StatusCode::SERVICE_UNAVAILABLE, "MXL is not available".into()))
}

async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || json!({ "sources": sources(&s2), "mxl": crate::hardware::mxl_of(&s2).is_some(), "watched": s2.analyzer.watched() })).await?;
    Ok(Json(v))
}

async fn state(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let src = find(&s2, &q.source)?;
        let session = s2.analyzer.session(src.clone(), mxl(&s2)?, s2.clone());
        let g = channels_of(&q.loud);
        if !g.is_empty() {
            *session.group.lock().unwrap() = Some(g);
        }
        let mut v = session.snap.lock().unwrap().clone();
        v["alarms"] = json!(session.history.lock().unwrap().active(now_ms()));
        // La réception : celle de la sonde (NDI, AES67) ou celle d'un flux réseau (sa réserve).
        if let Some(r) = s2.analyzer.ondemand.status(&src.key) {
            v["receiver"] = json!(r);
        }
        if let Some(id) = src.key.strip_prefix("stream-in/") {
            v["stream"] = json!(s2.streams.input_status(id));
        }
        // Les niveaux des 2 dernières secondes, datés, et l'horloge du flux joué par le navigateur
        // (temps du lecteur → index MXL) : les vumètres montrent le son qu'on entend.
        {
            let q = session.frames.lock().unwrap();
            let last = q.back().map_or(0, |f| f.end);
            let r = |x: f32| (x * 10.0).round() / 10.0;
            let frames: Vec<Value> = q
                .iter()
                .filter(|f| f.end + 96_000 > last)
                .map(|f| json!({ "e": f.end, "p": f.peak.iter().map(|x| r(*x)).collect::<Vec<_>>(), "m": f.ms.iter().map(|x| (x * 1e6).round() / 1e6).collect::<Vec<_>>() }))
                .collect();
            v["frames"] = json!(frames);
        }
        v["clock"] = json!(s2.analyzer.monitors.clock_of(&src.key));
        v["solo"] = json!(s2.analyzer.solos.lock().unwrap().get(&src.key).cloned().unwrap_or_default());
        v["source"] = json!(src);
        if src.kind == "2110" || src.kind == "audio" {
            v["ip"] = ip_view(&s2, &src);
        }
        // Le timecode d'une entrée SDI : celui que la capture lit.
        if src.kind == "sdi" && src.way == "in" {
            let tc = s2.captures.list().into_iter().find(|c| format!("sdi/{}/{}", c.card, c.connector) == src.key).and_then(|c| c.timecode);
            if tc.is_some() {
                v["data"]["timecode"] = json!(tc);
            }
        }
        Ok::<_, (StatusCode, String)>(v)
    })
    .await??;
    Ok(Json(v))
}

/// Le détail IP d'une source ST 2110 : chaque flux du groupe (paquets, pertes par réseau,
/// latence de l'émetteur), et l'horloge PTP du serveur.
pub(crate) fn ip_view(s: &crate::state::AppState, src: &Source) -> Value {
    let hw = HardwareConfig::load(&s.data_dir);
    let names: Vec<&String> = src.video.iter().chain(src.audio.iter()).chain(src.data.iter()).collect();
    let flows: Vec<Value> = names
        .iter()
        .filter_map(|n| n.strip_prefix("2110/"))
        .filter_map(|id| hw.flows.iter().find(|f| f.id == id))
        .map(|f| {
            json!({
                "id": f.id,
                "name": f.name,
                "essence": f.essence,
                "red": f.red.to_string(),
                "blue": f.blue.map(|b| b.to_string()),
                "io": s.st2110.status_of(&f.id),
            })
        })
        .collect();
    json!({ "flows": flows, "ptp": s.clock.read().ptp, "redundant": hw.network.media_mode == crate::hardware::MediaMode::Redundant })
}

/// L'historique (10 min, une mesure par seconde) et le journal d'une source.
async fn history_of(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let src = find(&s2, &q.source)?;
        let session = s2.analyzer.session(src, mxl(&s2)?, s2.clone());
        let mut v = session.history.lock().unwrap().view(500);
        v["watched"] = json!(session.pinned.load(Ordering::Relaxed));
        Ok::<_, (StatusCode, String)>(v)
    })
    .await??;
    Ok(Json(v))
}

/// Surveiller une source en continu (son journal continue sans personne devant), ou plus.
async fn watch(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    let s2 = s.clone();
    let user = me.username.clone();
    blocking(move || {
        let src = find(&s2, &q.source)?;
        let on = q.on == "1";
        let session = s2.analyzer.session(src.clone(), mxl(&s2)?, s2.clone());
        session.pinned.store(on, Ordering::Relaxed);
        let level = Level::Info;
        session.history.lock().unwrap().event(now_ms(), level, if on { "watchOn" } else { "watchOff" }, json!({ "user": user }));
        tracing::info!("analyzer: {} {} by {user}", src.label, if on { "watched continuously" } else { "no longer watched" });
        Ok::<_, (StatusCode, String)>(())
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_events(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        let src = find(&s2, &q.source)?;
        s2.analyzer.session(src, mxl(&s2)?, s2.clone()).history.lock().unwrap().clear_events();
        Ok::<_, (StatusCode, String)>(())
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

/// L'image et le son de la source en temps réel : l'en-tête MP4 puis les fragments, à partir
/// de la prochaine image clé (un lecteur en retard saute jusqu'à la suivante).
async fn live_mp4(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<impl IntoResponse> {
    use tokio::sync::broadcast::error::RecvError;
    require(me.admin)?;
    let s2 = s.clone();
    let width = q.w.unwrap_or(960).clamp(160, 1920);
    let audio = q.audio != "0";
    let viewer = blocking(move || {
        let src = find(&s2, &q.source)?;
        // L'analyse tourne aussi (niveaux, alarmes) tant qu'on regarde.
        let _ = s2.analyzer.session(src.clone(), mxl(&s2)?, s2.clone());
        Ok::<_, (StatusCode, String)>(s2.analyzer.monitors.watch(src, width, audio, mxl(&s2)?, s2.analyzer.solos.clone()))
    })
    .await??;
    // L'en-tête arrive quand ffmpeg a démarré (et que la source est là).
    let mut joined = None;
    for _ in 0..80 {
        if let Some(j) = viewer.0.channel.join() {
            joined = Some(j);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let Some((init, codecs, gen, rx)) = joined else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "no picture yet".into()));
    };
    struct St {
        rx: tokio::sync::broadcast::Receiver<crate::streams::live::Frag>,
        init: Option<axum::body::Bytes>,
        gen: u64,
        synced: bool,
        _viewer: live::Viewer,
    }
    let start = St { rx, init: Some(init), gen, synced: false, _viewer: viewer };
    let body = futures_util::stream::unfold(start, |mut st| async move {
        if let Some(i) = st.init.take() {
            return Some((Ok::<_, std::io::Error>(i), st));
        }
        loop {
            match tokio::time::timeout(std::time::Duration::from_secs(5), st.rx.recv()).await {
                Ok(Ok(f)) if f.gen != st.gen => return None,
                Ok(Ok(f)) => {
                    if !st.synced && !f.key {
                        continue;
                    }
                    st.synced = true;
                    return Some((Ok(f.data), st));
                }
                Ok(Err(RecvError::Lagged(_))) => st.synced = false,
                Ok(Err(RecvError::Closed)) | Err(_) => return None,
            }
        }
    });
    Ok((
        [
            (header::CONTENT_TYPE, "video/mp4".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::HeaderName::from_static("x-codecs"), codecs),
        ],
        axum::body::Body::from_stream(body),
    ))
}

/// Les canaux en solo d'une source (`solo=1,3`, vide : le mixage) : l'écoute change aussitôt.
async fn set_solo(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    let solo: Vec<usize> = q.solo.split(',').filter_map(|x| x.trim().parse().ok()).filter(|c| (1..=64).contains(c)).collect();
    s.analyzer.solos.lock().unwrap().insert(q.source.clone(), solo);
    Ok(StatusCode::NO_CONTENT)
}

/// Toutes les sources d'un coup d'œil (la mosaïque) : format, niveaux, sonie, timecode, calage,
/// défauts en cours. Les sources sont analysées tant que la mosaïque les regarde.
async fn overview(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let mxl = mxl(&s2)?;
        let t = now_ms();
        let list: Vec<Value> = sources(&s2)
            .into_iter()
            .take(16)
            .map(|src| {
                let session = s2.analyzer.session(src.clone(), mxl.clone(), s2.clone());
                let snap = session.snap.lock().unwrap().clone();
                let mut tc = snap["data"]["timecode"].clone();
                if src.kind == "sdi" && src.way == "in" {
                    if let Some(c) = s2.captures.list().into_iter().find(|c| format!("sdi/{}/{}", c.card, c.connector) == src.key).and_then(|c| c.timecode) {
                        tc = json!(c);
                    }
                }
                let levels: Vec<Value> = snap["audio"]["levels"].as_array().map(|l| l.iter().map(|x| x["peak"].clone()).collect()).unwrap_or_default();
                json!({
                    "source": src,
                    "format": snap["format"],
                    "picture": !snap["video"].is_null(),
                    "levels": levels,
                    "integrated": snap["audio"]["loudness"]["integrated"],
                    "timecode": tc,
                    "lipsync": snap["lipsync"]["offset"],
                    "alarms": session.history.lock().unwrap().active(t),
                    "watched": session.pinned.load(Ordering::Relaxed),
                })
            })
            .collect();
        Ok::<_, (StatusCode, String)>(json!({ "sources": list }))
    })
    .await??;
    Ok(Json(v))
}

async fn reset(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || {
        let src = find(&s2, &q.source)?;
        s2.analyzer.session(src, mxl(&s2)?, s2.clone()).reset.store(true, Ordering::Relaxed);
        Ok::<_, (StatusCode, String)>(())
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

async fn preview(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Pick>) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let s2 = s.clone();
    let jpeg = blocking(move || {
        let src = find(&s2, &q.source).map_err(|e| e.1)?;
        let flow = src.video.ok_or("no picture")?;
        let mxl = crate::hardware::mxl_of(&s2).ok_or("no MXL")?;
        s2.previews.jpeg(&format!("analyze/{flow}"), || crate::hardware::preview::Feed::Mxl { mxl, id: flow_of(&flow), reader: None })
    })
    .await?
    .map_err(|e| (StatusCode::NOT_FOUND, e))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], (*jpeg).clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_lists() {
        assert_eq!(channels_of("1-2"), [0, 1]);
        assert_eq!(channels_of("3"), [2]);
        assert_eq!(channels_of("1-6"), [0, 1, 2, 3, 4, 5]);
        assert_eq!(channels_of("1,4"), [0, 3]);
        assert!(channels_of("x").is_empty() && channels_of("0").is_empty());
    }

    #[test]
    fn the_mix_follows_the_solos() {
        let f = [0.1, 0.2, 0.3, 0.4];
        let (l, r) = listen_mix(&f, &[]);
        let g = 1.0 / 2f32.sqrt();
        assert!((l - 0.4 * g).abs() < 1e-6 && (r - 0.6 * g).abs() < 1e-6);
        assert_eq!(listen_mix(&f, &[2]), (0.3, 0.3));
        let (l, r) = listen_mix(&f, &[0, 3]);
        assert!((l - 0.1).abs() < 1e-6 && (r - 0.4).abs() < 1e-6);
        assert_eq!(listen_mix(&f, &[9]), (0.0, 0.0));
    }
}
