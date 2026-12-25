//! Le moteur des flux réseau : un fil par entrée, un par sortie et un par destination, chacun avec
//! son ffmpeg, relancé quand il tombe (attente croissante, 30 s au plus).
//!
//! - **Entrée** : ffmpeg décode ; l'image arrive en v210 sur stdout, le son en float32 sur le
//!   fd 3 ; le Core les écrit en MXL. Pas de son dans la source : du silence (le flux audio
//!   existe toujours pour les applis).
//! - **Sortie** : le Core lit le flux MXL à la cadence de la sortie (l'image d'avant pour un
//!   raté, du noir après une seconde sans rien) et le passe à un ffmpeg qui encode une fois, en
//!   MPEG-TS sur stdout ; le Core recopie ce TS à chaque destination, qui a son propre ffmpeg
//!   (sans réencoder) : une destination qui tombe est relancée seule.
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mxl::{Mxl, Video};

use super::{audio_of, ffmpeg, input_flow, output_flow, scheme, Destination, InputCfg, OutputCfg, StreamsConfig};

// ---------- L'état ----------

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Starting,
    /// Ça passe.
    Running,
    /// Entrée : on attend la source (ou qu'on la pousse). Sortie : rien à envoyer.
    Waiting,
    Error,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct InputStatus {
    pub state: State,
    /// Ce que la source envoie (« Video: h264 (High), 1920x1080, 25 fps »).
    pub source: Vec<String>,
    /// Ce qui est écrit en MXL (« 1080i50 »).
    pub format: Option<String>,
    pub frames: u64,
    pub fps: f64,
    pub audio: bool,
    /// Qui décode : `nvdec`, `vaapi` (le GPU) ou `cpu`.
    pub decoder: Option<String>,
    /// Le GPU qui décode (son pci).
    pub gpu: Option<String>,
    pub restarts: u32,
    pub error: Option<String>,
    /// Depuis quand (ms) dans cet état.
    pub since: u64,
    /// La réserve anti-gigue : ce qu'elle tient (ms), les images répétées faute d'arrivée et
    /// celles sautées pour rattraper (depuis le démarrage de la réception).
    pub buffer_ms: u32,
    pub repeated: u64,
    pub dropped: u64,
    /// Flux TS : le nom du service, son fournisseur, et l'EPG (programme en cours, suivant).
    pub service: Option<String>,
    pub provider: Option<String>,
    pub epg: Option<super::epg::Epg>,
    /// Flux TS à plusieurs programmes : celui lu (son image et son son).
    pub program: Option<u32>,
    /// Son aperçu 540p est servi (à côté de son relais).
    pub proxy: bool,
    /// Une source en segments (HLS, direct YouTube) : ce que sa réserve tient d'avance (ms), et les
    /// fois où elle s'est vidée (les segments sont arrivés plus en retard qu'elle ne tient : le
    /// réseau ou le diffuseur).
    pub reserve_ms: Option<u32>,
    pub reserve_dry: u32,
    /// La réception n'est pas encore stable : la lecture vient de (re)partir, et peut encore être
    /// relancée (le format, le programme, l'EPG de la source viennent d'être connus). Vrai du
    /// départ jusqu'à quelques secondes d'images sans relance : à montrer comme « réception en
    /// cours » plutôt que l'image, qui va et vient.
    pub settling: bool,
    /// Ce que montre l'image et ce qu'on entend, en ce moment (surveillés sur l'aperçu).
    pub black: bool,
    pub frozen: bool,
    pub silent: bool,
    /// L'écart entre le son et l'image à la sortie du décodeur (ms ; positif : le son arrive
    /// en avance). Au-delà de quelques secondes, la lecture est reprise.
    pub drift_ms: Option<i64>,
    /// Une entrée SRT reçue par le Core : l'état du lien et ses mesures.
    pub srt: Option<super::srt::Stats>,
}

