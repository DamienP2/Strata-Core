//! Le flux H.264 pleine qualité d'une source lue en MXL (entrée SDI, flux ST 2110, source NDI,
//! mire), encodé UNE fois par le Core et servi à toutes les applis qui le veulent.
//!
//! Un flux réseau a déjà son relais (le flux d'origine, tel qu'il arrive : jamais réencodé). Les
//! autres sources n'existent qu'en images brutes : sans ce relais, chaque appli les encodait pour
//! elle (LiveCut pour sa boucle, Restream pour son direct), puis redécodait son propre encodage.
//! Ici le Core le fait pour toutes : l'encodeur part quand une première appli se connecte au port
//! du relais (`tcp://127.0.0.1:<port>`, MPEG-TS, comme celui des flux réseau) et s'arrête quand la
//! dernière est partie depuis un moment.
//!
//! Le même encodeur sort aussi l'aperçu de la source (540p, léger, pour les lecteurs des pages),
//! sur un second relais : les mêmes images aux mêmes instants que le flux pleine qualité, donc une
//! appli le recopie tel quel à côté de son enregistrement au lieu de décoder celui-ci pour refaire
//! le sien. Il porte la surveillance de l'image et du son (noir, gel, silence), dite dans l'état.
//!
//! Les images sont lues une à une, dans l'ordre, deux derrière l'écrivain, chacune avec le son de
//! son instant : l'encodeur compte le temps en images et en échantillons, le son reste donc sur
//! son image, et le temps du flux est celui de la source (rien de sauté, rien de compté deux
//! fois). Une image perdue (le lecteur en retard) est la précédente, répétée ; une source qui
//! n'écrit plus est sa dernière image, muette, puis abandonnée après 10 s (l'encodeur repart).
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use serde::Serialize;
use strata_mxl::{AudioReader, Mxl, Uuid, Video, VideoReader};

use super::Source;
use crate::streams::{fanout::Fanout, ffmpeg};

/// Le premier port des relais des sources (ceux des flux réseau partent de 20000).
const FIRST_PORT: u16 = 21000;
const LAST_PORT: u16 = 21999;
/// Le plafond de débit de l'image (Mb/s) : une qualité constante en dessous.
const VIDEO_KBPS: u32 = 25_000;
/// Images de retard sur l'écrivain MXL (le son d'une image est posé juste après elle).
const LAG_FRAMES: u64 = 2;
/// Canaux de son au plus (une entrée SDI en porte 16) : par paires, une piste chacune.
const MAX_CHANNELS: usize = 16;
/// Plus personne ne lit depuis ce temps : l'encodeur s'arrête.
const IDLE: Duration = Duration::from_secs(30);
/// La priorité des encodeurs des relais (celle des applis, pour qui ils travaillent) : la
/// réception des sources (ST 2110, SDI) passe avant eux quand le processeur manque.
const ENCODER_NICE: i32 = 5;
/// Un encodage qui a tenu ce temps était bon : les échecs comptés avant sont oubliés.
const GOOD_RUN: Duration = Duration::from_secs(30);

/// Une source qui a un relais encodé par le Core : reçue, avec une image, et sans flux d'origine
/// à redonner (les flux réseau ont le leur).
pub fn eligible(src: &Source) -> bool {
    src.enabled && !src.disconnected && src.way == "in" && src.video.is_some() && matches!(src.kind, "sdi" | "2110" | "ndi" | "pattern")
}

/// Où en est le relais d'une source.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `idle` (personne ne lit), `starting`, `running`, `error`.
    pub state: &'static str,
    /// `nvenc` ou `x264`.
    pub encoder: Option<&'static str>,
    /// Le GPU qui encode (son pci).
    pub gpu: Option<String>,
    /// « 1080i50 ».
    pub format: Option<String>,
    /// Les applis qui le lisent.
    pub clients: usize,
    pub kbps: f64,
    pub fps: f64,
    pub error: Option<String>,
    /// Ce que montre l'image et ce qu'on entend, en ce moment (surveillés sur l'aperçu).
    pub black: bool,
    pub frozen: bool,
    pub silent: bool,
}

struct Run {
    port: u16,
    proxy: u16,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

/// Les relais en service, et le port de chaque source (gardé d'un démarrage à l'autre : les
/// applis retrouvent le même).
#[derive(Default)]
pub struct Relays {
    run: Mutex<HashMap<String, Run>>,
    ports: Mutex<Option<BTreeMap<String, u16>>>,
    /// Quand NVENC a refusé (pilote, sessions épuisées) : x264 un moment, puis NVENC de nouveau.
    nvenc_failed: Arc<NvencFailed>,
}

fn ports_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("relay-ports.json")
}

impl Relays {
    /// L'adresse du relais d'une source (son port lui est donné à la première demande).
    pub fn url(&self, data_dir: &Path, key: &str) -> Option<String> {
        Some(format!("tcp://127.0.0.1:{}", self.port(data_dir, key)?))
    }

    /// L'adresse de son aperçu (540p), encodé avec lui.
    pub fn proxy_url(&self, data_dir: &Path, key: &str) -> Option<String> {
        Some(format!("tcp://127.0.0.1:{}", self.proxy_port(data_dir, key)?))
    }

    /// Le port de l'aperçu d'une source (celui d'un flux réseau sort de son ffmpeg de réception).
    pub fn proxy_port(&self, data_dir: &Path, key: &str) -> Option<u16> {
        self.port(data_dir, &format!("{key}#proxy"))
    }

