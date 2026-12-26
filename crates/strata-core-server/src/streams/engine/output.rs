//! Les sorties : un encodeur par réglage, partagé entre les sorties qui envoient la même chose.
use super::*;

/// L'encodeur d'une sortie et son GPU : celui demandé (`nvenc`, `vaapi` : un GPU de cette
/// interface), ou en `auto` le GPU choisi (son rôle, sa charge), sinon x264 ou x265. Le GPU est visé par
/// `device` : le numéro NVIDIA, ou le nœud de rendu VA-API.
pub(super) fn encoder_of(c: &OutputCfg, cpu: bool) -> (String, Option<String>, Option<crate::hardware::gpu_tasks::Lease>) {
    use crate::hardware::gpu_tasks::{lease, Work};
    let soft = if c.hevc() { "x265" } else { "x264" };
    let api = match c.encoder.as_str() {
        _ if cpu => return (soft.into(), None, None),
        "auto" => None,
        "nvenc" => Some("nvenc"),
        "vaapi" => Some("vaapi"),
        _ => return (soft.into(), None, None),
    };
    match lease(Work::Encode, Some(codec_of(c)), api, "output", &c.name) {
        Some(l) => {
            let device = if l.pick.api == "nvenc" { l.pick.index.map(|i| i.to_string()) } else { l.pick.node.clone() };
            (l.pick.api.to_string(), device, Some(l))
        }
        // Imposé sans GPU pour lui : essayé tel quel (l'erreur dira pourquoi).
        None if api == Some("nvenc") => ("nvenc".into(), None, None),
        None if api == Some("vaapi") => ("vaapi".into(), Some("/dev/dri/renderD128".into()), None),
        None => (soft.into(), None, None),
    }
}

/// Le codec, tel que les GPU le nomment.
fn codec_of(c: &OutputCfg) -> &'static str {
    if c.hevc() {
        "hevc"
    } else {
        "h264"
    }
}