impl InputStatus {
    /// La réception part, ou sa lecture vient d'être relancée : pas encore stable. Une source
    /// qu'on attend (personne n'émet) ou en erreur ne l'est pas : elle a son propre état.
    pub fn unsettled(&self) -> bool {
        self.state == State::Starting || (self.state == State::Running && self.settling)
    }
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct DestStatus {
    pub id: String,
    pub state: State,
    pub kbps: f64,
    pub restarts: u32,
    pub error: Option<String>,
    pub since: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct OutputStatus {
    pub state: State,
    /// `nvenc`, `vaapi`, `x264`.
    pub encoder: Option<String>,
    /// Le GPU qui encode (son pci).
    pub gpu: Option<String>,
    /// Ce qui est envoyé (« 1080p50 »).
    pub format: Option<String>,
    /// La source arrive (sinon : du noir et du silence).
    pub live: bool,
    pub frames: u64,
    pub fps: f64,
    pub kbps: f64,
    /// Images de son manquantes (du silence à la place) depuis le départ.
    pub audio_missing: u64,
    /// Synchro d'image : images répétées, sautées.
    pub repeats: u64,
    pub drops: u64,
    /// Les mesures de fluidité de la lecture de la source (synchro d'image par cause, retard du
    /// fil sur ses échéances), refaites chaque seconde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluidity: Option<crate::hardware::fluidity::Point>,
    pub error: Option<String>,
    pub destinations: Vec<DestStatus>,
    pub since: u64,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn set_state<T>(s: &mut T, state: State, get: impl Fn(&mut T) -> (&mut State, &mut u64)) {
    let (st, since) = get(s);
    if *st != state {
        *st = state;
        *since = now_ms();
    }
}

/// Le nom d'une vidéo (« 1080i50 », « 720p59.94 »).
pub fn format_name(v: &Video) -> String {
    let r = v.rate.0 as f64 / v.rate.1.max(1) as f64 * if v.interlaced { 2.0 } else { 1.0 };
    let r = (r * 100.0).round() / 100.0;
    format!("{}{}{}", v.height, if v.interlaced { 'i' } else { 'p' }, if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") })
}

fn video_of(name: &str) -> Option<Video> {
    crate::hardware::parse_format(name).map(|(width, height, rate, interlaced)| Video { width, height, rate, interlaced })
}

// ---------- Le moteur ----------

/// Ce qui ne dépend pas d'un flux : MXL, le noir d'attente, où ranger le HLS. Le GPU est choisi
/// par chaque tâche à son départ (`gpu_tasks::lease`).
#[derive(Clone)]
pub struct Env {
    pub mxl: Arc<Mxl>,
    /// Le format du noir d'attente (cadence interne sans synchro externe, 1080i50 sinon).
    pub idle: Video,
    pub hls_dir: PathBuf,
    /// Les flux HTML5 servis par le Core.
    pub live: Arc<super::live::Hubs>,
    /// Les flux son des flux du serveur qui n'ont pas `<flux>/audio` : un flux ST 2110 reçu
    /// (`2110/<essence>`) a ses sons à part, `2110/<id de chaque essence audio>`, dans l'ordre.
    pub sounds: HashMap<String, Vec<String>>,
}

impl Env {
    /// Les flux son MXL d'une source, dans l'ordre (leurs canaux mis bout à bout).
    fn sounds_of(&self, src: &str) -> Vec<String> {
        self.sounds.get(src).cloned().or_else(|| crate::sources::app_sounds(src)).unwrap_or_else(|| vec![audio_of(src)])
    }
}

/// Retire ceux qui ne sont plus voulus tels quels (à arrêter ensuite, hors du verrou).
fn take_stale<C: Clone + PartialEq>(
    run: &mut HashMap<String, Running<(C, Video)>>,
    wanted: &[(C, Video)],
    id: impl Fn(&C) -> &String,
) -> Vec<Running<(C, Video)>> {
    let mut out = Vec::new();
    run.retain(|k, r| {
        let keep = wanted.iter().any(|w| id(&w.0) == k && *w == r.key);
        if !keep {
            out.push(std::mem::replace(r, Running { key: r.key.clone(), stop: Arc::new(AtomicBool::new(true)), thread: None }));
        }
        keep
    });
    out
}

struct Running<K> {
    key: K,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl<K> Running<K> {
    fn halt(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Default)]
pub struct Engine {
    inputs: Mutex<HashMap<String, Running<(InputCfg, Video)>>>,
    outputs: Mutex<HashMap<String, Running<(OutputCfg, Video)>>>,
    in_status: Arc<Mutex<HashMap<String, InputStatus>>>,
    out_status: Arc<Mutex<HashMap<String, OutputStatus>>>,
    /// Les flux des destinations HTML5, lus par l'API.
    pub live: Arc<super::live::Hubs>,
    /// Pourquoi rien ne tourne (ffmpeg ou MXL absent).
    problem: Mutex<Option<String>>,
    /// La version de ffmpeg, gardée ; son absence revue toutes les 30 s (installé entre-temps).
    ffmpeg: Mutex<Option<(std::time::Instant, Result<String, String>)>>,
}

impl Engine {
    /// La version de ffmpeg, ou pourquoi il manque.
    pub fn ffmpeg(&self) -> Result<String, String> {
        let mut c = self.ffmpeg.lock().unwrap_or_else(|e| e.into_inner());
        match &*c {
            Some((_, Ok(v))) => return Ok(v.clone()),
            Some((at, Err(e))) if at.elapsed() < std::time::Duration::from_secs(30) => return Err(e.clone()),
            _ => {}
        }
        let r = ffmpeg::version();
        *c = Some((std::time::Instant::now(), r.clone()));
        r
    }

    /// Tient les flux en accord avec les réglages (bloquant).
    pub fn reconcile(&self, cfg: &StreamsConfig, env: Result<Env, String>) {
        let any = cfg.inputs.iter().any(|i| i.enabled) || cfg.outputs.iter().any(|o| o.enabled);
        let problem = if !any {
            None
        } else if let Err(e) = self.ffmpeg() {
            Some(format!("ffmpeg is missing ({e}): run the installer again and choose Repair, or sudo apt install ffmpeg"))
        } else if let Err(e) = &env {
            // Ce qui bloque, et quoi faire : le dossier partagé (droits) ou la bibliothèque absente.
            Some(if e.contains("MXL domain") {
                format!("MXL cannot open its folder ({e}): run the installer again and choose Repair, then restart the Core")
            } else {
                format!("MXL does not load ({e}): run the installer again and choose Update")
            })
        } else {
            None
        };
        let env = match (env, &problem) {
            (Ok(e), None) => Some(e),
            _ => None,
        };
        *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = problem;
        // Ce qu'on veut : les entrées actives, les sorties qui ont une destination active.
        let wanted_in: Vec<(InputCfg, Video)> = match &env {
            Some(e) => cfg.inputs.iter().filter(|i| i.enabled).map(|i| (i.clone(), e.idle)).collect(),
            None => Vec::new(),
        };
        let wanted_out: Vec<(OutputCfg, Video)> = match &env {
            // Une destination sans rien à envoyer attend que son plugin la lance (Restream : « Go
            // live ») : elle ne part pas en noir d'ici là.
            Some(e) => cfg.outputs.iter().filter(|o| o.enabled && !o.url.is_empty() && !o.source.trim().is_empty()).map(|o| (o.clone(), e.idle)).collect(),
            None => Vec::new(),
        };
        // D'abord arrêtées : une entrée changée libère son port d'écoute (RTMP, SRT en écoute), une
        // sortie changée ferme sa publication, avant que la nouvelle ne parte.
        let stopped = take_stale(&mut self.inputs.lock().unwrap_or_else(|e| e.into_inner()), &wanted_in, |c| &c.id);
        let stopped_out = take_stale(&mut self.outputs.lock().unwrap_or_else(|e| e.into_inner()), &wanted_out, |c| &c.id);
        for r in stopped {
            tracing::info!("entrée réseau {} arrêtée", r.key.0.name);
            let id = r.key.0.id.clone();
            r.halt();
            // Après l'arrêt du fil : il ne peut plus remettre son état.
            self.in_status.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
        for r in stopped_out {
            tracing::info!("sortie réseau {} arrêtée", r.key.0.name);
            let id = r.key.0.id.clone();
            r.halt();
            self.out_status.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
        {
            let mut run = self.inputs.lock().unwrap_or_else(|e| e.into_inner());
            for w in wanted_in {
                if run.contains_key(&w.0.id) {
                    continue;
                }
                let env = env.clone().unwrap();
                let stop = Arc::new(AtomicBool::new(false));
                let status = self.in_status.clone();
                let (c, s) = (w.0.clone(), stop.clone());
                tracing::info!("entrée réseau {} ({})", c.name, super::redacted(&c.url));
                let thread = std::thread::Builder::new().name(format!("in-{}", c.id)).spawn(move || run_input(&c, &env, &s, &status)).ok();
                run.insert(w.0.id.clone(), Running { key: w, stop, thread });
            }
        }
        {
            let mut run = self.outputs.lock().unwrap_or_else(|e| e.into_inner());
            for w in wanted_out {
                if run.contains_key(&w.0.id) {
                    continue;
                }
                let env = env.clone().unwrap();
                let stop = Arc::new(AtomicBool::new(false));
                let status = self.out_status.clone();
                let (c, s) = (w.0.clone(), stop.clone());
                tracing::info!("sortie réseau {} ({})", c.name, super::redacted(&c.url));
                let thread = std::thread::Builder::new().name(format!("out-{}", c.id)).spawn(move || run_output(&c, &env, &s, &status)).ok();
                run.insert(w.0.id.clone(), Running { key: w, stop, thread });
            }
        }
    }

    pub fn stop_all(&self) {
        self.reconcile(&StreamsConfig::default(), Err("stopping".into()));
    }

    pub fn input_status(&self, id: &str) -> Option<InputStatus> {
        let mut s = self.in_status.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()?;
        if let Some(link) = super::srt::stats(id) {
            // Pas encore d'image et pas de lien : on attend la source, et le lien dit pourquoi.
            if s.state != State::Running && link.state != "connected" {
                s.state = State::Waiting;
                s.error = link.error.as_ref().map(|e| format!("SRT: {e}"));
                if s.error.is_none() && link.state == "listening" {
                    s.error = Some("waiting for the SRT caller".into());
                }
            }
            s.srt = Some(link);
        }
        Some(s)
    }

    /// Les mesures de fluidité des sorties en marche : (identifiant, format, mesures).
    pub fn fluidity(&self) -> Vec<(String, Option<String>, crate::hardware::fluidity::Point)> {
        let st = self.out_status.lock().unwrap_or_else(|e| e.into_inner());
        st.iter().filter_map(|(id, s)| Some((id.clone(), s.format.clone(), s.fluidity.clone()?))).collect()
    }

    pub fn output_status(&self, id: &str) -> Option<OutputStatus> {
        self.out_status.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Attend `d`, ou moins si on arrête.
fn pause(stop: &AtomicBool, d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn backoff(n: u32) -> Duration {
    Duration::from_secs((1u64 << n.min(5)).min(30))
}

// ---------- Les entrées ----------

/// Les options de ffmpeg pour une entrée : la source, l'image (v210 sur stdout), le son
/// (float32 sur le fd 3), le relais local.
/// La vidéo à écrire en MXL pour une source (« Video: h264 (High), yuv420p(tv, bt709, top first),
/// 1920x1080, 25 fps… ») : sa taille, sa cadence, entrelacée si elle l'est. None : cadence
/// inconnue (le noir d'attente reste).
pub fn source_video(desc: &str) -> Option<Video> {
    let interlaced = desc.contains("top first") || desc.contains("bottom first");
    let fps: f64 = desc.split(", ").find_map(|p| p.strip_suffix(" fps")).and_then(|x| x.trim().parse().ok())?;
    // La cadence d'images la plus proche parmi les cadences de diffusion.
    let rates = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0];
    let r = rates.iter().copied().min_by(|a, b| (a - fps).abs().total_cmp(&(b - fps).abs()))?;
    if (r - fps).abs() > 0.5 {
        return None;
    }
    let name = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x}") };
    // En entrelacé, ffmpeg donne les images par seconde (25 pour du 1080i50). MXL ne prend
    // l'entrelacé qu'en 25 et 29,97 images/s : les autres cadences sont rangées en progressif.
    let interlaced = interlaced && (r == 25.0 || r == 29.97);
    let f = if interlaced {
        format!(
            "1080i{}",
            name(if r == 23.976 {
                47.952
            } else if r == 29.97 {
                59.94
            } else {
                r * 2.0
            })
        )
    } else {
        format!("1080p{}", name(r))
    };
    let v = video_of(&f)?;
    // La taille de la source (« 1280x720 »), paire : le v210 va par paires de pixels.
    let size = desc.split([',', ' ']).find_map(|p| {
        let (w, h) = p.trim().split_once('x')?;
        let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        (w >= 16 && h >= 16 && w <= 8192 && h <= 4320).then_some((w & !1, h & !1))
    });
    Some(match size {
        Some((width, height)) => Video { width, height, ..v },
        None => v,
    })
}

/// Le décodage par le GPU : `cuda` (NVIDIA) et son numéro, ou `vaapi` et son nœud de rendu.
pub type HwDecode = (String, Option<String>);

/// Le décodage par le GPU donné à la tâche.
fn hw_decode(pick: &crate::hardware::gpu_tasks::Pick) -> HwDecode {
    match pick.api {
        "nvenc" => ("cuda".into(), pick.index.map(|i| i.to_string())),
        _ => ("vaapi".into(), pick.node.clone()),
    }
}

/// Le codec vidéo d'une source, d'après ce que ffmpeg en dit (« Video: h264 (High), … »).
fn video_codec(lines: &[String]) -> Option<String> {
    lines.iter().find_map(|l| l.split_once("Video: ").and_then(|(_, r)| r.split([' ', ',']).next()).filter(|c| !c.is_empty()).map(str::to_string))
}

/// Les options de protocole (avant l'adresse), entrée ou sortie.
pub fn proto_args(url: &str, o: &crate::streams::ProtoOpts, output: bool) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    // Une option et sa valeur (sans valeur : un drapeau, comme -re).
    let mut opt = |k: &str, v: String| {
        a.push(format!("-{k}"));
        if !v.is_empty() {
            a.push(v);
        }
    };
    let timeout_us = (if o.timeout_s == 0 { 10 } else { o.timeout_s } as u64 * 1_000_000).to_string();
    match scheme(url).unwrap_or("") {
        "srt" => {
            let mode = if o.srt_mode.is_empty() {
                // Sans hôte (`srt://:9000`) : on attend l'appelant.
                if url.trim_start_matches("srt://").starts_with(':') {
                    "listener"
                } else {
                    "caller"
                }
            } else {
                o.srt_mode.as_str()
            };
            if !url.contains("mode=") {
                opt("mode", mode.to_string());
            }
            if o.srt_latency_ms > 0 {
                opt("latency", (o.srt_latency_ms as u64 * 1000).to_string());
            }
            if !o.srt_passphrase.is_empty() {
                opt("passphrase", o.srt_passphrase.clone());
                if o.srt_key_len > 0 {
                    opt("pbkeylen", o.srt_key_len.to_string());
                }
            }
            if !o.srt_stream_id.is_empty() {
                opt("streamid", o.srt_stream_id.clone());
            }
            if output {
                opt("pkt_size", "1316".into());
            }
        }
        "rtsp" | "rtsps" if !output => {
            opt("rtsp_transport", if o.rtsp_transport.is_empty() { "tcp".into() } else { o.rtsp_transport.clone() });
            opt("timeout", timeout_us);
        }
        "rtmp" | "rtmps" if !output => {
            let listen = o.rtmp_listen || url.split("://").nth(1).is_some_and(|h| h.starts_with("0.0.0.0") || h.starts_with('@'));
            if listen {
                opt("listen", "1".into());
            } else {
                opt("rw_timeout", timeout_us);
            }
        }
        // HLS ou fichier : lu à son rythme, pas plus vite.
        "http" | "https" if !output => {
            opt("re", String::new());
            opt("rw_timeout", timeout_us);
        }
        "udp" | "rtp" => {
            if !o.local_address.is_empty() {
                opt("localaddr", o.local_address.clone());
            }
            if output {
                if o.ttl > 0 {
                    opt("ttl", o.ttl.to_string());
                }
                opt("pkt_size", "1316".into());
            } else {
                if !o.sources.is_empty() {
                    opt("sources", o.sources.replace(' ', ""));
                }
                let kb = if o.buffer_kb == 0 { 8192 } else { o.buffer_kb } as u64;
                opt("buffer_size", (kb * 1024).to_string());
                opt("fifo_size", (kb * 1024 / 188).to_string());
                opt("overrun_nonfatal", "1".into());
            }
        }
        "rist" => {
            if !o.rist_profile.is_empty() {
                opt("rist_profile", o.rist_profile.clone());
            }
            if o.rist_buffer_ms > 0 {
                opt("buffer_size", o.rist_buffer_ms.to_string());
            }
            if !o.rist_secret.is_empty() {
                opt("secret", o.rist_secret.clone());
                opt("encryption", if o.rist_encryption == 0 { 128 } else { o.rist_encryption }.to_string());
            }
            if !o.local_address.is_empty() {
                opt("localaddr", o.local_address.clone());
            }
        }
        _ => {}
    }
    a
}

/// `program` : la variante HLS reçue (son programme ffmpeg) ; None : le premier flux. `epg` : la
/// file nommée où écrire les tables EIT d'un flux TS (son EPG).
pub fn input_args(c: &InputCfg, v: &Video, audio: bool, hw: Option<&HwDecode>, program: Option<usize>, epg: Option<&std::path::Path>) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let sch = scheme(&c.url).unwrap_or("");
    a.extend(proto_args(&c.url, &c.opts, false));
    let url = if sch == "rtmp" { c.url.replacen("rtmp://@", "rtmp://0.0.0.0", 1) } else { c.url.clone() };
    // Décodé par le GPU quand il y en a un (les images reviennent en mémoire pour la suite).
    match hw {
        Some((kind, node)) if kind == "vaapi" => {
            a.extend(["-hwaccel".into(), "vaapi".into(), "-hwaccel_device".into(), node.clone().unwrap_or_else(|| "/dev/dri/renderD128".into())]);
        }
        Some((kind, device)) => {
            a.extend(["-hwaccel".into(), kind.clone()]);
            if let Some(d) = device {
                a.extend(["-hwaccel_device".into(), d.clone()]);
            }
        }
        None => {}
    }
    // Comme LiveCut : les paquets abîmés sont gardés (pas de +discardcorrupt) — une image à
    // quelques paquets perdus se décode avec une petite tache, là où une image jetée laissait les
    // suivantes sans leur référence (saccades, mosaïque jusqu'à la prochaine image clé) ; et une
    // grande file d'entrée, pour que la réception n'attende jamais le décodage.
    // Les fils du décodeur : plafonnés (Sources › plafonds), sinon 4 au plus (de quoi décoder de
    // l'UHD ; sans borne, ffmpeg en ouvre un par cœur et par filtre).
    let threads = if c.limits.threads > 0 { c.limits.threads as usize } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(4) };
    a.extend(["-threads".to_string(), threads.to_string(), "-filter_threads".to_string(), "2".to_string()]);
    a.extend(["-fflags", "+genpts", "-thread_queue_size", "4096", "-i"].map(String::from));
    a.push(url);
    // L'image : à la cadence et à la taille voulues, en v210.
    let rate = format!("{}/{}", v.rate.0, v.rate.1.max(1));
    // Image et son partent du même instant (le début de la source) : la première image est
    // répétée, ou le son précédé de silence, jusqu'à t = 0. L'image n et le son de l'image n
    // sont ainsi au même rang dans leurs sorties, quel que soit l'ordre dans lequel le décodeur
    // les rend (la vidéo sort toujours plus tard que le son).
    let vf = if v.interlaced {
        format!("fps={rate}:start_time=0,scale={}:{}:interl=-1,setfield=tff,setsar=1", v.width, v.height)
    } else {
        format!("yadif=mode=send_frame:deint=interlaced,fps={rate}:start_time=0,scale={}:{},setsar=1", v.width, v.height)
    };
    let pick = |kind: &str| match program {
        Some(p) => format!("0:p:{p}:{kind}:0"),
        None => format!("0:{kind}:0"),
    };
    a.extend(["-map".to_string(), pick("v"), "-vf".to_string()]);
    a.push(vf);
    a.extend(["-c:v", "v210", "-f", "rawvideo", "pipe:1"].map(String::from));
    if audio {
        a.extend(
            [
                "-map",
                &format!("{}?", pick("a")),
                "-ac",
                "2",
                "-ar",
                "48000",
                "-af",
                SOUND_CHAIN,
                "-c:a",
                "pcm_f32le",
                "-flush_packets",
                "1",
                "-f",
                "f32le",
                "pipe:3",
            ]
            .map(|x| x.to_string()),
        );
    }
    if let Some(f) = epg {
        a.extend(["-map", "0:d?", "-c", "copy", "-f", "data", "-y"].map(String::from));
        a.push(f.display().to_string());
    }
    if c.relay && c.relay_port != 0 {
        // L'aperçu de la source, à côté de son relais : la même image (décodée une fois, pour MXL
        // et pour lui) en 540p sans images B, chaque piste son en AAC, avec les horodatages de la
        // source (`passthrough` : rien n'est recadencé) et le même décalage fixe que le relais.
        // Une appli le recopie à côté de son enregistrement du relais : mêmes instants. Pas pour
        // un flux à plusieurs programmes ou variantes (le relais les porte tous : la première
        // image du relais n'est pas forcément celle qu'on décode).
        let proxy = c.proxy_port != 0 && program.is_none();
        a.extend(["-map", "0:v?", "-map", "0:a?", "-c", "copy"].map(String::from));
        if proxy {
            a.extend(crate::sources::relay::TS.map(String::from));
        } else {
            a.extend(["-f", "mpegts"].map(String::from));
        }
        a.push(format!("udp://127.0.0.1:{}?pkt_size=1316", c.relay_port));
        if proxy {
            const SOUND: &str = "aresample=async=1:min_hard_comp=0.1";
            a.extend(["-map", "0:v:0?", "-vf", crate::sources::relay::PROXY_VIDEO, "-fps_mode", "passthrough"].map(String::from));
            // La base de temps du flux (1/90000) pour l'encodeur : à 1/cadence (son défaut), il
            // arrondit chaque instant à la grille des images, et l'aperçu s'écarte du relais.
            a.extend(["-enc_time_base:v", "1:90000"].map(String::from));
            a.extend(["-c:v", "libx264", "-threads", "2", "-preset", "veryfast", "-tune", "zerolatency", "-profile:v", "main", "-bf", "0"].map(String::from));
            a.extend(
                ["-force_key_frames", "expr:if(isnan(prev_forced_t),1,gte(t,prev_forced_t+1))", "-b:v", "1200k", "-maxrate", "1600k", "-bufsize", "2400k"]
                    .map(String::from),
            );
            // Chaque piste son du relais, dans le même ordre ; la première est écoutée (silence).
            a.extend(["-map", "0:a?", "-filter:a", SOUND, "-filter:a:0", &format!("{SOUND},silencedetect=n=-60dB:d=2")].map(String::from));
            a.extend(["-c:a", "aac", "-b:a", "128k", "-ac", "2", "-ar", "48000", "-max_interleave_delta", "1000000"].map(String::from));
            a.extend(crate::sources::relay::TS.map(String::from));
            a.push(format!("udp://127.0.0.1:{}?pkt_size=1316", c.proxy_port));
        }
    }
    a
}

/// La réserve des images reçues par le réseau avant leur écriture dans MXL (ms) : de quoi lisser
/// la gigue du réseau et du décodeur.
const JITTER_MS: u64 = 300;
/// La réserve d'images d'une entrée ne dépasse pas cette taille (des images brutes : 5,5 Mo
/// chacune en 1080) : une source qui arrive plus vite que la lecture (un paquet de plusieurs
/// secondes d'un coup, un retard rattrapé) perd ses plus anciennes images au lieu de faire
/// grossir la mémoire sans fin.
const RESERVE_BYTES: usize = 384 << 20;
/// Les tampons d'image gardés pour être réutilisés (au-delà, rendus à la mémoire).
const SPARE_FRAMES: usize = 4;

/// Le son d'une entrée. ffmpeg remonte cette chaîne en pleine lecture dès que le son de la source
/// change (stéréo et 5.1 d'un programme à l'autre). Demander à `aresample` de partir de zéro
/// (`first_pts=0`) rejouait alors en silence toute la durée écoulée ; un son abîmé par des paquets
/// perdus suffisait aussi.
/// Chaque départ de la chaîne écrit donc son instant à la place de ses deux premiers
/// échantillons (`MARK`, les secondes, le reste en échantillons), et `Sound` range ce qui suit.
const SOUND_CHAIN: &str = "aresample=async=1000,aformat=sample_fmts=dblp:sample_rates=48000:channel_layouts=stereo,\
aeval=if(gt(n\\,1)\\,val(0)\\,if(n\\,round((t-floor(t+1e-6))*48000)\\,-1e9))|if(n\\,val(1)\\,floor(t+1e-6)):c=same";
/// Le premier échantillon d'un départ de `SOUND_CHAIN` : aucun son n'a cette valeur.
const MARK: f32 = -1e9;

/// Le son décodé (stéréo entrelacée), repéré par sa position depuis le début de la lecture : le
/// son de chaque image se retrouve à coup sûr, même arrivé en retard, coupé ou en trop.
#[derive(Default)]
struct Sound {
    q: std::collections::VecDeque<f32>,
    /// La position du premier échantillon gardé.
    start: u64,
    /// Un repère de départ dont la suite n'est pas encore arrivée.
    mark: Vec<f32>,
    /// Ce qu'un départ recouvre de ce qui est déjà là : sauté.
    skip: u64,
}

impl Sound {
    /// Plus de 10 s d'avance sur l'image (une image qui ne vient plus) : le plus ancien est jeté.
    const MAX: usize = 10 * 48_000 * 2;

    /// Le son tel que `SOUND_CHAIN` le rend, avec ses repères de départ.
    fn push(&mut self, pcm: impl Iterator<Item = f32>) {
        for x in pcm {
            if !self.mark.is_empty() || x == MARK {
                self.mark.push(x);
                if let [_, secs, rest, right] = self.mark[..] {
                    self.mark.clear();
                    // `rest` est l'instant du deuxième échantillon.
                    let at = secs as i64 * 48_000 + rest as i64 - 1;
                    self.jump(2 * at);
                    for _ in 0..4 {
                        self.put(right);
                    }
                }
            } else {
                self.put(x);
            }
        }
        self.trim();
    }

    fn put(&mut self, x: f32) {
        if self.skip > 0 {
            self.skip -= 1;
        } else {
            self.q.push_back(x);
        }
    }

    /// La suite arrive à la position `at` : du silence jusque-là, ou ce qui recouvre est sauté.
    fn jump(&mut self, at: i64) {
        let end = self.end() as i64;
        self.skip = (end - at).max(0) as u64;
        let gap = (at - end).max(0) as usize;
        if gap > Self::MAX {
            self.q.clear();
            self.start = at as u64;
        } else {
            self.q.extend(std::iter::repeat_n(0.0, gap));
        }
    }

    fn trim(&mut self) {
        if self.q.len() > Self::MAX {
            let extra = self.q.len() - Self::MAX;
            self.q.drain(..extra);
            self.start += extra as u64;
        }
    }

    /// La position qui suit le dernier échantillon arrivé.
    fn end(&self) -> u64 {
        self.start + self.q.len() as u64
    }

    /// Le son de `a..b` : ce qui précède est jeté (son image est passée) ; ce qui n'est pas là
    /// (pas encore arrivé, ou jeté) est du silence.
    fn take(&mut self, a: u64, b: u64) -> Vec<f32> {
        let len = b.saturating_sub(a) as usize;
        if self.start < a {
            let d = ((a - self.start) as usize).min(self.q.len());
            self.q.drain(..d);
            self.start += d as u64;
        }
        let mut out = Vec::with_capacity(len);
        if self.start >= a && self.start < b {
            out.resize((self.start - a) as usize, 0.0);
            let k = ((b - self.start) as usize).min(self.q.len());
            out.extend(self.q.drain(..k));
            self.start += k as u64;
        }
        out.resize(len, 0.0);
        out
    }
}

/// Le format d'une entrée vu la dernière fois (`streams-formats.json`).
fn known_format(path: &std::path::Path, id: &str) -> Option<Video> {
    let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let f = &all[id];
    let n = |k: &str| f[k].as_u64().map(|x| x as u32);
    let v = Video { width: n("width")?, height: n("height")?, rate: (n("rateNum")?, n("rateDen")?.max(1)), interlaced: f["interlaced"].as_bool()? };
    (v.width > 0 && v.height > 0 && v.rate.0 > 0).then_some(v)
}

/// Le programme lu d'un flux TS à plusieurs programmes, vu la dernière fois.
fn known_program(path: &std::path::Path, id: &str) -> Option<u32> {
    let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    all[id]["program"].as_u64().map(|p| p as u32)
}

/// Change ce qui est gardé d'une entrée (`streams-formats.json`) : une à la fois, toutes les
/// entrées partagent le fichier.
fn remember(path: &std::path::Path, id: &str, f: impl FnOnce(&mut serde_json::Value)) {
    static EDIT: Mutex<()> = Mutex::new(());
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: serde_json::Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if !all[id].is_object() {
        all[id] = serde_json::json!({});
    }
    f(&mut all[id]);
    let tmp = path.with_extension("json.new");
    if std::fs::write(&tmp, all.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Garde le programme lu (ou l'oublie).
fn remember_program(path: &std::path::Path, id: &str, program: Option<u32>) {
    remember(path, id, |x| x["program"] = serde_json::json!(program));
}

/// Garde le format d'une entrée pour son prochain départ.
fn remember_format(path: &std::path::Path, id: &str, v: &Video) {
    remember(path, id, |x| {
        for (k, n) in [("width", v.width), ("height", v.height), ("rateNum", v.rate.0), ("rateDen", v.rate.1)] {
            x[k] = serde_json::json!(n);
        }
        x["interlaced"] = serde_json::json!(v.interlaced);
    });
}

/// La source portait un EPG (des tables EIT) la dernière fois : demandé dès le départ, sans
/// attendre de le voir (ce qui relançait la lecture quelques secondes après chaque départ).
fn known_epg(path: &std::path::Path, id: &str) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .is_some_and(|all| all[id]["epg"].as_bool() == Some(true))
}

fn remember_epg(path: &std::path::Path, id: &str) {
    remember(path, id, |x| x["epg"] = serde_json::json!(true));
}

/// Les images sans relance après lesquelles une réception est dite stable : ce qui relance la
/// lecture au départ (format, programme, EPG de la source) se décide dans la première seconde.
const SETTLED: Duration = Duration::from_secs(4);

fn run_input(c: &InputCfg, env: &Env, stop: &AtomicBool, status: &Mutex<HashMap<String, InputStatus>>) {
    let set = |f: &dyn Fn(&mut InputStatus)| f(status.lock().unwrap_or_else(|e| e.into_inner()).entry(c.id.clone()).or_default());
    let key = format!("stream-in/{}", c.id);
    let _use = crate::sources::usage::this_thread(&key);
    let _busy = crate::hardware::MediaBusy::hold();
    // Écrite dans le format d'origine de la source (taille, cadence, balayage), dès qu'il est
    // connu : rien n'est mis à l'échelle ni recadencé. En attendant, le noir d'attente.
    // Le format vu la dernière fois : la lecture y démarre directement (sinon elle partirait
    // au noir d'attente puis se relancerait au format de la source, et le relais du flux
    // d'origine s'interromprait quelques secondes : les applis le croiraient arrêté).
    let formats = env.hls_dir.parent().and_then(|d| d.parent()).map(|d| d.join("streams-formats.json")).unwrap_or_default();
    // Sous ses plafonds (Sources : taille, cadence), s'il en a.
    let mut v = c.limits.apply(known_format(&formats, &c.id).unwrap_or(env.idle));
    let vid = strata_mxl::flow_id(&input_flow(&c.id));
    let aid = strata_mxl::flow_id(&audio_of(&input_flow(&c.id)));
    let (mut vw, mut aw) = loop {
        set(&|s| s.format = Some(format_name(&v)));
        match env.mxl.video_writer(vid, &c.name, &v).and_then(|w| Ok((w, env.mxl.audio_writer(aid, &c.name, 2)?))) {
            Ok((w, a)) => break (Some(w), a),
            // La mémoire partagée pleine ou pas encore là : réessayé, au format d'attente (celui
            // de la dernière fois est peut-être ce qui ne passe pas).
            Err(e) => {
                set(&|s| {
                    set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                    s.error = Some(e.clone());
                });
                pause(stop, Duration::from_secs(10));
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                v = c.limits.apply(env.idle);
            }
        }
    };
    // Le relais du flux d'origine : servi en TCP à chaque appli qui le veut ; ffmpeg en envoie la
    // copie sur un port interne (`relayed`, l'entrée vue par ffmpeg).
    let fanout = if c.relay && c.relay_port != 0 {
        match super::fanout::Fanout::start(c.relay_port, &c.name) {
            Ok(f) => Some(f),
            Err(e) => {
                tracing::warn!("entrée réseau {} : pas de relais du flux d'origine ({e})", c.name);
                None
            }
        }
    } else {
        None
    };
    // Son aperçu, servi de même (seulement avec le relais : il se recopie à côté de lui).
    let proxy_fanout = match (&fanout, c.proxy_port) {
        (Some(_), p) if p != 0 => {
            super::fanout::Fanout::start(p, &c.name).map_err(|e| tracing::warn!("entrée réseau {} : pas de relais d'aperçu ({e})", c.name)).ok()
        }
        _ => None,
    };
    let relayed = {
        let mut x = c.clone();
        match &fanout {
            Some(f) => x.relay_port = f.internal,
            None => x.relay = false,
        }
        x.proxy_port = proxy_fanout.as_ref().map_or(0, |f| f.internal);
        x
    };
    let c = &relayed;
    // Une entrée SRT reçue par le Core : ffmpeg la lit sur son port local (la connexion tient
    // quand ffmpeg repart).
    let via_core = super::srt::local_url(&c.id).map(|url| {
        let mut x = c.clone();
        x.url = url;
        x.opts = super::ProtoOpts { buffer_kb: c.opts.buffer_kb, timeout_s: c.opts.timeout_s, ..Default::default() };
        x
    });
    let c = via_core.as_ref().unwrap_or(c);
    // Le son demandé à ffmpeg : seulement suspendu pour une source qui n'en a pas (elle le
    // dit) ; repris dès que la source en montre un. Jamais coupé pour de bon.
    let mut audio = true;
    // Flux TS à plusieurs programmes : celui dont on lit l'image et le son (le premier qui a
    // une image), gardé pour les prochains départs.
    let mut ts_program = known_program(&formats, &c.id);
    // La surveillance : son absent alors que la source en a, son et image écartés dans le
    // décodeur. Une reprise de la lecture au plus par période (doublée à chaque fois, remise à
    // zéro quand tout va bien).
    let mut heal_every = Duration::from_secs(30);
    let mut healed: Option<Instant> = None;
    // Le décodage : par un GPU choisi à chaque départ (son rôle, sa charge), ou imposé (Sources ›
    // plafonds). Un GPU qui ne décode pas ce flux : le processeur pour cette entrée.
    let mut gpu_ok = c.limits.decode != "cpu";
    // L'EPG (flux TS) : demandé à ffmpeg dès qu'il a vu des tables EIT dans la source.
    // Vu la dernière fois : demandé d'emblée (pas de relance pour lui après le départ).
    let mut want_epg = known_epg(&formats, &c.id);
    // La dernière relance pour un saut d'horodatage : pas plus d'une toutes les 20 s.
    let mut resynced: Option<Instant> = None;
    // La dernière relance pour refaire la réserve d'une source en segments.
    let mut rereserved: Option<Instant> = None;
    let epg: Arc<Mutex<Option<super::epg::Epg>>> = Arc::new(Mutex::new(None));
    let hls = matches!(scheme(&c.url), Some("http" | "https")) && c.url.contains(".m3u8");
    let page = super::web::is_page(&c.url);
    let data_dir = env.hls_dir.parent().and_then(|d| d.parent()).map(|d| d.to_path_buf()).unwrap_or_default();
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) {
        set(&|s| {
            if s.state != State::Error {
                set_state(s, State::Starting, |s| (&mut s.state, &mut s.since));
            }
            s.settling = true;
        });
        let lease = if gpu_ok { crate::hardware::gpu_tasks::lease(crate::hardware::gpu_tasks::Work::Decode, None, None, "input", &c.name) } else { None };
        let hw = lease.as_ref().map(|l| hw_decode(&l.pick));
        let gpu = lease.as_ref().map(|l| l.pick.pci.clone());
        let decoder = match hw.as_ref().map(|h| h.0.as_str()) {
            Some("cuda") => "nvdec",
            Some(k) => k,
            None => "cpu",
        }
        .to_string();
        set(&|s| {
            s.decoder = Some(decoder.clone());
            s.gpu = gpu.clone();
            s.format = Some(format_name(&v));
        });
        // Un flux HLS à plusieurs variantes : celle choisie, sinon celle au plus haut débit
        // (le playlist relu à chaque départ : la source peut n'être apparue qu'après).
        let program = if hls {
            match super::hls::variants(&c.url) {
                Ok(list) => super::hls::pick(&list, &c.opts.hls_variant),
                Err(e) => {
                    tracing::info!("entrée réseau {} : impossible de lire la playlist HLS ({e}) : première variante", c.name);
                    None
                }
            }
        } else {
            ts_program.map(|p| p as usize)
        };
        let with_proxy = c.proxy_port != 0 && program.is_none();
        set(&|s| {
            s.program = ts_program;
            s.proxy = with_proxy;
        });
        let stride = strata_mxl::v210_stride(v.width);
        let frame_bytes = stride * v.height as usize;
        let epg_fifo = if want_epg { env.hls_dir.parent().and_then(|d| super::epg::fifo(d, &c.id)) } else { None };
        let epg_stop = Arc::new(AtomicBool::new(false));
        let epg_thread = epg_fifo.clone().map(|f| {
            let (e, st) = (epg.clone(), epg_stop.clone());
            std::thread::spawn(move || super::epg::follow(&f, e, st))
        });
        // Un direct YouTube : la page lue par yt-dlp à chaque départ (l'adresse du flux expire).
        let mut args = input_args(c, &v, audio, hw.as_ref(), program, epg_fifo.as_deref());
        let mut piped: Option<std::process::Child> = None;
        // Une source en segments : téléchargée à part, en avance (voir `reserve`). Ce qu'il faut
        // à ffmpeg avant `-i`, et l'adresse du playlist.
        let mut fetch: Option<(Vec<String>, String)> = hls.then(|| (Vec::new(), c.url.clone()));
        if page {
            let y = super::StreamsConfig::load(&data_dir).youtube;
            match super::web::resolve(&data_dir, &c.url, &y, stop) {
                Ok(src) if src != super::web::Source::Piped && super::web::input(&src).1.contains(".m3u8") => fetch = Some(super::web::input(&src)),
                Ok(src) => {
                    let (pre, url) = super::web::input(&src);
                    let mut cc = c.clone();
                    cc.url = url;
                    args = input_args(&cc, &v, audio, hw.as_ref(), program, epg_fifo.as_deref());
                    // Les en-têtes de la page (ou le format du tube) juste avant `-i`.
                    if let Some(i) = args.iter().position(|a| a == "-i") {
                        args.splice(i..i, pre);
                    }
                    if src == super::web::Source::Piped {
                        // yt-dlp livre par paquets (un segment entier d'un coup) : le décodeur lit
                        // à la cadence de la source, pas d'un trait à chaque paquet puis rien.
                        if let Some(i) = args.iter().position(|a| a == "-i") {
                            args.insert(i, "-re".into());
                        }
                        match super::web::pipe_command(&data_dir, &c.url, &y).spawn() {
                            Ok(ch) => piped = Some(ch),
                            Err(e) => {
                                set(&|s| {
                                    set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                                    s.error = Some(format!("cannot start yt-dlp: {e}"));
                                });
                                epg_stop.store(true, Ordering::Relaxed);
                                if let Some(t) = epg_thread {
                                    let _ = t.join();
                                }
                                pause(stop, Duration::from_secs(30));
                                continue;
                            }
                        }
                    }
                }
                Err(why) => {
                    let bot = why == super::web::BOT || why == super::web::BOT_COOKIES;
                    set(&|s| {
                        set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                        s.error = Some(why.clone());
                    });
                    epg_stop.store(true, Ordering::Relaxed);
                    if let Some(t) = epg_thread {
                        let _ = t.join();
                    }
                    // YouTube qui bloque ce serveur : pas de nouvel essai avant 5 min (il bloquerait plus longtemps).
                    pause(stop, Duration::from_secs(if bot { 300 } else { 30 }));
                    continue;
                }
            }
        }
        // Le téléchargement : il recopie la variante choisie en MPEG-TS, que le décodeur lit sur
        // son entrée à son rythme (un seul programme pour lui : il en sort aussi l'aperçu).
        let fetched = fetch.is_some();
        let fetch_error: Arc<Mutex<String>> = Arc::default();
        if let Some((pre, url)) = fetch {
            match ffmpeg::fetcher(&super::reserve::fetch_args(&pre, &url, c.opts.timeout_s, program)) {
                Ok(mut ch) => {
                    if let Some(err) = ch.stderr.take() {
                        let said = fetch_error.clone();
                        std::thread::spawn(move || {
                            crate::lines::each(err, |line| {
                                if !line.trim().is_empty() {
                                    *said.lock().unwrap_or_else(|e| e.into_inner()) = line.to_string();
                                }
                            });
                        });
                    }
                    piped = Some(ch);
                    let mut cc = c.clone();
                    cc.url = "pipe:0".into();
                    args = input_args(&cc, &v, audio, hw.as_ref(), None, epg_fifo.as_deref());
                    if let Some(i) = args.iter().position(|a| a == "-i") {
                        args.splice(i..i, ["-re", "-f", "mpegts"].map(String::from));
                    }
                    set(&|s| s.proxy = c.proxy_port != 0);
                }
                Err(e) => {
                    set(&|s| {
                        set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                        s.error = Some(e.clone());
                    });
                    epg_stop.store(true, Ordering::Relaxed);
                    if let Some(t) = epg_thread {
                        let _ = t.join();
                    }
                    pause(stop, Duration::from_secs(10));
                    continue;
                }
            }
        }
        let mut p = match ffmpeg::spawn(&args, piped.is_some(), true, if audio { ffmpeg::Fd3::Read } else { ffmpeg::Fd3::None }) {
            Ok(p) => p,
            Err(e) => {
                if let Some(mut ch) = piped.take() {
                    let _ = ch.kill();
                    let _ = ch.wait();
                }
                set(&|s| {
                    set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                    s.error = Some(e.clone());
                });
                epg_stop.store(true, Ordering::Relaxed);
                if let Some(t) = epg_thread {
                    let _ = t.join();
                }
                pause(stop, Duration::from_secs(10));
                continue;
            }
        };
        let _ffmpeg_use = crate::sources::usage::process(&key, p.child.id());
        if let Some(l) = &lease {
            l.pid(p.child.id());
        }
        // Vers l'entrée de ffmpeg : le téléchargement par sa réserve ; yt-dlp (image et son
        // joints par lui) recopié tel quel.
        let mut reserve: Option<Arc<super::reserve::Reserve>> = None;
        let pipe_threads: Vec<std::thread::JoinHandle<()>> = match (piped.as_mut().and_then(|ch| ch.stdout.take()), p.child.stdin.take()) {
            (Some(from), Some(to)) if fetched => {
                let (r, threads) = super::reserve::run(from, to);
                reserve = Some(r);
                threads.into()
            }
            (Some(mut from), Some(mut to)) => vec![std::thread::spawn(move || {
                let _ = std::io::copy(&mut from, &mut to);
            })],
            _ => Vec::new(),
        };
        // Les disettes de la réserve vues, et quand : deux en deux minutes, et la lecture est
        // reprise de plus loin derrière le direct (sa réserve refaite), au plus toutes les 5 min.
        let mut dry_said = 0u32;
        let mut dry_at: Option<Instant> = None;
        // Le son : mis de côté tel qu'il vient (une source TS le livre par paquets de plusieurs
        // centaines de ms, et le décodeur le rend avant l'image), puis écrit en MXL avec l'image
        // de même rang : l'image n et le son de l'image n partent ensemble, calés à l'échantillon.
        let heard = Arc::new(AtomicBool::new(false));
        let queue: Arc<Mutex<Sound>> = Arc::default();
        let audio_thread = p.fd3.take().map(|mut f| {
            let (heard, queue) = (heard.clone(), queue.clone());
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 16384];
                let mut carry: Vec<u8> = Vec::with_capacity(8);
                loop {
                    match f.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            heard.store(true, Ordering::Relaxed);
                            carry.extend_from_slice(&buf[..n]);
                            let whole = carry.len() - carry.len() % 4;
                            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                            q.push(carry[..whole].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
                            carry.drain(..whole);
                        }
                    }
                }
            })
        });
        // L'image : lue par un fil, pour pouvoir arrêter ou constater un silence.
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(2);
        // Les tampons rendus après écriture dans MXL : réutilisés (pas 5 Mo alloués par image).
        let (back_tx, back_rx) = mpsc::channel::<Vec<u8>>();
        let spare = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let spare_r = spare.clone();
        // Un tampon rendu : gardé pour la prochaine image s'il en manque, sinon libéré.
        let recycle = |f: Vec<u8>| {
            if spare.load(Ordering::Relaxed) < SPARE_FRAMES && back_tx.send(f).is_ok() {
                spare.fetch_add(1, Ordering::Relaxed);
            }
        };
        let mut out = p.child.stdout.take();
        let reader = std::thread::spawn(move || {
            let Some(out) = out.as_mut() else { return };
            loop {
                let reused = back_rx.try_recv().ok();
                if reused.is_some() {
                    spare_r.fetch_sub(1, Ordering::Relaxed);
                }
                let mut frame = reused.filter(|f| f.len() == frame_bytes).unwrap_or_else(|| vec![0u8; frame_bytes]);
                if out.read_exact(&mut frame).is_err() || tx.send(frame).is_err() {
                    break;
                }
            }
        });
        let mut reformat = false;
        let mut restart = false;
        // La première image de ce départ : la réception est dite stable `SETTLED` plus tard.
        let mut first_frame: Option<Instant> = None;
        let (mut frames, mut window, mut window_start) = (0u64, 0u64, Instant::now());
        let mut last_frame = Instant::now();
        let mut acc = 0u64;
        // La mémoire anti-gigue : les images décodées arrivent par à-coups (le réseau, le
        // décodeur) ; elles attendent ici et partent vers MXL une par période, à cadence fixe.
        let period = Duration::from_secs_f64(v.rate.1.max(1) as f64 / v.rate.0.max(1) as f64);
        let fps = (v.rate.0 as f64 / v.rate.1.max(1) as f64).max(1.0);
        // La profondeur visée : 300 ms au départ, agrandie à chaque disette (une source qui
        // arrive par paquets d'une seconde a besoin d'une seconde de réserve), jusqu'à 2 s.
        let mut target = ((JITTER_MS as f64 / 1000.0) * fps).ceil().max(3.0) as usize;
        let max_target = (2.0 * fps).ceil() as usize;
        // Le plus bas de la réserve sur les dernières secondes : une image n'est sautée que si
        // la réserve reste trop pleine (la source va plus vite que nous, la latence a grossi),
        // jamais pour un paquet arrivé d'un coup (la réserve redescend toute seule).
        let (mut win_min, mut win_start, mut low) = (usize::MAX, Instant::now(), 0usize);
        let mut jb: std::collections::VecDeque<Vec<u8>> = std::collections::VecDeque::new();
        // Sa taille au plus (en images), jamais sous la profondeur visée.
        let cap = (RESERVE_BYTES / frame_bytes.max(1)).clamp(max_target, max_target * 3);
        let mut primed = false;
        // Le rang de la prochaine image sortie de la réserve (écrite ou sautée) : l'image de rang
        // k prend le son de son instant, `sound_at(k)..sound_at(k + 1)`, toujours, quoi qu'il
        // arrive au son (en retard, coupé, en trop) : rien ne peut les décaler.
        let mut rank = 0u64;
        // Les images rendues par le décodeur, et la surveillance du son : la dernière position
        // du son vue, depuis quand elle n'avance plus, depuis quand le son et l'image s'écartent.
        let mut received = 0u64;
        let begun = Instant::now();
        let (mut sound_end, mut sound_still, mut apart): (u64, Option<Instant>, Option<Instant>) = (0, None, None);
        let sound_at = |k: u64| 2 * (k as u128 * 48_000 * v.rate.1.max(1) as u128 / v.rate.0.max(1) as u128) as u64;
        let mut last_written: Option<Vec<u8>> = None;
        let mut starving = 0u32;
        // Les images retenues d'affilée parce que leur son n'était pas encore là ; et si l'on attend
        // encore le son (pas après une seconde d'attente vaine : un son coupé n'arrête pas l'image).
        let mut held_for_sound = 0u32;
        let mut wait_sound = true;
        let (mut repeated, mut dropped) = (0u64, 0u64);
        // Au démarrage, le décodeur rend d'un coup ce qu'il a lu pendant son analyse de la
        // source : ce trop-plein est jeté d'un seul geste et ne compte pas comme un rattrapage.
        let mut warm_until: Option<Instant> = None;
        let mut next = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            // Ce qui arrive du décodeur jusqu'à la prochaine échéance.
            let wait = if primed { next.saturating_duration_since(Instant::now()) } else { Duration::from_millis(500) };
            match rx.recv_timeout(wait.min(Duration::from_millis(500))) {
                Ok(frame) => {
                    jb.push_back(frame);
                    received += 1;
                    last_frame = Instant::now();
                    while let Ok(f) = rx.try_recv() {
                        jb.push_back(f);
                        received += 1;
                    }
                    // Pleine : les plus anciennes partent (leur son avec elles : il est avant le rang).
                    while jb.len() > cap {
                        if let Some(f) = jb.pop_front() {
                            recycle(f);
                            dropped += 1;
                            rank += 1;
                        }
                    }
                    if !primed && jb.len() >= target {
                        primed = true;
                        next = Instant::now();
                        warm_until.get_or_insert(Instant::now() + Duration::from_secs(10));
                    }
                    if !primed || Instant::now() < next {
                        continue;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if primed && Instant::now() >= next {
                next += period;
                // Très en retard (la machine a calé) : on repart de maintenant.
                if Instant::now().saturating_duration_since(next) > Duration::from_secs(1) {
                    next = Instant::now() + period;
                }
                // Le son de cette image : 48 000 × durée, au fil des fractions.
                acc += 48_000 * v.rate.1.max(1) as u64;
                let n = (acc / v.rate.0.max(1) as u64) as usize;
                acc %= v.rate.0.max(1) as u64;
                // Trop d'avance accumulée (la source a envoyé plus vite) : une image sautée (son
                // son avec elle : il est avant le rang suivant), pour revenir à la profondeur
                // voulue sans laisser la latence grossir.
                let warming = warm_until.is_some_and(|t| Instant::now() < t);
                win_min = win_min.min(jb.len());
                if win_start.elapsed() >= Duration::from_secs(4) {
                    low = win_min;
                    win_min = usize::MAX;
                    win_start = Instant::now();
                }
                if warming && jb.len() > target * 2 {
                    let extra = jb.len() - target;
                    for f in jb.drain(..extra) {
                        recycle(f);
                    }
                    rank += extra as u64;
                } else if low > target * 2 || jb.len() > max_target * 3 {
                    // Une image (et son son) de trop, pas plus d'une par mesure : invisible.
                    low = 0;
                    if let Some(f) = jb.pop_front() {
                        recycle(f);
                        dropped += 1;
                        rank += 1;
                    }
                }
                // Le son de la prochaine image pas encore arrivé (une source qui livre son et image
                // par morceaux séparés : YouTube, HLS) : l'image d'avant repart, et l'image attend
                // son son, une seconde au plus. Plutôt qu'un silence glissé à sa place et son son
                // jeté à son arrivée (une micro-coupure).
                let sound_late =
                    audio && heard.load(Ordering::Relaxed) && !jb.is_empty() && queue.lock().unwrap_or_else(|e| e.into_inner()).end() < sound_at(rank + 1);
                if !sound_late {
                    wait_sound = true;
                }
                if sound_late && wait_sound && last_written.is_some() && (held_for_sound as f64) < fps {
                    held_for_sound += 1;
                } else {
                    // Le son est arrivé pendant l'attente : la réserve garde ce qu'il a fallu, pour
                    // ne pas figer l'image encore et encore sur une source qui le livre tard.
                    if held_for_sound > 0 && !sound_late {
                        target = target.max(jb.len()).min(max_target);
                    }
                    // Une seconde sans son : il est coupé ; l'image repart, avec du silence, jusqu'à
                    // ce qu'il revienne.
                    if held_for_sound > 0 && sound_late {
                        wait_sound = false;
                    }
                    held_for_sound = 0;
                }
                let fresh = if held_for_sound > 0 {
                    repeated += 1;
                    false
                } else {
                    match jb.pop_front() {
                        Some(f) => {
                            starving = 0;
                            rank += 1;
                            if let Some(old) = last_written.replace(f) {
                                recycle(old);
                            }
                            true
                        }
                        None => {
                            // Plus rien en réserve : l'image d'avant repart (la cadence tient), et
                            // après une seconde sans image on attend de nouveau la réserve.
                            if starving == 0 && primed {
                                target = (target * 3 / 2).min(max_target);
                            }
                            starving += 1;
                            repeated += 1;
                            if starving as f64 > fps {
                                primed = false;
                            }
                            false
                        }
                    }
                };
                // Le son de l'image écrite : celui de son rang (ce qui en manque : du silence ; s'il
                // arrive plus tard, il est jeté). Une image répétée (rien n'est arrivé) part avec
                // du silence, sans prendre le son de l'image suivante.
                let mut pcm: Vec<f32> =
                    if fresh { queue.lock().unwrap_or_else(|e| e.into_inner()).take(sound_at(rank - 1), sound_at(rank)) } else { Vec::new() };
                pcm.resize(n * 2, 0.0);
                let Some(vw) = vw.as_mut() else { continue };
                if let Some(f) = last_written.as_ref() {
                    let _ = vw.write_v210(f, stride);
                }
                let _ = match vw.last_frame_audio_index() {
                    Some(at) => aw.write_at(at, &pcm),
                    None => aw.write_interleaved(&pcm),
                };
                if fresh {
                    frames += 1;
                    window += 1;
                    if frames == 1 {
                        failures = 0;
                        first_frame = Some(Instant::now());
                    }
                }
            }
            // Plus rien depuis 10 s (source figée) : on relance.
            if frames > 0 && last_frame.elapsed() > Duration::from_secs(10) {
                set(&|s| s.error = Some("no picture for 10 s".into()));
                break;
            }
            if window_start.elapsed() >= Duration::from_secs(1) {
                let measured = window as f64 / window_start.elapsed().as_secs_f64();
                let log = p.log.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // La source est connue : un autre format que ce qui s'écrit fait relancer ffmpeg
                // à son format d'origine.
                if !reformat {
                    let video = if hls && !fetched {
                        log.streams.iter().filter(|d| d.starts_with("Video:")).nth(program.unwrap_or(0)).map(String::as_str)
                    } else {
                        log.video_of(ts_program)
                    };
                    if let Some(want) = video.and_then(source_video).map(|w| c.limits.apply(w)) {
                        if want != v {
                            tracing::info!("entrée réseau {} : la source est en {}, écrite telle quelle", c.name, format_name(&want));
                            v = want;
                            reformat = true;
                            break;
                        }
                    }
                }
                // Flux TS à plusieurs programmes : l'image et le son pris dans le même (le premier
                // qui a une image), gardé pour les prochains départs ; un programme qui n'existe
                // plus est oublié.
                if !hls {
                    let programs = log.programs();
                    let pick = match ts_program {
                        None if programs.len() > 1 => programs.first().copied(),
                        Some(p) if !log.tracks.is_empty() && !programs.contains(&p) => programs.first().copied(),
                        _ => ts_program,
                    };
                    if pick != ts_program {
                        tracing::info!(
                            "entrée réseau {} : plusieurs programmes, programme {} lu (son image et son son)",
                            c.name,
                            pick.map_or("-".into(), |p| p.to_string())
                        );
                        ts_program = pick;
                        remember_program(&formats, &c.id, pick);
                        restart = true;
                        break;
                    }
                }
                // Le son suspendu alors que la source en a un : repris. Une source sans son est
                // aussi regardée de nouveau de temps en temps (un son ajouté en cours de route).
                let look_again = frames > 0 && begun.elapsed() > Duration::from_secs(60) && healed.is_none_or(|t| t.elapsed() >= heal_every);
                if !audio && (log.has_audio(ts_program) || look_again) {
                    tracing::info!("entrée réseau {} : recherche du son de la source", c.name);
                    if look_again {
                        if healed.is_some() {
                            heal_every = (heal_every * 2).min(Duration::from_secs(600));
                        }
                        healed = Some(Instant::now());
                    }
                    audio = true;
                    restart = true;
                    break;
                }
                // La surveillance du son (une source qui a du son) : plus rien du décodeur depuis
                // 10 s alors que l'image vient, ou son et image écartés de plus de 4 s depuis
                // 20 s : la lecture est reprise (son et image repartent ensemble).
                if audio && frames > 0 && log.has_audio(ts_program) && last_frame.elapsed() < Duration::from_secs(2) {
                    let end = queue.lock().unwrap_or_else(|e| e.into_inner()).end();
                    if end != sound_end {
                        sound_end = end;
                        sound_still = None;
                    } else {
                        sound_still.get_or_insert_with(Instant::now);
                    }
                    let drift = (end as i64 - sound_at(received) as i64) * 1000 / 96_000;
                    set(&|s| s.drift_ms = heard.load(Ordering::Relaxed).then_some(drift));
                    if drift.abs() > 4_000 && heard.load(Ordering::Relaxed) {
                        apart.get_or_insert_with(Instant::now);
                    } else {
                        apart = None;
                    }
                    let mute = sound_still.is_some_and(|t| t.elapsed() >= Duration::from_secs(10));
                    let split = apart.is_some_and(|t| t.elapsed() >= Duration::from_secs(20));
                    if !mute && !split && healed.is_none_or(|t| t.elapsed() > heal_every * 2) {
                        heal_every = Duration::from_secs(30);
                    }
                    if (mute || split) && healed.is_none_or(|t| t.elapsed() >= heal_every) {
                        if mute {
                            tracing::warn!("entrée réseau {} : pas de son du décodeur depuis 10 s alors que la source en a : relue", c.name);
                        } else {
                            tracing::warn!("entrée réseau {} : son et image à {:.1} s d'écart dans le décodeur : relue", c.name, drift as f64 / 1000.0);
                        }
                        if healed.is_some() {
                            heal_every = (heal_every * 2).min(Duration::from_secs(600));
                        }
                        healed = Some(Instant::now());
                        restart = true;
                        break;
                    }
                }
                // Son GPU ne décode plus (son rôle a changé) : la lecture repart sur un autre.
                if lease.as_ref().is_some_and(|l| l.stale()) {
                    tracing::info!("entrée réseau {} : son GPU ne décode plus, relue", c.name);
                    restart = true;
                    break;
                }
                if let Some(l) = &lease {
                    l.detail(video_codec(&log.streams).as_deref(), Some(&format_name(&v)), None);
                }
                if log.epg && !want_epg {
                    tracing::info!("entrée réseau {} : EPG (EIT) trouvé, lu aussi", c.name);
                    want_epg = true;
                    remember_epg(&formats, &c.id);
                    restart = true;
                    break;
                }
                // Un saut d'horodatage dans la source (coupure puis reprise, encodeur relancé) :
                // ffmpeg le recoud autrement pour l'image et pour le son, et le son se décale
                // (jusqu'à plusieurs secondes, pour de bon). On relance la lecture : elle repart
                // calée. Une coupure d'une ou deux secondes plutôt qu'un décalage permanent.
                if log.discontinuities > 0 && frames > 0 && resynced.is_none_or(|t| t.elapsed() >= Duration::from_secs(20)) {
                    tracing::warn!("entrée réseau {} : saut d'horodatage dans la source, relue pour garder son et image ensemble", c.name);
                    resynced = Some(Instant::now());
                    restart = true;
                    break;
                }
                let has_audio = audio && heard.load(Ordering::Relaxed);
                let guide = epg.lock().unwrap_or_else(|e| e.into_inner()).clone();
                // La réserve vidée : dit au journal (une fois par disette), c'est le signe d'un
                // réseau ou d'un diffuseur qui livre ses segments en retard.
                let (held, dry) = reserve.as_ref().map_or((None, 0), |r| (r.held_ms(), r.dry()));
                if dry > dry_said {
                    dry_said = dry;
                    tracing::warn!(
                        "entrée réseau {} : les segments de la source arrivent plus tard que sa réserve ne tient (le réseau, ou le diffuseur) : l'image attend",
                        c.name
                    );
                    let again = dry_at.replace(Instant::now()).is_some_and(|t| t.elapsed() < Duration::from_secs(120));
                    if again && rereserved.is_none_or(|t| t.elapsed() >= Duration::from_secs(300)) {
                        tracing::warn!("entrée réseau {} : sa réserve se vide sans cesse : relue plus loin derrière le direct", c.name);
                        rereserved = Some(Instant::now());
                        restart = true;
                        break;
                    }
                }
                set(&|s| {
                    // Téléchargée à part : le nom de service est alors celui de notre recopie.
                    s.service = if fetched { None } else { log.service.clone() };
                    s.provider = if fetched { None } else { log.provider.clone() };
                    s.reserve_ms = held;
                    s.reserve_dry = dry;
                    (s.black, s.frozen, s.silent) = (log.black, log.frozen, log.silent);
                    s.epg = guide.clone();
                    s.frames = frames;
                    s.fps = (measured * 10.0).round() / 10.0;
                    s.source = log.streams.clone();
                    s.audio = has_audio;
                    s.buffer_ms = (jb.len() as f64 * 1000.0 / fps) as u32;
                    s.repeated = repeated;
                    s.dropped = dropped;
                    s.settling = !first_frame.is_some_and(|t| t.elapsed() >= SETTLED);
                    if frames > 0 && last_frame.elapsed() < Duration::from_secs(2) {
                        set_state(s, State::Running, |s| (&mut s.state, &mut s.since));
                        s.error = None;
                    } else if frames == 0 {
                        // On attend la source (un émetteur SRT/RTMP qui se connecte).
                        set_state(s, State::Waiting, |s| (&mut s.state, &mut s.since));
                    }
                });
                window = 0;
                window_start = Instant::now();
            }
        }
        p.stop();
        if let Some(mut ch) = piped.take() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
        for t in pipe_threads {
            let _ = t.join();
        }
        let _ = reader.join();
        if let Some(t) = audio_thread {
            let _ = t.join();
        }
        epg_stop.store(true, Ordering::Relaxed);
        if let Some(t) = epg_thread {
            let _ = t.join();
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if restart {
            continue;
        }
        // Le format de la source vient d'être connu : le flux MXL est recréé à ce format.
        if reformat {
            remember_format(&formats, &c.id, &v);
            // L'ancien écrivain lâché d'abord : MXL recrée alors le flux au nouveau format.
            drop(vw.take());
            match env.mxl.video_writer(vid, &c.name, &v) {
                Ok(w) => vw = Some(w),
                // Dit dans l'état (sinon l'entrée resterait « en attente », sans image ni erreur),
                // puis repris en noir d'attente.
                Err(e) => {
                    tracing::warn!("entrée réseau {} : {e}", c.name);
                    set(&|s| {
                        set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                        s.error = Some(format!("MXL refuses the format of this source ({e})"));
                    });
                    v = env.idle;
                    vw = env.mxl.video_writer(vid, &c.name, &v).ok();
                    pause(stop, Duration::from_secs(2));
                }
            }
            continue;
        }
        let log = p.log.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let errors = log.errors.join(" ");
        // Une source sans son : relancée sans sortie audio (du silence à la place).
        // Le GPU ne décode pas ce flux (pilote, codec) : décodé par le processeur.
        if hw.is_some() && (errors.contains("Hardware device setup failed") || errors.contains("Device creation failed") || errors.contains("hwaccel")) {
            tracing::info!("entrée réseau {} : décodage GPU indisponible, décodage sur le processeur", c.name);
            gpu_ok = false;
            if let Some(l) = &lease {
                l.fallback();
            }
            continue;
        }
        // Le programme TS retenu n'est plus dans la source (elle a changé) : rien ne correspond, et
        // la lecture échouerait à chaque départ. Oublié : elle repart sur le premier programme, son
        // son compris.
        if !hls
            && ts_program.is_some()
            && (errors.contains("matches no streams") || errors.contains("Error opening output") || errors.contains("Invalid argument"))
        {
            tracing::info!("entrée réseau {} : programme {} absent de la source, le premier est lu", c.name, ts_program.unwrap_or(0));
            ts_program = None;
            remember_program(&formats, &c.id, None);
            audio = true;
            continue;
        }
        // Pas de son dans la source (ou pas encore vu) : la lecture repart sans, et le reprend
        // dès que la source en montre un (voir plus haut).
        if audio && (errors.contains("does not contain any stream") || errors.contains("matches no streams")) {
            tracing::info!("entrée réseau {} : pas de son dans la source pour l'instant", c.name);
            audio = false;
            continue;
        }
        failures += 1;
        // Une source téléchargée à part : c'est le téléchargement qui dit pourquoi.
        let fetch_said = fetch_error.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let why = if fetch_said.is_empty() { log.last_error().unwrap_or_else(|| "the source stopped".into()) } else { fetch_said };
        set(&|s| {
            set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
            s.error = Some(why.clone());
            s.restarts += 1;
        });
        pause(stop, backoff(failures));
    }
}

// ---------- Les sorties ----------

/// L'encodeur d'une sortie et son GPU : celui demandé (`nvenc`, `vaapi` : un GPU de cette
/// interface), ou en `auto` le GPU choisi (son rôle, sa charge), sinon x264. Le GPU est visé par
/// `device` : le numéro NVIDIA, ou le nœud de rendu VA-API.
fn encoder_of(c: &OutputCfg, cpu: bool) -> (String, Option<String>, Option<crate::hardware::gpu_tasks::Lease>) {
    use crate::hardware::gpu_tasks::{lease, Work};
    let api = match c.encoder.as_str() {
        _ if cpu => return ("x264".into(), None, None),
        "auto" => None,
        "nvenc" => Some("nvenc"),
        "vaapi" => Some("vaapi"),
        _ => return ("x264".into(), None, None),
    };
    match lease(Work::Encode, Some("h264"), api, "output", &c.name) {
        Some(l) => {
            let device = if l.pick.api == "nvenc" { l.pick.index.map(|i| i.to_string()) } else { l.pick.node.clone() };
            (l.pick.api.to_string(), device, Some(l))
        }
        // Imposé sans GPU pour lui : essayé tel quel (l'erreur dira pourquoi).
        None if api == Some("nvenc") => ("nvenc".into(), None, None),
        None if api == Some("vaapi") => ("vaapi".into(), Some("/dev/dri/renderD128".into()), None),
        None => ("x264".into(), None, None),
    }
}

/// Les options de l'encodeur : v210 sur stdin et float32 sur le fd 3 (à la cadence `feed`), un
/// MPEG-TS sur stdout (`target` : ce qui part).
/// Les fils d'un encodeur : le GPU fait le travail (2 suffisent pour l'alimenter) ; x264 en prend
/// jusqu'à 6, de quoi tenir du 1080p50, sans dépasser la moitié de la machine.
pub fn encode_threads(encoder: &str) -> usize {
    if encoder == "nvenc" || encoder == "vaapi" {
        return 2;
    }
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (cores / 2).clamp(2, 6)
}

/// `node` : le GPU visé (VA-API : son nœud de rendu ; NVENC : son numéro).
pub fn encoder_args(c: &OutputCfg, feed: &Video, target: &Video, encoder: &str, node: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    if encoder == "vaapi" {
        a.extend(["-vaapi_device".into(), node.unwrap_or("/dev/dri/renderD128").to_string()]);
    }
    // L'image telle que MXL la garde (v210, 10 bits) : ffmpeg la lit sans que le Core la convertisse.
    a.extend(["-f", "v210", "-video_size"].map(String::from));
    a.push(format!("{}x{}", feed.width, feed.height));
    a.push("-framerate".into());
    a.push(format!("{}/{}", feed.rate.0, feed.rate.1.max(1)));
    // Les formats sont donnés : ffmpeg ouvre ses deux entrées sans les analyser (sinon il lit
    // l'image un moment avant de lire le son, et du son se perd au démarrage).
    a.extend(["-probesize", "32", "-analyzeduration", "0", "-thread_queue_size", "64", "-i", "pipe:0"].map(String::from));
    a.extend(
        [
            "-f",
            "f32le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-probesize",
            "32",
            "-analyzeduration",
            "0",
            "-thread_queue_size",
            "512",
            "-i",
            "pipe:3",
            "-map",
            "0:v",
            "-map",
            "1:a",
        ]
        .map(String::from),
    );
    let rate = format!("{}/{}", target.rate.0, target.rate.1.max(1));
    // Le v210 lu (10 bits) passe tout de suite en 8 bits 4:2:2 : le désentrelacement et la mise à
    // l'échelle travaillent en 8 bits, comme l'encodeur (H.264 8 bits).
    let mut vf = vec!["format=yuv422p".to_string()];
    if feed.interlaced {
        vf.push("setfield=tff".to_string());
        vf.push("bwdif=mode=send_field".to_string());
    }
    vf.push(format!("fps={rate}"));
    if (feed.width, feed.height) != (target.width, target.height) {
        vf.push(format!("scale={}:{}", target.width, target.height));
    }
    let gop = (2 * target.rate.0 / target.rate.1.max(1)).max(1).to_string();
    let (v, buf) = (format!("{}k", c.video_kbps), format!("{}k", c.video_kbps * 2));
    match encoder {
        "nvenc" => {
            vf.push("format=yuv420p".into());
            a.extend(["-vf".into(), vf.join(",")]);
            a.extend(["-c:v", "h264_nvenc"].map(String::from));
            if let Some(n) = node {
                a.extend(["-gpu".into(), n.to_string()]);
            }
            a.extend(["-preset", "p4", "-tune", "ll", "-rc", "cbr", "-profile:v", "high"].map(String::from));
        }
        "vaapi" => {
            vf.push("format=nv12".into());
            vf.push("hwupload".into());
            a.extend(["-vf".into(), vf.join(",")]);
            a.extend(["-c:v", "h264_vaapi", "-rc_mode", "CBR", "-profile:v", "high"].map(String::from));
        }
        _ => {
            vf.push("format=yuv420p".into());
            a.extend(["-vf".into(), vf.join(",")]);
            a.extend(["-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-profile:v", "high", "-sc_threshold", "0"].map(String::from));
        }
    }
    // Des fils bornés : sans cela chaque ffmpeg en ouvre autant que la machine a de cœurs (pour
    // l'encodeur et pour chaque filtre), et vingt ffmpeg se marchent dessus.
    a.extend(["-threads".into(), encode_threads(encoder).to_string(), "-filter_threads".into(), "2".into()]);
    a.extend(["-b:v".into(), v.clone(), "-maxrate".into(), v, "-bufsize".into(), buf, "-g".into(), gop.clone(), "-keyint_min".into(), gop]);
    // Les en-têtes avant chaque image clé : une destination peut prendre le flux en route.
    a.extend(["-bsf:v", "dump_extra=freq=keyframe"].map(String::from));
    a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{}k", c.audio_kbps), "-ar".into(), "48000".into(), "-ac".into(), "2".into()]);
    a.extend(["-f", "mpegts", "-muxdelay", "0", "-flush_packets", "1", "pipe:1"].map(String::from));
    a
}

/// L'adresse d'une destination, la clé RTMP comprise (les autres réglages passent en options).
pub fn destination_url(d: &Destination) -> String {
    let key = d.key.trim();
    match scheme(&d.url) {
        Some("rtmp" | "rtmps") if !key.is_empty() => format!("{}/{}", d.url.trim_end_matches('/'), key),
        _ => d.url.clone(),
    }
}

/// Les options d'une destination : le TS de l'encodeur sur stdin, recopié sans réencoder.
pub fn destination_args(d: &Destination, hls_dir: &Path) -> Vec<String> {
    let mut a: Vec<String> =
        ["-f", "mpegts", "-analyzeduration", "2000000", "-probesize", "2000000", "-i", "pipe:0", "-map", "0", "-c", "copy"].map(String::from).to_vec();
    match (d.url.as_str(), scheme(&d.url)) {
        ("hls", _) => {
            a.extend(
                [
                    "-f",
                    "hls",
                    "-hls_time",
                    "{hls_time}",
                    "-hls_list_size",
                    "{hls_list}",
                    "-hls_flags",
                    "delete_segments+independent_segments+omit_endlist",
                    "-hls_segment_filename",
                ]
                .map(String::from),
            );
            let t = if d.opts.hls_segment_s == 0 { 2 } else { d.opts.hls_segment_s }.to_string();
            let l = if d.opts.hls_list_size == 0 { 6 } else { d.opts.hls_list_size }.to_string();
            for x in a.iter_mut() {
                if x == "{hls_time}" {
                    *x = t.clone();
                } else if x == "{hls_list}" {
                    *x = l.clone();
                }
            }
            a.push(hls_dir.join("seg%05d.ts").display().to_string());
            a.push(hls_dir.join("index.m3u8").display().to_string());
            return a;
        }
        ("html5", _) => {
            // L'image telle quelle ; le son refait en AAC propre au MP4 (celui du TS, même passé
            // par aac_adtstoasc, est refusé par les navigateurs).
            let n = a.len();
            a.truncate(n - 2);
            a.extend(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2"].map(String::from));
            a.extend(super::live::ffmpeg_args());
            return a;
        }
        (_, Some("rtmp" | "rtmps")) => a.extend(["-f", "flv", "-flvflags", "no_duration_filesize"].map(String::from)),
        (_, Some("rtp")) => a.extend(["-f", "rtp_mpegts"].map(String::from)),
        _ => a.extend(["-f", "mpegts"].map(String::from)),
    }
    // SRT : la clé de la destination sert d'identifiant de flux, si aucun n'est réglé.
    let mut opts = d.opts.clone();
    if scheme(&d.url) == Some("srt") && opts.srt_stream_id.is_empty() {
        opts.srt_stream_id = d.key.trim().to_string();
    }
    a.extend(proto_args(&d.url, &opts, true));
    a.push(destination_url(d));
    a
}

/// La source d'une sortie : son flux vidéo et son flux audio.
fn source_of(c: &OutputCfg) -> String {
    if c.source.trim().is_empty() {
        output_flow(&c.id)
    } else {
        c.source.trim().to_string()
    }
}

/// Ce qui part, d'après la source (ou le format maison quand elle n'est pas là) : entrelacé
/// désentrelacé à la cadence des trames, sauf format demandé.
fn target_of(c: &OutputCfg, feed: &Video) -> Video {
    match video_of(&c.format) {
        Some(v) => v,
        None if feed.interlaced => Video { rate: (feed.rate.0 * 2, feed.rate.1), interlaced: false, ..*feed },
        None => *feed,
    }
}

/// Une image noire v210.
fn black_v210(v: &Video) -> Vec<u8> {
    let stride = strata_mxl::v210_stride(v.width);
    let uyvy: Vec<u8> = (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect();
    let mut line = vec![0u8; stride];
    strata_mxl::uyvy_to_v210(&uyvy, &mut line, v.width as usize);
    line.repeat(v.height as usize)
}

/// Ce qui fait qu'un encodeur donne le même flux : la source, la forme et les débits demandés, le
/// choix d'encodeur. Les sorties qui s'accordent là-dessus (le même programme vers plusieurs
/// plateformes) partagent un encodeur : chacune n'a plus que son envoi.
type HubKey = (String, String, u32, u32, String);

fn hub_key(c: &OutputCfg) -> HubKey {
    (source_of(c), c.format.clone(), c.video_kbps, c.audio_kbps, c.encoder.clone())
}

/// Le canal d'une sortie : le TS de l'encodeur, par morceaux.
type TsSender = mpsc::SyncSender<Arc<Vec<u8>>>;

/// Ce qu'un encodeur partagé dit de lui (repris dans l'état de chacune de ses sorties).
#[derive(Clone, Default)]
struct HubInfo {
    encoder: Option<String>,
    gpu: Option<String>,
    format: Option<String>,
    live: bool,
    frames: u64,
    fps: f64,
    kbps: f64,
    audio_missing: u64,
    repeats: u64,
    drops: u64,
    fluidity: Option<crate::hardware::fluidity::Point>,
    error: Option<String>,
}

/// Un encodeur et les sorties qui prennent son flux.
struct Hub {
    key: HubKey,
    /// (id de la sortie, son canal) : le TS de l'encodeur est recopié à chacune.
    subs: Mutex<Vec<(String, TsSender)>>,
    info: Mutex<HubInfo>,
    /// Plus aucune sortie : l'encodeur s'arrête.
    stop: AtomicBool,
    /// Faux une fois son fil terminé (une sortie qui le tenait encore en reprend un autre).
    alive: AtomicBool,
}

static HUBS: Mutex<Vec<Arc<Hub>>> = Mutex::new(Vec::new());

/// L'encodeur de cette sortie (lancé si aucune sortie pareille ne tourne), la sortie inscrite.
fn join_hub(c: &OutputCfg, env: &Env, tx: TsSender) -> Arc<Hub> {
    let key = hub_key(c);
    let mut hubs = HUBS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = hubs.iter().find(|h| h.key == key && h.alive.load(Ordering::Relaxed)) {
        h.subs.lock().unwrap_or_else(|e| e.into_inner()).push((c.id.clone(), tx));
        tracing::info!(
            "sortie réseau {} : partage l'encodeur de {}",
            c.name,
            h.subs.lock().unwrap_or_else(|e| e.into_inner()).first().map(|s| s.0.clone()).unwrap_or_default()
        );
        return h.clone();
    }
    let hub = Arc::new(Hub {
        key,
        subs: Mutex::new(vec![(c.id.clone(), tx)]),
        info: Mutex::new(HubInfo::default()),
        stop: AtomicBool::new(false),
        alive: AtomicBool::new(true),
    });
    hubs.push(hub.clone());
    let (h, c, env) = (hub.clone(), c.clone(), env.clone());
    if std::thread::Builder::new().name(format!("enc-{}", c.id)).spawn(move || run_hub(&h, &c, &env)).is_err() {
        hub.alive.store(false, Ordering::Relaxed);
        hubs.retain(|x| !Arc::ptr_eq(x, &hub));
    }
    hub
}

/// Une sortie : son envoi, branché sur l'encodeur de son flux (partagé avec les sorties pareilles).
fn run_output(c: &OutputCfg, env: &Env, stop: &AtomicBool, status: &Mutex<HashMap<String, OutputStatus>>) {
    let set = |f: &dyn Fn(&mut OutputStatus)| f(status.lock().unwrap_or_else(|e| e.into_inner()).entry(c.id.clone()).or_default());
    let hls_dir = env.hls_dir.join(&c.id);
    if c.url == "hls" {
        let _ = std::fs::create_dir_all(&hls_dir);
    }
    let d = c.target();
    while !stop.load(Ordering::Relaxed) {
        let (tx, rx) = mpsc::sync_channel::<Arc<Vec<u8>>>(512);
        let hub = join_hub(c, env, tx);
        let dstop = Arc::new(AtomicBool::new(false));
        let dstatus: Arc<Mutex<Vec<DestStatus>>> = Arc::new(Mutex::new(vec![DestStatus { id: "d1".into(), ..Default::default() }]));
        let live = (d.url == "html5").then(|| env.live.channel(&c.id));
        let thread = {
            let (d, dstop, dstatus, dir) = (d.clone(), dstop.clone(), dstatus.clone(), hls_dir.clone());
            std::thread::Builder::new().name(format!("dest-{}", c.id)).spawn(move || run_destination(&d, &dir, live, rx, &dstop, &dstatus, 0)).ok()
        };
        // L'état de la sortie : celui de son encodeur et celui de son envoi.
        while !stop.load(Ordering::Relaxed) && hub.alive.load(Ordering::Relaxed) {
            let i = hub.info.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let ds = dstatus.lock().unwrap_or_else(|e| e.into_inner()).clone();
            set(&|s| {
                s.encoder = i.encoder.clone();
                s.gpu = i.gpu.clone();
                s.format = i.format.clone();
                s.frames = i.frames;
                s.fps = i.fps;
                s.kbps = i.kbps;
                s.live = i.live;
                s.audio_missing = i.audio_missing;
                (s.repeats, s.drops) = (i.repeats, i.drops);
                s.fluidity = i.fluidity.clone();
                s.destinations = ds.clone();
                match &i.error {
                    Some(e) => {
                        set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                        s.error = Some(e.clone());
                    }
                    None => {
                        let any = ds.iter().any(|d| d.state == State::Running);
                        set_state(s, if any { State::Running } else { State::Starting }, |s| (&mut s.state, &mut s.since));
                        s.error = None;
                    }
                }
            });
            pause(stop, Duration::from_millis(250));
        }
        // Désinscrite : l'encodeur s'arrête de lui-même s'il n'a plus personne.
        hub.subs.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| s.0 != c.id);
        dstop.store(true, Ordering::Relaxed);
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}

/// L'encodeur d'un flux, tant qu'une sortie le prend.
fn run_hub(hub: &Arc<Hub>, c: &OutputCfg, env: &Env) {
    let _busy = crate::hardware::MediaBusy::hold();
    let set = |f: &dyn Fn(&mut HubInfo)| f(&mut hub.info.lock().unwrap_or_else(|e| e.into_inner()));
    let src = source_of(c);
    // Par `sources::flow_of` : un flux d'appli (`uuid:<id>`) est lu par son identifiant.
    let vid = crate::sources::flow_of(&src);
    let aids: Vec<strata_mxl::Uuid> = env.sounds_of(&src).iter().map(|a| crate::sources::flow_of(a)).collect();
    // Le GPU a refusé (en `auto`) : x264 pour la vie de cet encodeur.
    let mut cpu = false;
    let mut failures = 0u32;
    loop {
        // Plus aucune sortie : retiré sous le verrou des encodeurs (une sortie qui arrive au même
        // moment s'inscrit avant, ou en lance un autre).
        {
            let mut hubs = HUBS.lock().unwrap_or_else(|e| e.into_inner());
            if hub.subs.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                hub.alive.store(false, Ordering::Relaxed);
                hubs.retain(|x| !Arc::ptr_eq(x, hub));
                return;
            }
        }
        hub.stop.store(false, Ordering::Relaxed);
        // La forme de ce qu'on donne à l'encodeur : celle de la source si elle est là.
        let reader = if env.mxl.is_active(vid) { env.mxl.video_reader(vid).ok() } else { None };
        let feed = match &reader {
            Some(r) => r.video,
            None => video_of(&c.format).unwrap_or(env.idle),
        };
        let target = target_of(c, &feed);
        // Le GPU, choisi à chaque départ de l'encodeur.
        let (encoder, node, lease) = encoder_of(c, cpu);
        let gpu = lease.as_ref().map(|l| l.pick.pci.clone());
        set(&|s| {
            s.encoder = Some(encoder.clone());
            s.gpu = gpu.clone();
            s.format = Some(format_name(&target));
        });
        let started = Instant::now();
        let r = feed_encoder(c, env, &feed, &target, (&encoder, node.as_deref(), lease.as_ref()), reader, vid, &aids, hub, &set);
        if hub.stop.load(Ordering::Relaxed) {
            continue;
        }
        match r {
            // La source a changé de forme : on reprend aussitôt.
            Ok(()) => failures = 0,
            Err(e) => {
                // Le GPU n'encode pas (pilote, session refusée) : x264 en `auto`.
                if c.encoder == "auto" && encoder != "x264" && started.elapsed() < Duration::from_secs(5) {
                    tracing::warn!("sortie réseau {} : {encoder} en échec ({e}), x264", c.name);
                    if let Some(l) = &lease {
                        l.fallback();
                    }
                    cpu = true;
                    continue;
                }
                failures += 1;
                set(&|s| s.error = Some(e.clone()));
                pause(&hub.stop, backoff(failures));
            }
        }
    }
}

/// Change ce qu'un encodeur dit de lui.
type OutSetter<'a> = &'a dyn Fn(&dyn Fn(&mut HubInfo));

#[allow(clippy::too_many_arguments)]
fn feed_encoder(
    c: &OutputCfg,
    env: &Env,
    feed: &Video,
    target: &Video,
    (encoder, node, lease): (&str, Option<&str>, Option<&crate::hardware::gpu_tasks::Lease>),
    mut reader: Option<strata_mxl::VideoReader>,
    vid: strata_mxl::Uuid,
    aids: &[strata_mxl::Uuid],
    hub: &Arc<Hub>,
    set: OutSetter,
) -> Result<(), String> {
    let stop = &hub.stop;
    let mut p = ffmpeg::spawn(&encoder_args(c, feed, target, encoder, node), true, true, ffmpeg::Fd3::Write)?;
    if let Some(l) = lease {
        l.pid(p.child.id());
        l.detail(Some("h264"), Some(&format_name(target)), Some(c.video_kbps));
    }
    let stdin = p.child.stdin.take().ok_or("no encoder input")?;
    let audio_out = p.fd3.take().ok_or("no encoder audio input")?;
    let stdout = p.child.stdout.take().ok_or("no encoder output")?;
    // Le TS de l'encodeur, recopié à chaque sortie inscrite ; une sortie en retard perd ses
    // paquets, pas les autres.
    let subs = hub.clone();
    let fanout = std::thread::spawn(move || {
        let mut out = stdout;
        let mut buf = vec![0u8; 188 * 64];
        loop {
            match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = Arc::new(buf[..n].to_vec());
                    for s in subs.subs.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                        let _ = s.1.try_send(chunk.clone());
                    }
                }
            }
        }
    });
    // L'image et le son, écrits par deux fils : ffmpeg lit ses deux entrées à son rythme.
    let (vtx, vrx) = mpsc::sync_channel::<Arc<Vec<u8>>>(3);
    // Le son : de quoi tenir le démarrage (ffmpeg lit l'image d'abord, le son ensuite).
    let (atx, arx) = mpsc::sync_channel::<Vec<u8>>(256);
    let vwriter = std::thread::spawn(move || {
        let mut w = stdin;
        while let Ok(f) = vrx.recv() {
            if w.write_all(&f).is_err() {
                break;
            }
        }
    });
    let awriter = std::thread::spawn(move || {
        let mut w = audio_out;
        while let Ok(b) = arx.recv() {
            if w.write_all(&b).is_err() {
                break;
            }
        }
    });
    let period = Duration::from_secs_f64(feed.rate.1.max(1) as f64 / feed.rate.0.max(1) as f64);
    let black = Arc::new(black_v210(feed));
    let mut pool: Vec<Arc<Vec<u8>>> = (0..4).map(|_| Arc::new(Vec::new())).collect();
    let mut last: Arc<Vec<u8>> = black.clone();
    let mut last_live = Instant::now() - Duration::from_secs(10);
    // Un lecteur par flux son (None : son écrivain n'est pas là), et ses canaux vus en dernier (2
    // avant : un son absent garde sa place, les canaux des suivants ne glissent pas).
    let mut areaders: Vec<Option<strata_mxl::AudioReader>> = aids.iter().map(|_| None).collect();
    let mut widths: Vec<usize> = vec![2; aids.len()];
    let mut parts: Vec<Option<Vec<f32>>> = vec![None; aids.len()];
    let (mut acc, mut frames, mut missing) = (0u64, 0u64, 0u64);
    // Le son suit l'image : le prochain échantillon à envoyer, recalé sur l'instant de chaque
    // nouvelle image (là où l'appli a posé son son) ; sans image nouvelle, il continue.
    let mut audio_at: Option<u64> = None;
    let mut sync = strata_mxl::FrameSync::new();
    let mut rec = crate::hardware::fluidity::Recorder::default();
    let mut next = Instant::now();
    let mut tick = Instant::now();
    let mut checked = Instant::now() - Duration::from_secs(1);
    let mut result = Ok(());
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // La source : prise quand elle apparaît ; une autre forme fait relancer l'encodeur. Revue
        // deux fois par seconde (chaque vérification ouvre et verrouille un fichier), pas à
        // chaque image.
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            // Plus aucune sortie ne prend ce flux.
            if hub.subs.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                stop.store(true, Ordering::Relaxed);
                break;
            }
            // Son GPU n'encode plus (son rôle a changé) : l'encodeur repart sur un autre.
            if lease.is_some_and(|l| l.stale()) {
                tracing::info!("sortie réseau {} : son GPU n'encode plus, relancée", c.name);
                break;
            }
            if env.mxl.is_active(vid) {
                if reader.as_ref().is_none_or(|r| env.mxl.stale(vid, r.stamp)) {
                    drop(reader.take());
                    reader = env.mxl.video_reader(vid).ok();
                }
                if reader.as_ref().is_some_and(|r| r.video != *feed) {
                    break;
                }
                // Le flux recréé à un autre format (une entrée qui a reconnu sa source) : on suit.
                if env.mxl.video_of(vid).is_some_and(|v| v != *feed) {
                    break;
                }
            } else {
                reader = None;
            }
            for (r, aid) in areaders.iter_mut().zip(aids) {
                if env.mxl.is_active(*aid) {
                    if r.as_ref().is_none_or(|x| env.mxl.stale(*aid, x.stamp)) {
                        drop(r.take());
                        *r = env.mxl.audio_reader(*aid).ok();
                    }
                } else {
                    *r = None;
                }
            }
        }
        // Un tampon libre (que le fil d'écriture a rendu) reçoit la nouvelle image : pas
        // d'allocation de 5 Mo à chaque image.
        // L'image de ce tick : à latence fixe derrière maintenant (synchro d'image) ; répétée :
        // l'image d'avant repart, sans copie.
        rec.wake.note(Instant::now().saturating_duration_since(next), period);
        let pick = reader.as_ref().and_then(|r| r.frame_sync(&mut sync, period * 3));
        let slot = pool.iter_mut().find(|b| Arc::strong_count(b) == 1 && !Arc::ptr_eq(b, &last));
        let fresh_frame = match (pick, slot, reader.as_ref()) {
            (Some(p), Some(b), Some(r)) if p.new => r.grain_into(p.first, Arc::get_mut(b).expect("only owner")).then(|| b.clone()),
            // Tous les tampons attendent l'encodeur (il prend du retard) : rien n'est lu ni
            // copié, l'image d'avant repart ; le flux reste vivant tant que l'appli écrit.
            (Some(_), _, _) => {
                last_live = Instant::now();
                None
            }
            _ => None,
        };
        if let Some(img) = fresh_frame {
            last = img;
            last_live = Instant::now();
            // Le son continu, recalé sur l'instant de l'image quand il s'en écarte de plus d'une
            // image et demie (une image répétée ne fait pas répéter le son).
            let slack = 72_000 * feed.rate.1.max(1) as u64 / feed.rate.0.max(1) as u64;
            if let Some(at) = reader.as_ref().and_then(|r| r.last_frame_audio_index()) {
                if audio_at.is_none_or(|a| a.abs_diff(at) > slack) {
                    audio_at = Some(at);
                }
            }
        } else if last_live.elapsed() > Duration::from_secs(1) {
            last = black.clone();
        }
        let live = last_live.elapsed() <= Duration::from_secs(1);
        // Le son de cette image (48 000 × durée, au fil des fractions).
        acc += 48_000 * feed.rate.1.max(1) as u64;
        let n = (acc / feed.rate.0.max(1) as u64) as usize;
        acc %= feed.rate.0.max(1) as u64;
        // Chaque son lu au même instant : celui de l'image (écrit juste après elle, on lui laisse
        // quelques ms), sinon à la suite.
        for (r, (w, part)) in areaders.iter_mut().zip(widths.iter_mut().zip(parts.iter_mut())) {
            *part = None;
            if let Some(r) = r {
                *w = r.channels.max(1);
                if audio_at.is_none() {
                    *part = r.next_interleaved(n);
                }
            }
        }
        if let Some(at) = audio_at {
            for _ in 0..5 {
                for (r, part) in areaders.iter().zip(parts.iter_mut()) {
                    let Some(r) = r.as_ref().filter(|_| part.is_none()) else { continue };
                    let mut buf = Vec::new();
                    if r.read_at(at, n, &mut buf) {
                        *part = Some(buf);
                    }
                }
                if areaders.iter().zip(&parts).all(|(r, p)| r.is_none() || p.is_some()) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            audio_at = Some(at + n as u64);
        }
        let pcm = stereo_of(&parts, &widths, n);
        if pcm.is_none() && areaders.iter().any(Option::is_some) {
            missing += 1;
        }
        let pcm = pcm.unwrap_or_else(|| vec![0f32; n * 2]);
        let bytes: Vec<u8> = pcm.iter().flat_map(|x| x.to_le_bytes()).collect();
        // Sans attendre : au démarrage, ffmpeg ouvre une entrée puis l'autre ; un encodeur en retard
        // perd des images plutôt que de bloquer la cadence.
        if gone(atx.try_send(bytes)) || gone(vtx.try_send(last.clone())) || !p.running() {
            result = Err(p.log.lock().unwrap_or_else(|e| e.into_inner()).last_error().unwrap_or_else(|| "the encoder stopped".into()));
            break;
        }
        frames += 1;
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let log = p.log.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let read = crate::hardware::fluidity::ReadTiming::of(&sync, reader.as_ref().map_or(0, |r| r.ring_frames()));
            let point = rec.point(Some(read), None, None);
            set(&|s| {
                s.fluidity = Some(point.clone());
                s.frames = frames;
                s.fps = log.num("fps").unwrap_or(0.0);
                s.kbps = log.num("bitrate").unwrap_or(0.0);
                s.live = live;
                s.audio_missing = missing;
                (s.repeats, s.drops) = (sync.repeats, sync.drops);
                s.error = None;
            });
        }
        // À la cadence de la source ; un retard de plus d'une seconde est oublié.
        next += period;
        let now = Instant::now();
        if next > now {
            crate::hardware::rt::sleep_until(next);
        } else if now - next > Duration::from_secs(1) {
            next = now;
        }
    }
    drop(vtx);
    drop(atx);
    p.stop();
    let _ = vwriter.join();
    let _ = awriter.join();
    let _ = fanout.join();
    result
}