    /// Le port du flux d'origine d'une entrée multicast (`streams::tap`).
    pub fn raw_port(&self, data_dir: &Path, key: &str) -> Option<u16> {
        self.port(data_dir, &format!("{key}#raw"))
    }

    fn port(&self, data_dir: &Path, key: &str) -> Option<u16> {
        let mut g = self.ports.lock().unwrap_or_else(|e| e.into_inner());
        let map = g.get_or_insert_with(|| strata_core::files::read_json(&ports_path(data_dir)).unwrap_or_default());
        if let Some(p) = map.get(key) {
            return Some(*p);
        }
        let port = (FIRST_PORT..=LAST_PORT).find(|p| !map.values().any(|x| x == p))?;
        map.insert(key.to_string(), port);
        if let Err(e) = strata_core::files::write_json(&ports_path(data_dir), map, false) {
            tracing::warn!("relay-ports.json : {e}");
        }
        Some(port)
    }

    pub fn status(&self, key: &str) -> Option<Status> {
        self.run.lock().unwrap_or_else(|e| e.into_inner()).get(key).map(|r| r.status.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// Tient un relais à l'écoute pour chaque source voulue ; les autres s'arrêtent.
    pub fn keep(&self, app: &crate::state::Shared, wanted: &[Source]) {
        let mut run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        run.retain(|key, r| {
            let keep = wanted.iter().any(|s| &s.key == key);
            if !keep {
                r.stop.store(true, Ordering::Relaxed);
            }
            keep
        });
        for src in wanted {
            if run.contains_key(&src.key) {
                continue;
            }
            let (Some(port), Some(proxy)) = (self.port(&app.data_dir, &src.key), self.port(&app.data_dir, &format!("{}#proxy", src.key))) else { continue };
            let stop = Arc::new(AtomicBool::new(false));
            let status = Arc::new(Mutex::new(Status { state: "idle", ..Default::default() }));
            let (a, key, st, sp, nv) = (app.clone(), src.key.clone(), status.clone(), stop.clone(), self.nvenc_failed.clone());
            if std::thread::Builder::new().name(format!("relay-{port}")).spawn(move || serve(&a, &key, (port, proxy), &sp, &st, &nv)).is_ok() {
                run.insert(src.key.clone(), Run { port, proxy, stop, status });
            }
        }
    }

    /// Le port des relais en service (pour l'état).
    pub fn ports(&self) -> Vec<(String, u16, u16)> {
        self.run.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, r)| (k.clone(), r.port, r.proxy)).collect()
    }
}

/// Les deux relais d'une source : le flux pleine qualité et son aperçu.
struct Outs {
    main: Fanout,
    proxy: Fanout,
}

impl Outs {
    /// Les applis qui lisent l'un ou l'autre.
    fn clients(&self) -> usize {
        self.main.clients() + self.proxy.clients()
    }
}

/// Change l'état du relais.
type Setter<'a> = &'a dyn Fn(&dyn Fn(&mut Status));

/// Comment un encodage s'est terminé.
enum End {
    Stopped,
    /// Plus personne ne lit.
    Idle,
    /// La source a changé de forme : on repart aussitôt.
    FormatChanged,
    Failed(String),
}

/// Le relais d'une source : à l'écoute tant qu'elle est voulue, encodée tant qu'une appli lit.
/// NVENC refusé il y a moins de ce temps : x264. Jamais pour toujours (des sessions du GPU prises
/// un moment par d'autres encodages ne doivent pas laisser chaque entrée sur les processeurs).
const NVENC_RETRY: Duration = Duration::from_secs(600);

/// Quand NVENC a refusé pour la dernière fois ; et s'il refuse les sources entrelacées (le codage
/// par trames manque aux GPU récents, à partir de Turing) : alors plus jamais pour elles (chaque
/// essai couperait l'encodeur une seconde, pour rien).
#[derive(Default)]
struct NvencFailed {
    at: Mutex<Option<Instant>>,
    interlaced: AtomicBool,
}

impl NvencFailed {
    /// NVENC peut être essayé pour cette source.
    fn may(&self, interlaced: bool) -> bool {
        if interlaced && self.interlaced.load(Ordering::Relaxed) {
            return false;
        }
        self.at.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| t.elapsed() >= NVENC_RETRY)
    }
    fn failed(&self, interlaced: bool) {
        if interlaced {
            self.interlaced.store(true, Ordering::Relaxed);
        } else {
            *self.at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }
}