/// Les options de l'encodeur : v210 sur stdin et float32 sur le fd 3 (à la cadence `feed`), un
/// MPEG-TS sur stdout (`target` : ce qui part).
/// Les fils d'un encodeur : le GPU fait le travail (2 suffisent pour l'alimenter) ; x264 en prend
/// jusqu'à 6, de quoi tenir du 1080p50, sans dépasser la moitié de la machine ; x265, trois fois
/// plus lourd, jusqu'à 8 et les trois quarts.
pub fn encode_threads(encoder: &str) -> usize {
    if encoder == "nvenc" || encoder == "vaapi" {
        return 2;
    }
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    if encoder == "x265" {
        return (cores * 3 / 4).clamp(2, 8);
    }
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
    // l'échelle travaillent en 8 bits, comme l'encodeur (sauf HEVC 10 bits : 10 bits de bout en bout).
    let ten = c.ten_bits();
    let mut vf = vec![if ten { "format=yuv422p10le" } else { "format=yuv422p" }.to_string()];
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
    let profile = match (c.hevc(), ten) {
        (false, _) => "high",
        (true, false) => "main",
        (true, true) => "main10",
    };
    match encoder {
        "nvenc" => {
            vf.push(if ten { "format=p010le" } else { "format=yuv420p" }.into());
            a.extend(["-vf".into(), vf.join(",")]);
            a.extend(["-c:v".into(), format!("{}_nvenc", codec_of(c))]);
            if let Some(n) = node {
                a.extend(["-gpu".into(), n.to_string()]);
            }
            a.extend(["-preset", "p4", "-tune", "ll", "-rc", "cbr", "-profile:v", profile].map(String::from));
        }
        "vaapi" => {
            vf.push(if ten { "format=p010le" } else { "format=nv12" }.into());
            vf.push("hwupload".into());
            a.extend(["-vf".into(), vf.join(",")]);
            a.extend(["-c:v".into(), format!("{}_vaapi", codec_of(c))]);
            a.extend(["-rc_mode", "CBR", "-profile:v", profile].map(String::from));
        }
        "x265" => {
            vf.push(if ten { "format=yuv420p10le" } else { "format=yuv420p" }.into());
            a.extend(["-vf".into(), vf.join(",")]);
            // Au-delà du 1080p30, le réglage le plus léger : le direct passe avant. À débit égal,
            // x265 ne rattrape x264 qu'à partir de `veryfast` : le gain du HEVC vient du GPU.
            let heavy = target.width as u64 * target.height as u64 * target.rate.0 as u64 > 1920 * 1080 * 30 * target.rate.1.max(1) as u64;
            let preset = match (heavy, encode_threads(encoder)) {
                (true, _) => "ultrafast",
                (_, 6..) => "veryfast",
                _ => "superfast",
            };
            a.extend(["-c:v", "libx265", "-preset", preset, "-tune", "zerolatency", "-profile:v", profile].map(String::from));
            // x265 a ses propres fils ; chaque image clé se décode seule (une destination peut
            // prendre le flux en route).
            a.extend(["-x265-params".into(), format!("log-level=error:open-gop=0:scenecut=0:pools={}", encode_threads(encoder))]);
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

/// La source d'une sortie : son flux vidéo et son flux audio.
pub(super) fn source_of(c: &OutputCfg) -> String {
    if c.source.trim().is_empty() {
        output_flow(&c.id)
    } else {
        c.source.trim().to_string()
    }
}

/// Ce qui part, d'après la source (ou le format maison quand elle n'est pas là) : entrelacé
/// désentrelacé à la cadence des trames, sauf format demandé.
pub(super) fn target_of(c: &OutputCfg, feed: &Video) -> Video {
    match video_of(&c.format) {
        Some(v) => v,
        None if feed.interlaced => Video { rate: (feed.rate.0 * 2, feed.rate.1), interlaced: false, ..*feed },
        None => *feed,
    }
}

/// Une image noire v210.
pub(super) fn black_v210(v: &Video) -> Vec<u8> {
    let stride = strata_mxl::v210_stride(v.width);
    let uyvy: Vec<u8> = (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect();
    let mut line = vec![0u8; stride];
    strata_mxl::uyvy_to_v210(&uyvy, &mut line, v.width as usize);
    line.repeat(v.height as usize)
}

/// Ce qui fait qu'un encodeur donne le même flux : la source, la forme et les débits demandés, le
/// choix d'encodeur. Les sorties qui s'accordent là-dessus (le même programme vers plusieurs
/// plateformes) partagent un encodeur : chacune n'a plus que son envoi.
pub(super) type HubKey = (String, String, u32, u32, String, String);

pub(super) fn hub_key(c: &OutputCfg) -> HubKey {
    (source_of(c), c.format.clone(), c.video_kbps, c.audio_kbps, c.encoder.clone(), c.codec.clone())
}

/// Le canal d'une sortie : le TS de l'encodeur, par morceaux.
pub(super) type TsSender = mpsc::SyncSender<Arc<Vec<u8>>>;

/// Ce qu'un encodeur partagé dit de lui (repris dans l'état de chacune de ses sorties).
#[derive(Clone, Default)]
pub(super) struct HubInfo {
    pub(super) encoder: Option<String>,
    pub(super) gpu: Option<String>,
    pub(super) format: Option<String>,
    pub(super) live: bool,
    pub(super) frames: u64,
    pub(super) fps: f64,
    pub(super) kbps: f64,
    pub(super) audio_missing: u64,
    pub(super) repeats: u64,
    pub(super) drops: u64,
    pub(super) fluidity: Option<crate::hardware::fluidity::Point>,
    pub(super) error: Option<String>,
}

/// Un encodeur et les sorties qui prennent son flux.
pub(super) struct Hub {
    pub(super) key: HubKey,
    /// (id de la sortie, son canal) : le TS de l'encodeur est recopié à chacune.
    pub(super) subs: Mutex<Vec<(String, TsSender)>>,
    pub(super) info: Mutex<HubInfo>,
    /// Plus aucune sortie : l'encodeur s'arrête.
    pub(super) stop: AtomicBool,
    /// Faux une fois son fil terminé (une sortie qui le tenait encore en reprend un autre).
    pub(super) alive: AtomicBool,
}

pub(super) static HUBS: Mutex<Vec<Arc<Hub>>> = Mutex::new(Vec::new());

/// L'encodeur de cette sortie (lancé si aucune sortie pareille ne tourne), la sortie inscrite.
pub(super) fn join_hub(c: &OutputCfg, env: &Env, tx: TsSender) -> Arc<Hub> {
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
pub(super) fn run_output(c: &OutputCfg, env: &Env, stop: &AtomicBool, status: &Mutex<HashMap<String, OutputStatus>>) {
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
pub(super) fn run_hub(hub: &Arc<Hub>, c: &OutputCfg, env: &Env) {
    let _busy = crate::hardware::MediaBusy::hold();
    let set = |f: &dyn Fn(&mut HubInfo)| f(&mut hub.info.lock().unwrap_or_else(|e| e.into_inner()));
    let src = source_of(c);
    // Par `sources::flow_of` : un flux d'appli (`uuid:<id>`) est lu par son identifiant.
    let vid = crate::sources::flow_of(&src);
    let aids: Vec<strata_mxl::Uuid> = env.sounds_of(&src).iter().map(|a| crate::sources::flow_of(a)).collect();
    // Le GPU a refusé (en `auto`) : le processeur pour la vie de cet encodeur.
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
                // Le GPU n'encode pas (pilote, session refusée) : le processeur en `auto`.
                if c.encoder == "auto" && !encoder.starts_with('x') && started.elapsed() < Duration::from_secs(5) {
                    tracing::warn!("sortie réseau {} : {encoder} en échec ({e}), encodée par le processeur", c.name);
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
pub(super) type OutSetter<'a> = &'a dyn Fn(&dyn Fn(&mut HubInfo));

#[allow(clippy::too_many_arguments)]
pub(super) fn feed_encoder(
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
        l.detail(Some(codec_of(c)), Some(&format_name(target)), Some(c.video_kbps));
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
pub(super) fn stereo_of(parts: &[Option<Vec<f32>>], widths: &[usize], n: usize) -> Option<Vec<f32>> {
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
pub(super) fn gone<T>(r: Result<(), mpsc::TrySendError<T>>) -> bool {
    matches!(r, Err(mpsc::TrySendError::Disconnected(_)))
}