/// Le son stéréo envoyé à l'encodeur, depuis les sons d'une source (`parts`, entrelacés, `n`
/// échantillons de `widths` canaux chacun) : leurs canaux mis bout à bout, les deux premiers
/// gardés (un seul canal : sur les deux) ; un son absent garde sa place en silence. None : aucun.
fn stereo_of(parts: &[Option<Vec<f32>>], widths: &[usize], n: usize) -> Option<Vec<f32>> {
    if parts.iter().all(Option::is_none) {
        return None;
    }
    // Les deux premiers canaux de l'ensemble : (son, canal dans ce son).
    let mut pick: Vec<(usize, usize)> = Vec::new();
    for (i, w) in widths.iter().enumerate() {
        for ch in 0..(*w).max(1) {
            if pick.len() < 2 {
                pick.push((i, ch));
            }
        }
    }
    if pick.len() == 1 {
        pick.push(pick[0]);
    }
    let at = |k: usize, (i, ch): (usize, usize)| {
        let w = widths[i].max(1);
        parts[i].as_ref().and_then(|p| p.get(k * w + ch)).copied().unwrap_or(0.0)
    };
    Some((0..n).flat_map(|k| [at(k, pick[0]), at(k, pick[1])]).collect())
}

/// Le fil qui écrit à ffmpeg est parti (ffmpeg arrêté).
fn gone<T>(r: Result<(), mpsc::TrySendError<T>>) -> bool {
    matches!(r, Err(mpsc::TrySendError::Disconnected(_)))
}

