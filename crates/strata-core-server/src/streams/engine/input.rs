//! Les entrées : ffmpeg → flux MXL.
use super::*;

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
pub(super) fn hw_decode(pick: &crate::hardware::gpu_tasks::Pick) -> HwDecode {
    match pick.api {
        "nvenc" => ("cuda".into(), pick.index.map(|i| i.to_string())),
        _ => ("vaapi".into(), pick.node.clone()),
    }
}

/// Le codec vidéo d'une source, d'après ce que ffmpeg en dit (« Video: h264 (High), … »).
pub(super) fn video_codec(lines: &[String]) -> Option<String> {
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
    // Par Gate : le relais web local, ou l'adresse d'origine d'un RTMP.
    if let (false, Some(k)) = (
        c.via.is_empty(),
        match sch {
            "rtmp" => Some("-rtmp_tcurl"),
            "http" | "https" => Some("-http_proxy"),
            _ => None,
        },
    ) {
        a.extend([k.to_string(), c.via.clone()]);
    }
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
pub(super) const JITTER_MS: u64 = 300;

/// La réserve d'images d'une entrée ne dépasse pas cette taille (des images brutes : 5,5 Mo
/// chacune en 1080) : une source qui arrive plus vite que la lecture (un paquet de plusieurs
/// secondes d'un coup, un retard rattrapé) perd ses plus anciennes images au lieu de faire
/// grossir la mémoire sans fin.
pub(super) const RESERVE_BYTES: usize = 384 << 20;

/// Les tampons d'image gardés pour être réutilisés (au-delà, rendus à la mémoire).
pub(super) const SPARE_FRAMES: usize = 4;

/// Le son d'une entrée. ffmpeg remonte cette chaîne en pleine lecture dès que le son de la source
/// change (stéréo et 5.1 d'un programme à l'autre). Demander à `aresample` de partir de zéro
/// (`first_pts=0`) rejouait alors en silence toute la durée écoulée ; un son abîmé par des paquets
/// perdus suffisait aussi.
/// Chaque départ de la chaîne écrit donc son instant à la place de ses deux premiers
/// échantillons (`MARK`, les secondes, le reste en échantillons), et `Sound` range ce qui suit.
pub(super) const SOUND_CHAIN: &str = "aresample=async=1000,aformat=sample_fmts=dblp:sample_rates=48000:channel_layouts=stereo,\
aeval=if(gt(n\\,1)\\,val(0)\\,if(n\\,round((t-floor(t+1e-6))*48000)\\,-1e9))|if(n\\,val(1)\\,floor(t+1e-6)):c=same";
/// Le premier échantillon d'un départ de `SOUND_CHAIN` : aucun son n'a cette valeur.
pub(super) const MARK: f32 = -1e9;

/// Le son décodé (stéréo entrelacée), repéré par sa position depuis le début de la lecture : le
/// son de chaque image se retrouve à coup sûr, même arrivé en retard, coupé ou en trop.
#[derive(Default)]
pub(super) struct Sound {
    pub(super) q: std::collections::VecDeque<f32>,
    /// La position du premier échantillon gardé.
    pub(super) start: u64,
    /// Un repère de départ dont la suite n'est pas encore arrivée.
    pub(super) mark: Vec<f32>,
    /// Ce qu'un départ recouvre de ce qui est déjà là : sauté.
    pub(super) skip: u64,
}

impl Sound {
    /// Plus de 10 s d'avance sur l'image (une image qui ne vient plus) : le plus ancien est jeté.
    pub(super) const MAX: usize = 10 * 48_000 * 2;

    /// Le son tel que `SOUND_CHAIN` le rend, avec ses repères de départ.
    pub(super) fn push(&mut self, pcm: impl Iterator<Item = f32>) {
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

    pub(super) fn put(&mut self, x: f32) {
        if self.skip > 0 {
            self.skip -= 1;
        } else {
            self.q.push_back(x);
        }
    }

    /// La suite arrive à la position `at` : du silence jusque-là, ou ce qui recouvre est sauté.
    pub(super) fn jump(&mut self, at: i64) {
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

    pub(super) fn trim(&mut self) {
        if self.q.len() > Self::MAX {
            let extra = self.q.len() - Self::MAX;
            self.q.drain(..extra);
            self.start += extra as u64;
        }
    }

    /// La position qui suit le dernier échantillon arrivé.
    pub(super) fn end(&self) -> u64 {
        self.start + self.q.len() as u64
    }

    /// Le son de `a..b` : ce qui précède est jeté (son image est passée) ; ce qui n'est pas là
    /// (pas encore arrivé, ou jeté) est du silence.
    pub(super) fn take(&mut self, a: u64, b: u64) -> Vec<f32> {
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

/// Les images sans relance après lesquelles une réception est dite stable : ce qui relance la
/// lecture au départ (format, programme, EPG de la source) se décide dans la première seconde.
pub(super) const SETTLED: Duration = Duration::from_secs(4);

pub(super) fn run_input(c: &InputCfg, env: &Env, stop: &AtomicBool, status: &Mutex<HashMap<String, InputStatus>>) {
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
        match crate::streams::fanout::Fanout::start(c.relay_port, &c.name) {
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
            crate::streams::fanout::Fanout::start(p, &c.name).map_err(|e| tracing::warn!("entrée réseau {} : pas de relais d'aperçu ({e})", c.name)).ok()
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
    let via_core = crate::streams::srt::local_url(&c.id).map(|url| {
        let mut x = c.clone();
        x.url = url;
        x.opts = crate::streams::ProtoOpts { buffer_kb: c.opts.buffer_kb, timeout_s: c.opts.timeout_s, ..Default::default() };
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
    let epg: Arc<Mutex<Option<crate::streams::epg::Epg>>> = Arc::new(Mutex::new(None));
    let hls = matches!(scheme(&c.url), Some("http" | "https")) && c.url.contains(".m3u8");
    let page = crate::streams::web::is_page(&c.url);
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
            match crate::streams::hls::variants(&c.url, &c.via) {
                Ok(list) => crate::streams::hls::pick(&list, &c.opts.hls_variant),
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
        let epg_fifo = if want_epg { env.hls_dir.parent().and_then(|d| crate::streams::epg::fifo(d, &c.id)) } else { None };
        let epg_stop = Arc::new(AtomicBool::new(false));
        let epg_thread = epg_fifo.clone().map(|f| {
            let (e, st) = (epg.clone(), epg_stop.clone());
            std::thread::spawn(move || crate::streams::epg::follow(&f, e, st))
        });
        // Un direct YouTube : la page lue par yt-dlp à chaque départ (l'adresse du flux expire).
        let mut args = input_args(c, &v, audio, hw.as_ref(), program, epg_fifo.as_deref());
        let mut piped: Option<std::process::Child> = None;
        // Une source en segments : téléchargée à part, en avance (voir `reserve`). Ce qu'il faut
        // à ffmpeg avant `-i`, et l'adresse du playlist.
        let mut fetch: Option<(Vec<String>, String)> = hls.then(|| {
            let proxy = if c.via.is_empty() { Vec::new() } else { vec!["-http_proxy".to_string(), c.via.clone()] };
            (proxy, c.url.clone())
        });
        if page {
            let y = crate::streams::StreamsConfig::load(&data_dir).youtube;
            match crate::streams::web::resolve(&data_dir, &c.url, &y, stop) {
                Ok(src) if src != crate::streams::web::Source::Piped && crate::streams::web::input(&src).1.contains(".m3u8") => {
                    fetch = Some(crate::streams::web::input(&src))
                }
                Ok(src) => {
                    let (pre, url) = crate::streams::web::input(&src);
                    let mut cc = c.clone();
                    cc.url = url;
                    args = input_args(&cc, &v, audio, hw.as_ref(), program, epg_fifo.as_deref());
                    // Les en-têtes de la page (ou le format du tube) juste avant `-i`.
                    if let Some(i) = args.iter().position(|a| a == "-i") {
                        args.splice(i..i, pre);
                    }
                    if src == crate::streams::web::Source::Piped {
                        // yt-dlp livre par paquets (un segment entier d'un coup) : le décodeur lit
                        // à la cadence de la source, pas d'un trait à chaque paquet puis rien.
                        if let Some(i) = args.iter().position(|a| a == "-i") {
                            args.insert(i, "-re".into());
                        }
                        match crate::streams::web::pipe_command(&data_dir, &c.url, &y).spawn() {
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
                    let bot = why == crate::streams::web::BOT || why == crate::streams::web::BOT_COOKIES;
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
            match ffmpeg::fetcher(&crate::streams::reserve::fetch_args(&pre, &url, c.opts.timeout_s, program)) {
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
        let mut reserve: Option<Arc<crate::streams::reserve::Reserve>> = None;
        let pipe_threads: Vec<std::thread::JoinHandle<()>> = match (piped.as_mut().and_then(|ch| ch.stdout.take()), p.child.stdin.take()) {
            (Some(from), Some(to)) if fetched => {
                let (r, threads) = crate::streams::reserve::run(from, to);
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
        // Le lecteur attend peut-être de rendre une image que plus personne ne prend.
        drop(rx);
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
