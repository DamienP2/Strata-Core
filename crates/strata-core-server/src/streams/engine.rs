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
mod dest;
mod input;
mod known;
mod output;

pub use dest::*;
pub use input::*;
use known::*;
pub use output::*;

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
    /// `nvenc`, `vaapi`, `x264`, `x265`.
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
            Some(e) => cfg.outputs.iter().filter(|o| o.enabled && !o.url.is_empty()).map(|o| (o.clone(), e.idle)).collect(),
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

// ---------- Les sorties ----------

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
        // HEVC : 8 bits comme le H.264, ou 10 bits du flux MXL à l'encodeur.
        let hevc = |codec: &str, f: &str| OutputCfg { codec: codec.into(), format: f.into(), ..c.clone() };
        let args = |c: &OutputCfg, e: &str| encoder_args(c, &feed, &target_of(c, &feed), e, Some("1")).join(" ");
        let a = args(&hevc("hevc", ""), "nvenc");
        assert!(a.contains("format=yuv420p -c:v hevc_nvenc -gpu 1 -preset p4 -tune ll -rc cbr -profile:v main "), "{a}");
        let a = args(&hevc("hevc10", ""), "nvenc");
        assert!(a.contains("format=yuv422p10le,") && a.contains("format=p010le -c:v hevc_nvenc") && a.contains("-profile:v main10 "), "{a}");
        let a = args(&hevc("hevc10", ""), "vaapi");
        assert!(a.contains("format=p010le,hwupload -c:v hevc_vaapi -rc_mode CBR -profile:v main10"), "{a}");
        assert!(args(&hevc("hevc10", ""), "x265").contains("format=yuv420p10le -c:v libx265 -preset ultrafast"));
        let a = args(&hevc("hevc", "1080p25"), "x265");
        assert!(a.contains("format=yuv420p -c:v libx265 -preset ") && !a.contains("ultrafast"), "{a}");
        assert_ne!(output::hub_key(&hevc("hevc", "")), output::hub_key(&c));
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