#[allow(clippy::too_many_arguments)]
fn run_destination(
    d: &Destination,
    hls_dir: &Path,
    live: Option<Arc<super::live::Channel>>,
    rx: mpsc::Receiver<Arc<Vec<u8>>>,
    stop: &AtomicBool,
    status: &Mutex<Vec<DestStatus>>,
    i: usize,
) {
    let set = |f: &dyn Fn(&mut DestStatus)| {
        if let Some(s) = status.lock().unwrap_or_else(|e| e.into_inner()).get_mut(i) {
            f(s)
        }
    };
    let mut failures = 0u32;
    // En attendant de réessayer, le TS qui arrive est jeté ; faux : plus rien n'arrivera.
    let wait = |failures: u32| {
        let end = Instant::now() + backoff(failures);
        while Instant::now() < end && !stop.load(Ordering::Relaxed) {
            if let Err(mpsc::RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_millis(100)) {
                return false;
            }
        }
        true
    };
    'outer: while !stop.load(Ordering::Relaxed) {
        set(&|s| set_state(s, State::Starting, |s| (&mut s.state, &mut s.since)));
        let mut p = match ffmpeg::spawn(&destination_args(d, hls_dir), true, live.is_some(), ffmpeg::Fd3::None) {
            Ok(p) => p,
            Err(e) => {
                set(&|s| {
                    set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                    s.error = Some(e.clone());
                });
                failures += 1;
                if !wait(failures) {
                    break;
                }
                continue;
            }
        };
        let mut stdin = p.child.stdin.take();
        // HTML5 : le MP4 fragmenté de ffmpeg, découpé et diffusé aux spectateurs.
        let feeder = match (&live, p.child.stdout.take()) {
            (Some(ch), Some(out)) => {
                let ch = ch.clone();
                std::thread::Builder::new().name(format!("live-{}", d.id)).spawn(move || ch.feed(out)).ok()
            }
            _ => None,
        };
        // Jamais bloqué sur une destination qui ne lit plus (réseau coupé, serveur muet) : l'arrêt
        // et les changements de réglages passent quand même. Ce qui n'a pas pu partir attend
        // (8 Mo au plus), le reste est jeté par paquets entiers.
        if let Some(w) = &stdin {
            set_nonblocking(w);
        }
        // `pending[head..]` reste à écrire : avancer `head` coûte rien, le début n'est retiré que de
        // temps en temps (pas 8 Mo déplacés à chaque écriture partielle de 64 Ko).
        let mut pending: Vec<u8> = Vec::new();
        let mut head = 0usize;
        let mut tick = Instant::now();
        let started = Instant::now();
        loop {
            let waiting = pending.len() - head;
            let next = if waiting == 0 { rx.recv_timeout(Duration::from_millis(500)) } else { rx.recv_timeout(Duration::from_millis(20)) };
            match next {
                Ok(chunk) => {
                    if waiting < 8 << 20 {
                        if head > 0 && head * 2 >= pending.len() {
                            pending.drain(..head);
                            head = 0;
                        }
                        pending.extend_from_slice(&chunk);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if head < pending.len() {
                let Some(w) = stdin.as_mut() else { break };
                match w.write(&pending[head..]) {
                    Ok(n) => {
                        head += n;
                        if head == pending.len() {
                            pending.clear();
                            head = 0;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
            if stop.load(Ordering::Relaxed) {
                break 'outer;
            }
            if !p.running() {
                break;
            }
            if tick.elapsed() >= Duration::from_secs(1) {
                tick = Instant::now();
                let log = p.log.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let kbps = log.num("bitrate").unwrap_or(0.0);
                // HLS n'a pas de taille (plusieurs fichiers) : le temps écrit suffit.
                let sending = log.num("total_size").unwrap_or(0.0) > 0.0 || log.num("out_time_us").unwrap_or(0.0) > 0.0;
                set(&|s| {
                    s.kbps = kbps;
                    if sending {
                        set_state(s, State::Running, |s| (&mut s.state, &mut s.since));
                        s.error = None;
                    }
                });
                if sending && started.elapsed() > Duration::from_secs(10) {
                    failures = 0;
                }
            }
        }
        drop(stdin);
        p.stop();
        if let Some(f) = feeder {
            let _ = f.join();
        }
        let why = p.log.lock().unwrap_or_else(|e| e.into_inner()).last_error().unwrap_or_else(|| "the destination closed the connection".into());
        failures += 1;
        set(&|s| {
            set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
            s.error = Some(why.clone());
            s.restarts += 1;
        });
        if !wait(failures) {
            break;
        }
    }
}

/// Le tube vers ffmpeg sans attente (O_NONBLOCK).
fn set_nonblocking(w: &impl std::os::fd::AsRawFd) {
    let fd = w.as_raw_fd();
    // SAFETY: fcntl on a descriptor we own; no memory involved.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn an_input_starts_in_its_last_format() {
        let dir = std::env::temp_dir().join(format!("strata-formats-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("streams-formats.json");
        assert!(known_format(&path, "tf1").is_none());
        let v = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        remember_format(&path, "tf1", &v);
        remember_format(&path, "m6", &Video { width: 1280, height: 720, rate: (50, 1), interlaced: false });
        assert_eq!(known_format(&path, "tf1"), Some(v));
        assert_eq!(known_format(&path, "m6").map(|v| v.rate), Some((50, 1)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    /// Une sortie qui envoie un flux ST 2110 reçu : son son vient des essences audio de ce flux
    /// (`2110/<son>`), pas de `2110/<vidéo>/audio` qui n'existe pas ; leurs canaux bout à bout.
    #[test]
    fn a_received_2110_flow_sends_the_sound_of_its_audio_essences() {
        use crate::hardware::{Direction, Essence, Flow, HardwareConfig};
        let ess = |id: &str, essence: Essence, channels: u16| Flow {
            id: id.into(),
            name: "CAM 1".into(),
            group: "cam".into(),
            direction: Direction::Input,
            essence,
            channels,
            ..Flow::default()
        };
        let hw = HardwareConfig {
            flows: vec![ess("cam", Essence::Video, 2), ess("cam-audio", Essence::Audio, 1), ess("cam-audio2", Essence::Audio, 1)],
            ..HardwareConfig::default()
        };
        let sounds = hw.received_sounds();
        assert_eq!(sounds["2110/cam"], ["2110/cam-audio", "2110/cam-audio2"]);
        let sounds_of = |src: &str| sounds.get(src).cloned().unwrap_or_else(|| vec![audio_of(src)]);
        assert_eq!(sounds_of("stream-in/tf1"), ["stream-in/tf1/audio"]);
        // Deux sons mono : le premier à gauche, le second à droite.
        let two = stereo_of(&[Some(vec![0.1, 0.2]), Some(vec![0.5, 0.6])], &[1, 1], 2).unwrap();
        assert_eq!(two, [0.1, 0.5, 0.2, 0.6]);
        // Le premier absent : il garde sa place (silence), le second ne glisse pas à gauche.
        assert_eq!(stereo_of(&[None, Some(vec![0.5, 0.6])], &[1, 1], 2).unwrap(), [0.0, 0.5, 0.0, 0.6]);
        // Un son de 4 canaux : ses deux premiers ; un seul canal : sur les deux.
        assert_eq!(stereo_of(&[Some(vec![1.0, 2.0, 3.0, 4.0])], &[4], 1).unwrap(), [1.0, 2.0]);
        assert_eq!(stereo_of(&[Some(vec![0.3])], &[1], 1).unwrap(), [0.3, 0.3]);
        assert!(stereo_of(&[None, None], &[2, 2], 4).is_none());
    }

    #[test]
    fn the_programme_read_is_kept_with_the_format() {
        let dir = std::env::temp_dir().join(format!("strata-prog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("streams-formats.json");
        let v = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        assert_eq!(known_program(&path, "mpts"), None);
        remember_program(&path, "mpts", Some(101));
        remember_format(&path, "mpts", &v);
        assert_eq!((known_program(&path, "mpts"), known_format(&path, "mpts")), (Some(101), Some(v)));
        remember_program(&path, "mpts", None);
        assert_eq!((known_program(&path, "mpts"), known_format(&path, "mpts")), (None, Some(v)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_picture_keeps_the_sound_of_its_instant() {
        let mut s = Sound::default();
        // Le son de l'image 0 arrive : pris tel quel.
        s.push((0..4).map(|x| x as f32));
        assert_eq!(s.take(0, 4), vec![0.0, 1.0, 2.0, 3.0]);
        // Celui de l'image 1 en retard : du silence ; arrivé ensuite avec celui de l'image 2, il
        // est jeté et l'image 2 garde le sien.
        assert_eq!(s.take(4, 8), vec![0.0; 4]);
        s.push((4..12).map(|x| x as f32));
        assert_eq!(s.take(8, 12), vec![8.0, 9.0, 10.0, 11.0]);
        // Un long retard (plusieurs secondes) ne décale rien non plus.
        for k in 3..1000u64 {
            assert_eq!(s.take(4 * k, 4 * k + 4), vec![0.0; 4]);
        }
        s.push((12..4008).map(|x| x as f32));
        assert_eq!(s.take(4000, 4004), vec![4000.0, 4001.0, 4002.0, 4003.0]);
        assert_eq!(s.end(), 4008);
    }

    #[test]
    fn a_restarted_sound_chain_keeps_its_place() {
        let samples = |a: u64, n: u64| (a..a + n).flat_map(|k| [k as f32, k as f32]);
        // Un départ à l'instant `at`, comme `SOUND_CHAIN` l'écrit.
        let start = |at: u64| [MARK, (at / 48_000) as f32, (at % 48_000 + 1) as f32, at as f32].into_iter();
        let mut s = Sound::default();
        // Le son commence 100 échantillons après l'image ; le repère arrive en deux fois.
        let mut first = start(100).chain(samples(102, 898));
        s.push(first.by_ref().take(3));
        s.push(first);
        assert_eq!(s.end(), 2000);
        assert_eq!(s.take(0, 200), vec![0.0; 200]);
        assert_eq!(s.take(200, 2000)[4..], samples(102, 898).collect::<Vec<_>>());
        // Relancée une heure plus tard, après un trou : ni heure de silence, ni décalage.
        let hour = 3600 * 48_000;
        s.push(start(hour).chain(samples(hour + 2, 98)));
        assert_eq!((s.end(), s.q.len()), (2 * (hour + 100), 200));
        // Relancée un peu avant ce qui est déjà là : le recouvrement est sauté.
        s.push(start(hour + 90).chain(samples(hour + 92, 108)));
        assert_eq!(s.end(), 2 * (hour + 200));
        assert_eq!(s.take(2 * (hour + 100), 2 * (hour + 200)), samples(hour + 100, 100).collect::<Vec<_>>());
    }

    #[test]
    fn sound_far_ahead_is_cut_without_moving_the_rest() {
        let mut s = Sound::default();
        s.push(std::iter::repeat_n(1.0, Sound::MAX + 10));
        assert_eq!(s.start, 10);
        // Le début jeté : du silence là, puis le son à sa place.
        assert_eq!(s.take(8, 12), vec![0.0, 0.0, 1.0, 1.0]);
        assert_eq!(s.start, 12);
    }

    #[test]
    fn input_commands() {
        let v = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        let c = InputCfg { id: "a".into(), url: "rtmp://0.0.0.0:1935/live/a".into(), relay: true, relay_port: 20000, ..Default::default() };
        let a = input_args(&c, &v, true, None, None, None).join(" ");
        assert!(a.starts_with("-listen 1 "));
        assert!(a.contains("fps=25/1:start_time=0,scale=1920:1080:interl=-1,setfield=tff"));
        assert!(a.contains("-c:v v210 -f rawvideo pipe:1"));
        assert!(a.contains(&format!("{SOUND_CHAIN} -c:a pcm_f32le -flush_packets 1 -f f32le pipe:3")));
        assert!(a.ends_with("udp://127.0.0.1:20000?pkt_size=1316"));
        let c = InputCfg { url: "srt://10.0.0.1:9000".into(), ..Default::default() };
        let a = input_args(&c, &Video { interlaced: false, rate: (50, 1), ..v }, false, None, None, None).join(" ");
        // Des fils bornés (4 au plus, moins sur une petite machine).
        assert!(a.starts_with("-mode caller -threads ") && a.contains(" -filter_threads 2 -fflags"), "{a}");
        assert!(a.contains("yadif=mode=send_frame:deint=interlaced,fps=50/1"));
        assert!(!a.contains("pipe:3") && !a.contains("udp://"));
        // Son aperçu, quand le Core lui a donné un port : le relais et lui avec le même décalage
        // d'horodatage, la même image décodée (540p, sans images B, cadence de la source gardée),
        // chaque piste son en AAC ; jamais pour un flux à plusieurs programmes.
        let p = InputCfg { url: "udp://@239.1.1.1:5000".into(), relay: true, relay_port: 40000, proxy_port: 40002, ..Default::default() };
        let a = input_args(&p, &v, true, None, None, None).join(" ");
        assert!(a.contains("-map 0:v? -map 0:a? -c copy -avoid_negative_ts disabled -output_ts_offset 1 -f mpegts -muxdelay 0 -flush_packets 1 udp://127.0.0.1:40000?pkt_size=1316 -map 0:v:0? -vf yadif=deint=interlaced,scale=-2:'min(540,ih)'"), "{a}");
        assert!(a.contains("-fps_mode passthrough -enc_time_base:v 1:90000 -c:v libx264 -threads 2 -preset veryfast -tune zerolatency -profile:v main -bf 0 -force_key_frames"), "{a}");
        assert!(a.contains("-map 0:a? -filter:a aresample=async=1:min_hard_comp=0.1 -filter:a:0 aresample=async=1:min_hard_comp=0.1,silencedetect=n=-60dB:d=2 -c:a aac -b:a 128k"), "{a}");
        assert!(a.ends_with("-output_ts_offset 1 -f mpegts -muxdelay 0 -flush_packets 1 udp://127.0.0.1:40002?pkt_size=1316"), "{a}");
        let multi = input_args(&p, &v, true, None, Some(2), None).join(" ");
        assert!(multi.ends_with("-map 0:v? -map 0:a? -c copy -f mpegts udp://127.0.0.1:40000?pkt_size=1316"), "{multi}");
        let cuda = ("cuda".to_string(), None);
        assert!(input_args(&c, &v, false, Some(&cuda), None, None).join(" ").starts_with("-mode caller -hwaccel cuda -threads "));
        let cuda1 = ("cuda".to_string(), Some("1".to_string()));
        assert!(input_args(&c, &v, false, Some(&cuda1), None, None).join(" ").starts_with("-mode caller -hwaccel cuda -hwaccel_device 1 -threads "));
        assert_eq!(video_codec(&["Stream #0:0: Video: hevc (Main), yuv420p".into()]).as_deref(), Some("hevc"));
        // Les réglages de chaque protocole, en options (jamais dans l'adresse).
        let o = crate::streams::ProtoOpts { srt_latency_ms: 200, srt_passphrase: "0123456789ab".into(), srt_key_len: 32, ..Default::default() };
        let c = InputCfg { url: "srt://:9000".into(), opts: o, ..Default::default() };
        let a = input_args(&c, &v, false, None, None, None).join(" ");
        assert!(a.starts_with("-mode listener -latency 200000 -passphrase 0123456789ab -pbkeylen 32 -threads "), "{a}");
        let o = crate::streams::ProtoOpts { local_address: "10.1.0.2".into(), sources: "10.1.0.9".into(), ..Default::default() };
        let c = InputCfg { url: "udp://@239.1.1.1:5000".into(), opts: o, ..Default::default() };
        let a = input_args(&c, &v, false, None, None, None).join(" ");
        assert!(a.starts_with("-localaddr 10.1.0.2 -sources 10.1.0.9 -buffer_size 8388608 -fifo_size 44620 -overrun_nonfatal 1"), "{a}");
        let c = InputCfg {
            url: "rtsp://cam/stream".into(),
            opts: crate::streams::ProtoOpts { rtsp_transport: "udp".into(), ..Default::default() },
            ..Default::default()
        };
        assert!(input_args(&c, &v, false, None, None, None).join(" ").starts_with("-rtsp_transport udp -timeout 10000000"));
        let c = InputCfg { url: "https://x/index.m3u8".into(), ..Default::default() };
        assert!(input_args(&c, &v, false, None, None, None).join(" ").starts_with("-re -rw_timeout 10000000"));
        let mut bad = crate::streams::ProtoOpts { srt_passphrase: "short".into(), ..Default::default() };
        assert!(bad.check("x").is_err());
    }

    #[test]
    fn the_source_sets_scan_and_rate() {
        let p = source_video("Video: h264 (High), yuv420p(progressive), 1920x1080 [SAR 1:1 DAR 16:9], 25 fps, 25 tbr, 90k tbn").unwrap();
        assert_eq!(format_name(&p), "1080p25");
        let i = source_video("Video: h264 (High), yuv420p(tv, bt709, top first), 1920x1080, 25 fps, 50 tbr, 90k tbn").unwrap();
        assert_eq!(format_name(&i), "1080i50");
        let n = source_video("Video: h264 (Main), yuv420p(tv, bt709), 1280x720, 59.94 fps, 59.94 tbr").unwrap();
        assert_eq!(format_name(&n), "720p59.94");
        // Telle quelle : ni mise à l'échelle ni recadencée.
        let s = source_video(
            "Video: h264 (Constrained Baseline) ([27][0][0][0] / 0x001B), yuv420p(progressive), 1280x720 [SAR 1:1 DAR 16:9], 25 fps, 25 tbr, 90k tbn",
        )
        .unwrap();
        assert_eq!((s.width, s.height, s.rate, s.interlaced), (1280, 720, (25, 1), false));
        assert!(source_video("Video: h264, yuv420p, 1920x1080").is_none());
    }

    #[test]
    fn output_commands() {
        let feed = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        let c = OutputCfg { id: "p".into(), video_kbps: 6000, ..Default::default() };
        let target = target_of(&c, &feed);
        assert_eq!(format_name(&target), "1080p50");
        let a = encoder_args(&c, &feed, &target, "x264", None).join(" ");
        assert!(a.contains("-f v210 -video_size 1920x1080 -framerate 25/1"));
        assert!(a.contains("format=yuv422p,setfield=tff,bwdif=mode=send_field,fps=50/1,format=yuv420p"));
        assert!(a.contains("-b:v 6000k -maxrate 6000k -bufsize 12000k -g 100"));
        assert!(a.ends_with("-f mpegts -muxdelay 0 -flush_packets 1 pipe:1"));
        let c720 = OutputCfg { format: "720p50".into(), ..c.clone() };
        let a = encoder_args(&c720, &feed, &target_of(&c720, &feed), "vaapi", Some("/dev/dri/renderD129")).join(" ");
        assert!(a.starts_with("-vaapi_device /dev/dri/renderD129"));
        assert!(a.contains("scale=1280:720,format=nv12,hwupload -c:v h264_vaapi"));
        let a = encoder_args(&c720, &feed, &target_of(&c720, &feed), "nvenc", Some("1")).join(" ");
        assert!(a.contains("-c:v h264_nvenc -gpu 1 -preset p4"), "{a}");
        let yt = Destination { url: "rtmp://a.rtmp.youtube.com/live2/".into(), key: "abcd-efgh".into(), ..Default::default() };
        assert_eq!(destination_url(&yt), "rtmp://a.rtmp.youtube.com/live2/abcd-efgh");
        let srt = Destination { url: "srt://cdn.example:9000".into(), key: "live/prog".into(), ..Default::default() };
        assert_eq!(destination_url(&srt), "srt://cdn.example:9000");
        let a = destination_args(&srt, Path::new("/x")).join(" ");
        assert!(a.ends_with("-f mpegts -mode caller -streamid live/prog -pkt_size 1316 srt://cdn.example:9000"), "{a}");
        let udp = Destination { url: "udp://239.1.1.1:5000".into(), opts: crate::streams::ProtoOpts { ttl: 8, ..Default::default() }, ..Default::default() };
        assert!(destination_args(&udp, Path::new("/x")).join(" ").ends_with("-f mpegts -ttl 8 -pkt_size 1316 udp://239.1.1.1:5000"));
        let a = destination_args(&yt, Path::new("/x")).join(" ");
        assert!(a.contains("-c copy -f flv -flvflags no_duration_filesize rtmp://"));
        let hls = Destination { url: "hls".into(), ..Default::default() };
        assert!(destination_args(&hls, Path::new("/d/hls/p")).join(" ").ends_with("-hls_segment_filename /d/hls/p/seg%05d.ts /d/hls/p/index.m3u8"));
    }
}