fn serve(app: &crate::state::Shared, key: &str, ports: (u16, u16), stop: &AtomicBool, status: &Mutex<Status>, nvenc_failed: &NvencFailed) {
    let set = |f: &dyn Fn(&mut Status)| f(&mut status.lock().unwrap_or_else(|e| e.into_inner()));
    let fanout = loop {
        match Fanout::start(ports.0, key).and_then(|main| Ok(Outs { main, proxy: Fanout::start(ports.1, key)? })) {
            Ok(f) => break f,
            Err(e) => {
                set(&|s| {
                    s.state = "error";
                    s.error = Some(e.clone());
                });
                // Le port encore tenu par l'ancien fil (une source coupée puis remise) : il se libère.
                if pause(stop, Duration::from_secs(2)) {
                    return;
                }
            }
        }
    };
    let mut failures = 0u32;
    // La dernière erreur dite au journal : la même n'y revient pas à chaque essai.
    let mut told: Option<String> = None;
    // Le temps des flux du relais continue d'un encodage au suivant (une source recréée, un autre
    // format, une appli revenue) : une appli qui recopie le flux (`-copyts`) ne voit jamais ses
    // horodatages revenir en arrière, ce qui la bloquerait jusqu'à ce qu'ils aient rattrapé les
    // anciens.
    let epoch = Instant::now();
    let mut next_ts = 1.0f64;
    while !stop.load(Ordering::Relaxed) {
        if fanout.clients() == 0 {
            set(&|s| {
                if s.state != "error" {
                    s.state = "idle";
                }
                s.clients = 0;
                s.kbps = 0.0;
                s.fps = 0.0;
            });
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        set(&|s| {
            s.state = "starting";
            s.error = None;
        });
        let started = Instant::now();
        let ts_offset = next_ts.max(1.0 + epoch.elapsed().as_secs_f64());
        let (end, nvenc, interlaced) = encode(app, key, &fanout, ts_offset, &|i| nvenc_failed.may(i), stop, &set);
        // Le prochain départ, après tout ce que celui-ci a pu sortir (sa durée, une marge pour une
        // source un peu plus rapide que notre horloge).
        next_ts = ts_offset + started.elapsed().as_secs_f64() * 1.01 + 0.5;
        if started.elapsed() >= GOOD_RUN {
            failures = 0;
            told = None;
        }
        match end {
            End::Stopped => break,
            End::Idle => {
                tracing::info!("relais de {key} : plus personne ne le lit, l'encodeur s'arrête");
                failures = 0;
            }
            End::FormatChanged => failures = 0,
            End::Failed(e) => {
                if let Some(pci) = nvenc.filter(|_| started.elapsed() < Duration::from_secs(5)) {
                    crate::hardware::gpu_tasks::fallback(&pci);
                    if interlaced {
                        tracing::warn!("relais de {key} : NVENC refuse cette source entrelacée ({e}) : x264 pour les sources entrelacées");
                    } else {
                        tracing::warn!("relais de {key} : NVENC en échec ({e}), x264 pendant 10 min");
                    }
                    nvenc_failed.failed(interlaced);
                    continue;
                }
                failures += 1;
                if told.as_ref() != Some(&e) {
                    tracing::warn!("relais de {key} : {e}");
                    told = Some(e.clone());
                }
                set(&|s| {
                    s.state = "error";
                    s.error = Some(e.clone());
                });
                if pause(stop, Duration::from_secs((1 << failures.min(3)) as u64)) {
                    break;
                }
            }
        }
    }
}

/// Attend ; vrai si l'arrêt est demandé entre-temps.
fn pause(stop: &AtomicBool, d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    stop.load(Ordering::Relaxed)
}

/// La source ouverte en MXL, dans la forme qu'elle a.
struct Open {
    label: String,
    video: Video,
    /// Les canaux encodés (2, muets, pour une source sans son).
    channels: usize,
    silent: bool,
    mxl: Arc<Mxl>,
    vid: Uuid,
    aids: Vec<Uuid>,
    vreader: VideoReader,
    areaders: Vec<Option<AudioReader>>,
}

/// Trouve la source et attend son image (8 s ; une source reçue à la demande est demandée d'abord).
fn open(app: &crate::state::Shared, key: &str) -> Result<Open, String> {
    let source = super::sources(app).into_iter().find(|s| s.key == key && s.enabled).ok_or("this source is off or gone")?;
    super::keep_receiving(app, &source);
    let mxl = crate::hardware::mxl_of(app).ok_or("MXL is not available on this server")?;
    let vid = super::flow_of(source.video.as_deref().ok_or("this source has no picture")?);
    let aids: Vec<Uuid> = source.audio.iter().map(|a| super::flow_of(a)).collect();
    let start = Instant::now();
    let vreader = loop {
        if mxl.is_active(vid) {
            if let Ok(r) = mxl.video_reader(vid) {
                if r.head().is_some() {
                    break r;
                }
            }
        }
        if start.elapsed() > Duration::from_secs(8) {
            return Err("rien reçu de cette source".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    // Son son arrive un instant après son image (créé au premier son reçu) : attendu quelques
    // secondes, sinon l'encodage partirait muet et repartirait dès que le son est là.
    let wait = Instant::now();
    while !aids.is_empty() && !aids.iter().any(|id| mxl.is_active(*id)) && wait.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let areaders: Vec<Option<AudioReader>> = aids.iter().map(|id| mxl.is_active(*id).then(|| mxl.audio_reader(*id).ok()).flatten()).collect();
    let total: usize = areaders.iter().flatten().map(|r| r.channels).sum();
    let silent = total == 0;
    Ok(Open {
        label: source.label,
        video: vreader.video,
        channels: if silent { 2 } else { total.min(MAX_CHANNELS) },
        silent,
        mxl,
        vid,
        aids,
        vreader,
        areaders,
    })
}

/// L'image de l'aperçu : légère, et surveillée (une image noire, une image figée : leur début et
/// leur fin dans le journal de ffmpeg).
pub(crate) const PROXY_VIDEO: &str = "yadif=deint=interlaced,scale=-2:'min(540,ih)',format=yuv420p,blackdetect=d=1:pic_th=0.98,metadata=mode=print:key=lavfi.black_start,metadata=mode=print:key=lavfi.black_end,freezedetect=n=-60dB:d=2";

/// Le MPEG-TS des deux sorties, avec le même décalage fixe d'horodatage : laissé à lui-même, chaque
/// multiplexeur décale les siens de ce qu'il faut pour n'en avoir aucun négatif (les images B du
/// flux, l'amorce du son de l'aperçu : pas la même valeur), et la même image n'aurait plus le même
/// instant des deux côtés.
pub(crate) const TS: [&str; 10] = ["-avoid_negative_ts", "disabled", "-output_ts_offset", "1", "-f", "mpegts", "-muxdelay", "0", "-flush_packets", "1"];

/// Les options MPEG-TS de `TS`, avec ce décalage d'horodatage (s) au lieu d'une seconde.
fn ts_out(offset: f64) -> Vec<String> {
    TS.iter().enumerate().map(|(i, x)| if i > 0 && TS[i - 1] == "-output_ts_offset" { format!("{offset:.3}") } else { x.to_string() }).collect()
}

/// La ligne de commande de l'encodeur : v210 sur stdin, float32 sur le fd 3, deux MPEG-TS vers les
/// ports internes des relais. Le flux pleine qualité garde l'entrelacement ; l'aperçu est en 540p
/// progressif, sans images B (lu à faible retard). Chaque paire de canaux est une piste dans les
/// deux. Les deux sorties viennent des mêmes images : mêmes instants, une image clé par seconde
/// aux mêmes images.
/// `nvenc` : NVENC, sur ce GPU (son numéro) s'il est donné ; None : x264.
pub fn encoder_args(v: &Video, channels: usize, nvenc: Option<Option<u32>>, main: u16, proxy: u16, ts_offset: f64) -> Vec<String> {
    let s = |x: &[&str]| x.iter().map(|y| y.to_string()).collect::<Vec<String>>();
    // Des entrées brutes dont la forme est donnée : rien à analyser (sinon ffmpeg lit des Mo de
    // son avant de partir pendant que l'image attend, et tout se bloque).
    let mut a = s(&["-probesize", "32", "-analyzeduration", "0", "-thread_queue_size", "64", "-f", "v210", "-video_size"]);
    a.push(format!("{}x{}", v.width, v.height));
    a.extend(["-framerate".to_string(), format!("{}/{}", v.rate.0, v.rate.1.max(1))]);
    a.extend(s(&["-i", "pipe:0"]));
    let n = channels.max(1);
    a.extend(s(&[
        "-probesize",
        "32",
        "-analyzeduration",
        "0",
        "-thread_queue_size",
        "1024",
        "-f",
        "f32le",
        "-ar",
        "48000",
        "-ac",
        &n.to_string(),
        "-i",
        "pipe:3",
    ]));
    // L'image, deux fois : telle quelle (4:2:0, entrelacement gardé) et en aperçu.
    let full = if v.interlaced { "setfield=tff,format=yuv420p" } else { "format=yuv420p" };
    // Un 1080i : l'aperçu prend une seule trame (déjà 540 lignes) au lieu de désentrelacer
    // l'image entière pour la réduire ensuite (deux fois moins de calcul), ramenée à sa largeur
    // (960 × 540, pixels carrés : sinon une appli qui ignore le rapport des pixels l'écrase). En
    // SD, désentrelacée.
    let preview = if v.interlaced && v.height >= 1000 {
        PROXY_VIDEO.replacen("yadif=deint=interlaced,", "setfield=tff,field=top,scale=iw/2:ih,setsar=1,", 1)
    } else {
        PROXY_VIDEO.to_string()
    };
    let mut graph = vec![format!("[0:v]split=2[m][p];[m]{full}[mv];[p]{preview}[pv]")];
    // Le son : chaque paire une piste (un canal seul : une piste), pour le flux et pour l'aperçu ;
    // la première piste de l'aperçu est écoutée (silence).
    let pairs = (n / 2).max(1);
    for k in 0..pairs {
        let pick = if n >= 2 { format!("pan=stereo|c0=c{}|c1=c{},", 2 * k, 2 * k + 1) } else { String::new() };
        let heard = if k == 0 { "[h];[h]silencedetect=n=-60dB:d=2" } else { "" };
        graph.push(format!("[1:a]{pick}asplit=2[a{k}]{heard}[b{k}]"));
    }
    a.extend(s(&["-filter_threads", "2", "-filter_complex", &graph.join(";")]));
    // Une image clé par seconde : une appli qui se connecte a une image en une seconde au plus.
    let gop = ((v.rate.0 as f64 / v.rate.1.max(1) as f64).round() as u32).clamp(1, 120).to_string();
    let keys = ["-g", gop.as_str(), "-keyint_min", gop.as_str(), "-sc_threshold", "0"];
    // 1. Le flux pleine qualité.
    a.extend(s(&["-map", "[mv]"]));
    let (k, buf) = (format!("{VIDEO_KBPS}k"), format!("{}k", VIDEO_KBPS * 2));
    if let Some(gpu) = nvenc {
        // Le GPU : les processeurs sont laissés. Qualité constante (≈ CRF 20 de x264) sous le plafond.
        a.extend(s(&["-c:v", "h264_nvenc"]));
        if let Some(i) = gpu {
            a.extend(["-gpu".to_string(), i.to_string()]);
        }
        a.extend(s(&["-threads", "2", "-preset", "p4", "-profile:v", "high", "-rc", "vbr", "-cq", "21", "-b:v", "0", "-maxrate", &k, "-bufsize", &buf]));
    } else {
        let threads = crate::streams::engine::encode_threads("x264").to_string();
        a.extend(s(&["-c:v", "libx264", "-threads", &threads, "-preset", "superfast", "-crf", "20", "-maxrate", &k, "-bufsize", &buf]));
    }
    a.extend(s(&keys));
    if v.interlaced {
        a.extend(s(&["-flags", "+ildct+ilme", "-top", "1"]));
    }
    // Les en-têtes avant chaque image clé : une appli prend le flux en route.
    a.extend(s(&["-bsf:v", "dump_extra=freq=keyframe"]));
    for k in 0..pairs {
        a.extend(s(&["-map", &format!("[a{k}]")]));
    }
    a.extend(s(&["-c:a", "aac", "-b:a", "192k", "-ar", "48000"]));
    a.extend(ts_out(ts_offset));
    a.push(format!("udp://127.0.0.1:{main}?pkt_size=1316"));
    // 2. L'aperçu : toujours par le processeur (léger ; les encodages du GPU sont comptés).
    a.extend(s(&[
        "-map",
        "[pv]",
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-preset",
        "veryfast",
        "-tune",
        "zerolatency",
        "-profile:v",
        "main",
        "-bf",
        "0",
        "-b:v",
        "1200k",
        "-maxrate",
        "1600k",
        "-bufsize",
        "2400k",
    ]));
    a.extend(s(&keys));
    a.extend(s(&["-bsf:v", "dump_extra=freq=keyframe"]));
    for k in 0..pairs {
        a.extend(s(&["-map", &format!("[b{k}]")]));
    }
    a.extend(s(&["-c:a", "aac", "-b:a", "128k", "-ar", "48000"]));
    a.extend(ts_out(ts_offset));
    a.push(format!("udp://127.0.0.1:{proxy}?pkt_size=1316"));
    a
}

/// Une image noire v210.
fn black(v: &Video) -> Vec<u8> {
    let stride = strata_mxl::v210_stride(v.width);
    let uyvy: Vec<u8> = (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect();
    let mut line = vec![0u8; stride];
    strata_mxl::uyvy_to_v210(&uyvy, &mut line, v.width as usize);
    line.repeat(v.height as usize)
}

fn format_name(v: &Video) -> String {
    let fps = v.rate.0 as f64 / v.rate.1.max(1) as f64;
    let shown = if v.interlaced { fps * 2.0 } else { fps };
    format!("{}{}{}", v.height, if v.interlaced { "i" } else { "p" }, (shown * 100.0).round() / 100.0)
}

/// Un fil qui écrit dans un tube de ffmpeg ce qu'il reçoit (jusqu'à la fin du canal, ou le tube
/// cassé : l'encodeur s'est arrêté).
fn writer(mut w: impl Write + Send + 'static, rx: mpsc::Receiver<Arc<Vec<u8>>>, broken: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        for buf in rx {
            if w.write_all(buf.as_slice()).is_err() {
                broken.store(true, Ordering::Relaxed);
                return;
            }
        }
    });
}

/// Encode la source vers le relais tant qu'une appli lit, avec NVENC si `nvenc_for` le permet et
/// qu'un GPU NVIDIA prend ce travail (son rôle, sa charge).
/// Rend comment il s'est terminé, le GPU NVENC (son pci) s'il y en avait un, et si la source est
/// entrelacée.
fn encode(
    app: &crate::state::Shared,
    key: &str,
    fanout: &Outs,
    ts_offset: f64,
    nvenc_for: &dyn Fn(bool) -> bool,
    stop: &AtomicBool,
    set: Setter,
) -> (End, Option<String>, bool) {
    use crate::hardware::gpu_tasks::{lease, Work};
    let mut r = match open(app, key) {
        Ok(r) => r,
        Err(e) => return (End::Failed(e), None, false),
    };
    let v = r.video;
    let gpu = if nvenc_for(v.interlaced) { lease(Work::Encode, Some("h264"), Some("nvenc"), "relay", &r.label) } else { None };
    let nvenc = gpu.is_some();
    let pci = gpu.as_ref().map(|l| l.pick.pci.clone());
    let with = |end: End| (end, pci.clone(), v.interlaced);
    let args = encoder_args(&v, r.channels, gpu.as_ref().map(|l| l.pick.index), fanout.main.internal, fanout.proxy.internal, ts_offset);
    let mut p = match ffmpeg::spawn_niced(&args, true, false, ffmpeg::Fd3::Write, ENCODER_NICE) {
        Ok(p) => p,
        Err(e) => return with(End::Failed(e)),
    };
    if let Some(l) = &gpu {
        l.pid(p.child.id());
        l.detail(Some("h264"), Some(&format_name(&v)), Some(VIDEO_KBPS));
    }
    let (Some(stdin), Some(fd3)) = (p.child.stdin.take(), p.fd3.take()) else {
        p.stop();
        return with(End::Failed("no encoder input".into()));
    };
    tracing::info!(
        "relais de {key} : encode {} avec {} ({} canal(aux) de son)",
        format_name(&v),
        if nvenc { "NVENC" } else { "x264" },
        if r.silent { 0 } else { r.channels }
    );
    set(&|s| {
        s.encoder = Some(if nvenc { "nvenc" } else { "x264" });
        s.gpu = pci.clone();
        s.format = Some(format_name(&v));
    });
    let broken = Arc::new(AtomicBool::new(false));
    // Une seconde d'images et de son d'avance sur l'encodeur : un moment de charge est absorbé.
    let (vtx, vrx) = mpsc::sync_channel::<Arc<Vec<u8>>>(25);
    let (atx, arx) = mpsc::sync_channel::<Arc<Vec<u8>>>(250);
    writer(stdin, vrx, broken.clone());
    writer(fd3, arx, broken.clone());
    let end = pump(app, key, &mut r, fanout, &mut p, &vtx, &atx, &broken, stop, gpu.as_ref(), set);
    drop(vtx);
    drop(atx);
    p.stop();
    with(end)
}

/// Passe les images et le son de la source à l'encodeur, jusqu'à l'arrêt, la fin de l'encodeur, la
/// perte de la source, son changement de forme, ou le départ de la dernière appli.
#[allow(clippy::too_many_arguments)]
fn pump(
    app: &crate::state::Shared,
    key: &str,
    r: &mut Open,
    fanout: &Outs,
    p: &mut ffmpeg::Proc,
    vtx: &mpsc::SyncSender<Arc<Vec<u8>>>,
    atx: &mpsc::SyncSender<Arc<Vec<u8>>>,
    broken: &AtomicBool,
    stop: &AtomicBool,
    gpu: Option<&crate::hardware::gpu_tasks::Lease>,
    set: Setter,
) -> End {
    let v = r.video;
    let per: u64 = if v.interlaced { 2 } else { 1 };
    let (gn, gd) = r.vreader.grain_rate();
    let second = (gn / gd.max(1)).max(1);
    // L'instant d'un grain, en échantillons à 48 kHz (là où le Core a posé son son).
    let at = |g: u64| (g as u128 * 48_000 * gd as u128 / gn.max(1) as u128) as u64;
    let ch = r.channels;
    // L'image envoyée en dernier (partagée avec le fil d'écriture : pas de copie de 5 Mo par
    // image), et quelques tampons lus tour à tour.
    let mut picture = Arc::new(black(&v));
    let mut pool: Vec<Arc<Vec<u8>>> = Vec::new();
    let mut pcm = Vec::new();
    let mut next: Option<u64> = None;
    let mut last_written = Instant::now();
    let mut last_head: Option<u64> = None;
    // L'écrivain arrêté : l'heure de la prochaine image tenue (notre horloge).
    let mut next_held: Option<Instant> = None;
    let frame = Duration::from_secs_f64(per as f64 * gd as f64 / gn.max(1) as f64);
    let mut checked = Instant::now();
    let mut asked = Instant::now();
    let mut last_client = Instant::now();
    let (mut repeated, mut silent, mut resynced) = (0u64, 0u64, 0u64);
    let mut last_report = Instant::now();
    let failed = |p: &ffmpeg::Proc| End::Failed(p.log.lock().unwrap_or_else(|e| e.into_inner()).cause().unwrap_or_else(|| "the encoder stopped".into()));
    // Vers un fil d'écriture, en attendant la place (rien n'est jeté : une image et son son vont ensemble).
    let send = |tx: &mpsc::SyncSender<Arc<Vec<u8>>>, mut item: Arc<Vec<u8>>| -> bool {
        loop {
            match tx.try_send(item) {
                Ok(()) => return true,
                Err(mpsc::TrySendError::Disconnected(_)) => return false,
                Err(mpsc::TrySendError::Full(back)) => {
                    if stop.load(Ordering::Relaxed) || broken.load(Ordering::Relaxed) {
                        return false;
                    }
                    item = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    };
    loop {
        if stop.load(Ordering::Relaxed) {
            return End::Stopped;
        }
        if broken.load(Ordering::Relaxed) || !p.running() {
            return failed(p);
        }
        // Deux fois par seconde : les lecteurs, les flux recréés (une autre forme, la source revenue).
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            // Son GPU n'encode plus (son rôle a changé) : l'encodage repart sur un autre.
            if gpu.is_some_and(|l| l.stale()) {
                tracing::info!("relais de {key} : son GPU n'encode plus, relancé");
                return End::FormatChanged;
            }
            let clients = fanout.clients();
            if clients > 0 {
                last_client = Instant::now();
            } else if last_client.elapsed() > IDLE {
                return End::Idle;
            }
            let log = p.log.lock().unwrap_or_else(|e| e.into_inner()).clone();
            set(&|s| {
                s.state = "running";
                s.clients = clients;
                s.kbps = log.num("bitrate").unwrap_or(0.0);
                s.fps = log.num("fps").unwrap_or(0.0);
                s.error = None;
                (s.black, s.frozen, s.silent) = (log.black, log.frozen, log.silent);
            });
            // Une source reçue à la demande (NDI) reste demandée tant qu'on l'encode.
            if asked.elapsed() > Duration::from_secs(5) {
                asked = Instant::now();
                match super::sources(app).into_iter().find(|s| s.key == key && s.enabled) {
                    Some(src) => super::keep_receiving(app, &src),
                    None => return End::Failed("this source is off or gone".into()),
                }
            }
            if !r.mxl.is_active(r.vid) || r.mxl.stale(r.vid, r.vreader.stamp) {
                if let Some(now) = r.mxl.video_of(r.vid) {
                    if now != v {
                        return End::FormatChanged;
                    }
                    if let Ok(nr) = r.mxl.video_reader(r.vid) {
                        r.vreader = nr;
                    }
                }
            }
            for (i, id) in r.aids.iter().enumerate() {
                if !r.mxl.is_active(*id) {
                    r.areaders[i] = None;
                } else if r.areaders[i].as_ref().is_none_or(|a| r.mxl.stale(*id, a.stamp)) {
                    r.areaders[i] = r.mxl.audio_reader(*id).ok();
                }
            }
            let total: usize = r.areaders.iter().flatten().map(|a| a.channels).sum();
            // Du son finalement, ou d'autres canaux : l'encodage repart avec.
            if (r.silent && total > 0) || (!r.silent && total.min(MAX_CHANNELS) > ch) {
                return End::FormatChanged;
            }
            if last_report.elapsed() > Duration::from_secs(60) {
                last_report = Instant::now();
                if repeated + silent + resynced > 0 {
                    tracing::warn!(
                        "relais de {} : la dernière minute, {repeated} image(s) partie(s) avant d'être lue(s) (la précédente répétée), {silent} sans leur son à temps (silence), {resynced} recalage(s) sur l'écrivain",
                        r.label
                    );
                }
                (repeated, silent, resynced) = (0, 0, 0);
            }
        }
        let Some(head) = r.vreader.head() else {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        };
        if last_head != Some(head) {
            last_head = Some(head);
            last_written = Instant::now();
        }
        // Le temps du flux est celui de la source : une image et son son par grain, grain après
        // grain, au rythme de l'écrivain. Recalé sur lui seulement au départ ou sur une vraie
        // rupture (plus d'une seconde d'écart : la source est repartie ailleurs).
        let lead = |h: u64| h.saturating_sub(per * LAG_FRAMES) / per * per;
        // L'écrivain écrit (sa tête avance), ou il s'est arrêté depuis plus de trois images.
        let alive = last_written.elapsed() < frame * (LAG_FRAMES as u32 + 3);
        let g = match next {
            Some(g) if g + second < head || (alive && g > head + second) => {
                resynced += 1;
                lead(head)
            }
            Some(g) => g,
            None => lead(head),
        };
        next = Some(g);
        // Le grain et les suivants sont écrits ; ou l'écrivain s'est arrêté : la dernière image
        // continue, muette, une par durée d'image à notre horloge (aucun temps perdu ni compté deux fois).
        let written = head >= g + per * LAG_FRAMES;
        let stalled = if written || alive {
            next_held = None;
            false
        } else {
            let due = *next_held.get_or_insert_with(Instant::now);
            if Instant::now() >= due {
                next_held = Some(due + frame);
                true
            } else {
                false
            }
        };
        if last_written.elapsed() > Duration::from_secs(10) {
            return End::Failed("the source sends no more pictures".into());
        }
        if !written && !stalled {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        let (a0, a1) = (at(g), at(g + per));
        // Son son : attendu jusqu'à quatre images de plus (un son qui vient par paquets) plutôt
        // que remplacé par du silence.
        let behind = r.areaders.iter().flatten().filter_map(|a| a.written()).min().is_some_and(|w| w + 1 < a1);
        if written && behind && head < g + per * (LAG_FRAMES + 4) {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        if written {
            // Un tampon libre (aucun tant que l'encodeur les tient tous : un de plus, jusqu'à la
            // taille du canal et les deux lus et tenus).
            if !pool.iter().any(|b| Arc::strong_count(b) == 1) && pool.len() < 28 {
                pool.push(Arc::new(Vec::new()));
            }
            let got = match pool.iter_mut().find(|b| Arc::strong_count(b) == 1) {
                Some(b) => {
                    let buf = Arc::get_mut(b).expect("only owner");
                    if r.vreader.grain_into(g, buf) {
                        picture = b.clone();
                        true
                    } else {
                        false
                    }
                }
                None => false,
            };
            if !got {
                // Partie de MXL avant d'être lue : la précédente, avec le son de cet instant.
                repeated += 1;
            }
        }
        // Chaque flux de son côte à côte, de l'instant du grain au suivant.
        let n = (a1 - a0) as usize;
        let mut frame_pcm = vec![0f32; n * ch];
        let mut base = 0;
        let mut missing = false;
        for a in r.areaders.iter().flatten() {
            if base >= ch {
                break;
            }
            let take = a.channels.min(ch - base);
            if written && a.read_at(a0, n, &mut pcm) {
                for k in 0..n {
                    frame_pcm[k * ch + base..k * ch + base + take].copy_from_slice(&pcm[k * a.channels..k * a.channels + take]);
                }
            } else {
                missing = true;
            }
            base += a.channels;
        }
        if written && missing {
            silent += 1;
        }
        let mut bytes = Vec::with_capacity(n * ch * 4);
        for x in &frame_pcm {
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        if !send(vtx, picture.clone()) || !send(atx, Arc::new(bytes)) {
            return if stop.load(Ordering::Relaxed) { End::Stopped } else { failed(p) };
        }
        next = Some(g + per);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(interlaced: bool) -> Video {
        Video { width: 1920, height: 1080, rate: (25, 1), interlaced }
    }

    #[test]
    fn nvenc_refusing_interlaced_is_never_tried_again_for_them() {
        let f = NvencFailed::default();
        assert!(f.may(true) && f.may(false));
        // Refusé pour une source entrelacée : plus pour elles, toujours pour les autres.
        f.failed(true);
        assert!(!f.may(true) && f.may(false));
        // Refusé pour une progressive : x264 un moment pour toutes.
        f.failed(false);
        assert!(!f.may(false));
    }

    #[test]
    fn the_encoder_keeps_the_source_as_it_is() {
        let a = encoder_args(&video(true), 4, None, 40000, 40002, 1.0).join(" ");
        assert!(a.starts_with("-probesize 32 -analyzeduration 0 -thread_queue_size 64 -f v210 -video_size 1920x1080 -framerate 25/1 -i pipe:0"), "{a}");
        // L'image deux fois : entrelacée telle quelle, et l'aperçu en 540p (une trame du 1080i), surveillé.
        assert!(
            a.contains("[0:v]split=2[m][p];[m]setfield=tff,format=yuv420p[mv];[p]setfield=tff,field=top,scale=iw/2:ih,setsar=1,scale=-2:'min(540,ih)',format=yuv420p,blackdetect="),
            "{a}"
        );
        // Deux paires : deux pistes dans chaque sortie ; la première de l'aperçu est écoutée.
        assert!(a.contains("[1:a]pan=stereo|c0=c0|c1=c1,asplit=2[a0][h];[h]silencedetect=n=-60dB:d=2[b0];[1:a]pan=stereo|c0=c2|c1=c3,asplit=2[a1][b1]"), "{a}");
        // Le flux : qualité constante sous le plafond, une image clé par seconde, entrelacé.
        assert!(a.contains("-map [mv] -c:v libx264"), "{a}");
        assert!(a.contains("-crf 20 -maxrate 25000k -bufsize 50000k -g 25 -keyint_min 25 -sc_threshold 0 -flags +ildct+ilme -top 1 -bsf:v dump_extra=freq=keyframe -map [a0] -map [a1] -c:a aac -b:a 192k -ar 48000 -avoid_negative_ts disabled -output_ts_offset 1.000 -f mpegts"), "{a}");
        assert!(a.contains("-flush_packets 1 udp://127.0.0.1:40000?pkt_size=1316 -map [pv] -c:v libx264 -threads 2 -preset veryfast -tune zerolatency -profile:v main -bf 0 -b:v 1200k"), "{a}");
        // L'aperçu : les mêmes images clés, ses pistes à 128k.
        assert!(a.ends_with("-g 25 -keyint_min 25 -sc_threshold 0 -bsf:v dump_extra=freq=keyframe -map [b0] -map [b1] -c:a aac -b:a 128k -ar 48000 -avoid_negative_ts disabled -output_ts_offset 1.000 -f mpegts -muxdelay 0 -flush_packets 1 udp://127.0.0.1:40002?pkt_size=1316"), "{a}");
        let n = encoder_args(&video(false), 2, Some(None), 40000, 40002, 1.0).join(" ");
        assert!(n.contains("[m]format=yuv420p[mv]") && n.contains("-map [mv] -c:v h264_nvenc -threads 2 -preset p4") && !n.contains("ildct"), "{n}");
        let n = encoder_args(&video(false), 2, Some(Some(1)), 40000, 40002, 1.0).join(" ");
        assert!(n.contains("-c:v h264_nvenc -gpu 1 -threads 2"), "{n}");
        // Un seul canal : une piste, sans répartition.
        let m = encoder_args(&video(false), 1, None, 40000, 40002, 1.0).join(" ");
        assert!(m.contains("[1:a]asplit=2[a0][h];[h]silencedetect=n=-60dB:d=2[b0]") && !m.contains("pan="), "{m}");
    }

    #[test]
    fn each_source_keeps_its_port() {
        let dir = std::env::temp_dir().join(format!("strata-relay-ports-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let r = Relays::default();
        let a = r.url(&dir, "sdi/A/1").unwrap();
        let b = r.url(&dir, "pattern/bars").unwrap();
        assert_eq!((a.as_str(), b.as_str()), ("tcp://127.0.0.1:21000", "tcp://127.0.0.1:21001"));
        // L'aperçu d'une source a son port à lui.
        assert_eq!(r.proxy_url(&dir, "sdi/A/1").unwrap(), "tcp://127.0.0.1:21002");
        // Relu du fichier : les mêmes.
        let again = Relays::default();
        assert_eq!(again.url(&dir, "pattern/bars").unwrap(), b);
        assert_eq!(again.url(&dir, "sdi/A/1").unwrap(), a);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_received_pictures_without_a_stream_of_their_own() {
        let src = |kind: &'static str, way: &'static str, video: bool, enabled: bool| Source {
            key: "k".into(),
            label: "k".into(),
            name: "k".into(),
            logo: None,
            kind,
            way,
            video: video.then(|| "v".to_string()),
            audio: vec![],
            data: None,
            enabled,
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        };
        assert!(eligible(&src("sdi", "in", true, true)) && eligible(&src("pattern", "in", true, true)) && eligible(&src("ndi", "in", true, true)));
        assert!(!eligible(&src("stream", "in", true, true)), "a network stream has its own relay");
        assert!(!eligible(&src("sdi", "out", true, true)) && !eligible(&src("audio", "in", false, true)) && !eligible(&src("sdi", "in", true, false)));
    }
}
