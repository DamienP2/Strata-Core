//! Les flux réseau du serveur, tenus par le Core (Réglages › Flux réseau) :
//!
//! - **Entrées** (SRT, RTMP, RTSP, HLS, UDP/RTP en TS, RIST, directs YouTube lus par yt-dlp) : décodées par ffmpeg, écrites en MXL
//!   (`stream-in/<id>` : l'image en v210 ; `stream-in/<id>/audio` : le son, float32 48 kHz). Les
//!   applis les lisent comme une entrée SDI. Le flux d'origine est aussi remis tel quel en local
//!   (TS sur `tcp://127.0.0.1:<port>`, une copie pour chaque appli) pour une appli qui enregistre
//!   ou relaie sans décoder.
//! - **Destinations** (les sorties) : chacune indépendante. Le Core lit un flux MXL (celui qu'une
//!   appli écrit, `stream-out/<id>`, ou une entrée du serveur), l'encode (GPU si possible) et
//!   l'envoie à une adresse (RTMP(S), SRT, UDP, RIST, HLS ou lecteur HTML5 servis par le Core).
//!   Du noir et du silence quand rien n'arrive. Une appli qui veut le même flux à plusieurs
//!   endroits déclare plusieurs destinations.
//!
//! Les réglages sont dans `streams.json` (droits 0600 : les clés de diffusion).
pub mod api;
pub mod engine;
pub mod epg;
pub mod fanout;
pub mod ffmpeg;
pub mod hls;
pub mod live;
pub mod reserve;
pub mod srt;
pub mod tap;
pub mod web;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Une entrée réseau.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct InputCfg {
    /// `[a-z0-9-]`, stable : il fait l'identifiant MXL.
    pub id: String,
    pub name: String,
    /// `srt://…`, `rtmp://…`, `rtsp://…`, `https://…/index.m3u8`, `udp://@239.1.1.1:5000`.
    /// RTMP sur `0.0.0.0` : le Core attend qu'on lui pousse le flux.
    pub url: String,
    pub enabled: bool,
    /// Ancien réglage (format imposé à l'écriture), ignoré : la source est toujours écrite en MXL
    /// dans son format d'origine (sa taille, sa cadence, son balayage).
    #[serde(skip_serializing)]
    pub format: String,
    /// Le flux d'origine remis en local (`tcp://127.0.0.1:<relay_port>`, en TS, à chaque appli qui
    /// s'y connecte) : toujours (une
    /// appli enregistre ou relaie une entrée réseau telle qu'elle est reçue, sans la décoder).
    /// Gardé dans le fichier pour les anciennes versions ; mis à vrai au chargement.
    pub relay: bool,
    /// Son port (donné par le Core quand il manque).
    pub relay_port: u16,
    /// Le port de son aperçu 540p (donné par le Core, pas un réglage) : sorti du même ffmpeg que
    /// le relais, avec les mêmes horodatages. 0 : pas d'aperçu.
    #[serde(skip)]
    pub proxy_port: u16,
    /// Les réglages propres au protocole.
    pub opts: ProtoOpts,
    /// Ses plafonds (gardés avec la source, dans `source-meta.json`) : remis à chaque mise en
    /// accord ; un changement relance la réception.
    #[serde(skip)]
    pub limits: crate::sources::meta::Limits,
    /// Elle passe par Strata Gate (l'adresse et le port sont alors ceux de Gate).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate: Option<ByGate>,
    /// Par Gate (`gate::local`) : le relais web local, ou l'adresse RTMP d'origine.
    #[serde(skip)]
    pub via: String,
}

/// Une entrée par Gate : lequel, et au bout de combien d'heures elle se ferme (0 : jamais).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ByGate {
    pub id: String,
    pub hours: u32,
}

/// Les réglages propres à chaque protocole (passés à ffmpeg en options, jamais dans l'adresse).
/// Vide ou 0 : la valeur par défaut.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProtoOpts {
    /// SRT : caller, listener, rendezvous.
    pub srt_mode: String,
    /// SRT : latence (ms ; 120 par défaut).
    pub srt_latency_ms: u32,
    /// SRT : phrase de chiffrement (10 à 79 caractères).
    pub srt_passphrase: String,
    /// SRT : longueur de la clé (16, 24, 32 octets).
    pub srt_key_len: u8,
    /// SRT : identifiant de flux (en sortie : la clé de la destination s'il est vide).
    pub srt_stream_id: String,
    /// RTSP : tcp, udp, http.
    pub rtsp_transport: String,
    /// RTMP : écoute (on pousse le flux vers le Core) ; sinon d'après l'adresse (0.0.0.0).
    pub rtmp_listen: bool,
    /// UDP, RTP, RIST : l'adresse locale (interface) pour le multicast.
    pub local_address: String,
    /// UDP, RTP : les sources acceptées (multicast SSM), séparées par des virgules.
    pub sources: String,
    /// UDP, RTP (sortie) : TTL du multicast.
    pub ttl: u8,
    /// UDP, RTP : tampon de réception (Ko).
    pub buffer_kb: u32,
    /// RIST : simple, main, advanced.
    pub rist_profile: String,
    /// RIST : tampon de reprise (ms).
    pub rist_buffer_ms: u32,
    /// RIST : secret (profil main), et chiffrement (128 ou 256).
    pub rist_secret: String,
    pub rist_encryption: u16,
    /// HLS (sortie) : durée d'un segment (s) et segments dans la liste.
    pub hls_segment_s: u8,
    pub hls_list_size: u8,
    /// Délai sans données avant d'abandonner et de réessayer (s ; 10 par défaut).
    pub timeout_s: u32,
    /// HLS (entrée) : la variante reçue, son rang dans le master playlist ; vide : celle au plus
    /// haut débit.
    pub hls_variant: String,
}

impl ProtoOpts {
    /// Vérifie les valeurs (le nom du flux pour les messages).
    pub fn check(&mut self, name: &str) -> Result<(), String> {
        let clean = |s: &mut String| *s = s.trim().to_string();
        for s in [
            &mut self.srt_mode,
            &mut self.srt_passphrase,
            &mut self.srt_stream_id,
            &mut self.rtsp_transport,
            &mut self.local_address,
            &mut self.sources,
            &mut self.rist_profile,
            &mut self.rist_secret,
        ] {
            clean(s);
        }
        let bad = |what: &str| Err(format!("{name}: {what}"));
        if !["", "caller", "listener", "rendezvous"].contains(&self.srt_mode.as_str()) {
            return bad("the SRT mode is caller, listener or rendezvous");
        }
        if !self.srt_passphrase.is_empty() && !(10..=79).contains(&self.srt_passphrase.chars().count()) {
            return bad("the SRT passphrase has 10 to 79 characters");
        }
        if ![0, 16, 24, 32].contains(&self.srt_key_len) {
            return bad("the SRT key length is 16, 24 or 32");
        }
        if !["", "tcp", "udp", "http"].contains(&self.rtsp_transport.as_str()) {
            return bad("the RTSP transport is tcp, udp or http");
        }
        if !self.local_address.is_empty() && self.local_address.parse::<std::net::Ipv4Addr>().is_err() {
            return bad("the local address is an IPv4 address of this server");
        }
        if self.sources.split(',').map(str::trim).filter(|x| !x.is_empty()).any(|x| x.parse::<std::net::Ipv4Addr>().is_err()) {
            return bad("the sources are IPv4 addresses separated by commas");
        }
        if !["", "simple", "main", "advanced"].contains(&self.rist_profile.as_str()) {
            return bad("the RIST profile is simple, main or advanced");
        }
        if ![0, 128, 256].contains(&self.rist_encryption) {
            return bad("the RIST encryption is 128 or 256");
        }
        if self.text().any(|s| s.chars().any(char::is_control)) {
            return bad("no control characters");
        }
        self.srt_latency_ms = self.srt_latency_ms.min(10_000);
        self.rist_buffer_ms = self.rist_buffer_ms.min(30_000);
        self.buffer_kb = self.buffer_kb.min(512 * 1024);
        self.timeout_s = self.timeout_s.min(600);
        self.hls_segment_s = self.hls_segment_s.min(30);
        self.hls_list_size = self.hls_list_size.min(60);
        Ok(())
    }

    fn text(&self) -> impl Iterator<Item = &String> {
        [
            &self.srt_mode,
            &self.srt_passphrase,
            &self.srt_stream_id,
            &self.rtsp_transport,
            &self.local_address,
            &self.sources,
            &self.rist_profile,
            &self.rist_secret,
        ]
        .into_iter()
    }

    /// Les secrets, à masquer quand on les montre.
    pub fn mask(&mut self, mask: &str) {
        for s in [&mut self.srt_passphrase, &mut self.rist_secret] {
            if !s.is_empty() {
                *s = mask.into();
            }
        }
    }

    /// Les secrets masqués reprennent leur valeur gardée.
    pub fn keep(&mut self, old: Option<&ProtoOpts>, mask: &str) {
        if self.srt_passphrase == mask {
            self.srt_passphrase = old.map(|o| o.srt_passphrase.clone()).unwrap_or_default();
        }
        if self.rist_secret == mask {
            self.rist_secret = old.map(|o| o.rist_secret.clone()).unwrap_or_default();
        }
    }
}

/// Où part une sortie (pour le moteur ; l'ancien format des réglages en avait plusieurs).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Destination {
    pub id: String,
    pub name: String,
    /// `rtmp://a.rtmp.youtube.com/live2`, `srt://cdn:9000`, `udp://239.1.1.1:5000`, ou `hls`.
    pub url: String,
    /// La clé de diffusion (ajoutée à l'URL RTMP, `streamid` en SRT).
    pub key: String,
    pub enabled: bool,
    /// Les réglages propres au protocole.
    pub opts: ProtoOpts,
}

/// Une sortie réseau (une destination, dans l'interface) : ce qu'elle envoie, comment c'est
/// encodé, où ça part.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputCfg {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Ce qui part : un flux du serveur (`stream-in/<id>`, `sdi/<carte>/<n>`, `2110/<flux>`), choisi
    /// dans le Core ou donné par le plugin réservé quand il la lance ; vide : du noir (réservée à un
    /// plugin : elle attend).
    pub source: String,
    /// La vidéo envoyée (« 1080p50 », « 720p50 ») ; vide : celle de la source (entrelacé
    /// désentrelacé).
    pub format: String,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    /// `auto` (GPU si possible), `nvenc`, `vaapi`, `x264` (le processeur, quel que soit le codec).
    pub encoder: String,
    /// `h264`, `hevc` ou `hevc10` (10 bits). HLS et HTML5 : toujours `h264` (les navigateurs).
    pub codec: String,
    /// `rtmp://a.rtmp.youtube.com/live2`, `srt://cdn:9000`, `udp://239.1.1.1:5000`, `hls`, `html5`.
    pub url: String,
    /// La clé de diffusion (ajoutée à l'URL RTMP, `streamid` en SRT).
    pub key: String,
    /// Les réglages propres au protocole.
    pub opts: ProtoOpts,
    /// HTML5 : l'adresse de la page, `/output/<path>` (lettres, chiffres, - ou _, en parties
    /// séparées par /) ; vide : l'identifiant.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// HTML5 : le fond de la page (couleur CSS) ; vide : transparent.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub background: String,
    /// L'ancien format (plusieurs destinations par sortie) : lu, puis découpé en sorties.
    #[serde(skip_serializing)]
    pub destinations: Vec<Destination>,
    /// Le plugin à qui elle est réservée (lui seul la lance et l'arrête) ; vide : elle envoie
    /// `source`, choisie dans le Core.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plugin: String,
    /// Ancien : le plugin qui l'avait déclarée lui-même. Lu une fois au démarrage (devient `plugin`).
    #[serde(skip_serializing)]
    pub app: Option<String>,
}

impl Default for OutputCfg {
    fn default() -> Self {
        OutputCfg {
            id: String::new(),
            name: String::new(),
            enabled: true,
            source: String::new(),
            format: String::new(),
            video_kbps: 6000,
            audio_kbps: 192,
            encoder: "auto".into(),
            codec: "h264".into(),
            url: String::new(),
            key: String::new(),
            opts: ProtoOpts::default(),
            path: String::new(),
            background: String::new(),
            destinations: Vec::new(),
            plugin: String::new(),
            app: None,
        }
    }
}

impl OutputCfg {
    pub fn hevc(&self) -> bool {
        self.codec.starts_with("hevc")
    }

    pub fn ten_bits(&self) -> bool {
        self.codec == "hevc10"
    }

    /// Où elle part, pour le moteur.
    pub fn target(&self) -> Destination {
        Destination { id: "d1".into(), name: self.name.clone(), url: self.url.clone(), key: self.key.clone(), enabled: true, opts: self.opts.clone() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StreamsConfig {
    pub inputs: Vec<InputCfg>,
    pub outputs: Vec<OutputCfg>,
    /// Les réglages des directs YouTube (cookies, client, proxy).
    #[serde(default)]
    pub youtube: web::Youtube,
}

/// Les réglages lus, par fichier, et le tampon du fichier (date, taille, inode) quand ils l'ont été.
type Cache = std::collections::HashMap<PathBuf, (Option<(std::time::SystemTime, u64, u64)>, Result<StreamsConfig, String>)>;
static CACHE: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);

/// Le premier port du relais local des entrées.
pub const RELAY_BASE: u16 = 20000;

impl StreamsConfig {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("streams.json")
    }

    /// Les réglages ; illisibles : vides (voir `try_load`).
    pub fn load(data_dir: &Path) -> StreamsConfig {
        Self::try_load(data_dir).unwrap_or_default()
    }

    /// Les réglages, gardés tant que le fichier ne change pas (lus à chaque requête des pages et
    /// des applis, jusqu'aux segments HLS) ; absent : vides ; illisible : l'erreur (au journal
    /// une fois), pour que rien ne soit arrêté sur un fichier cassé.
    pub fn try_load(data_dir: &Path) -> Result<StreamsConfig, String> {
        use std::os::unix::fs::MetadataExt;
        let path = Self::path(data_dir);
        // Chaque écriture est un nouveau fichier (renommé) : son inode change aussi.
        let stamp = std::fs::metadata(&path).ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), m.ino()));
        if let Some((at, c)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).get(&path) {
            if *at == stamp {
                return c.clone();
            }
        }
        let read: Result<StreamsConfig, String> = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(StreamsConfig::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display())),
        };
        let c = read.map(|mut c| {
            c.split_old_outputs();
            // Une entrée d'avant le relais systématique : son relais et son port, gardés (écrits
            // si personne n'écrit le fichier à ce moment ; sinon celui qui l'écrit les garde).
            if c.give_relays() {
                if let Ok(_w) = write_lock_try() {
                    let _ = c.save(data_dir);
                }
            }
            c
        });
        if let Err(e) = &c {
            tracing::error!("réglages des flux réseau illisibles, rien n'est changé : {e}");
        }
        // Gardé sous le tampon lu avant (un fichier réécrit entre-temps sera relu).
        CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(path, (stamp, c.clone()));
        c
    }

    /// Chaque entrée remet son flux d'origine en local, sur un port à elle (les suivants libres à
    /// partir de `RELAY_BASE`, un sur deux). Vrai si quelque chose a changé.
    pub fn give_relays(&mut self) -> bool {
        let mut changed = false;
        let mut ports: std::collections::HashSet<u16> = self.inputs.iter().map(|i| i.relay_port).filter(|p| *p != 0).collect();
        let mut next = RELAY_BASE;
        for i in &mut self.inputs {
            if !i.relay {
                i.relay = true;
                changed = true;
            }
            if i.relay_port == 0 {
                while ports.contains(&next) {
                    next += 2;
                }
                i.relay_port = next;
                ports.insert(next);
                changed = true;
            }
        }
        changed
    }

    /// L'ancien format : une sortie à plusieurs destinations devient une sortie par destination
    /// (la première garde l'identifiant, les autres `<sortie>-<destination>` et envoient le même
    /// flux : celui que l'appli écrit pour la première).
    pub fn split_old_outputs(&mut self) {
        let mut out = Vec::with_capacity(self.outputs.len());
        for mut o in std::mem::take(&mut self.outputs) {
            let old = std::mem::take(&mut o.destinations);
            if !o.url.is_empty() || old.is_empty() {
                out.push(o);
                continue;
            }
            let many = old.len() > 1;
            for (n, d) in old.into_iter().enumerate() {
                let mut x = o.clone();
                if n > 0 {
                    let tail: String = if d.id.is_empty() { format!("{}", n + 1) } else { d.id.to_ascii_lowercase() };
                    x.id = format!("{}-{}", o.id, tail);
                    if x.source.trim().is_empty() {
                        x.source = output_flow(&o.id);
                    }
                }
                if many {
                    let what = if d.name.is_empty() { d.url.split("://").next().unwrap_or("").to_uppercase() } else { d.name.clone() };
                    x.name = format!("{} · {}", o.name, what);
                }
                x.enabled = o.enabled && d.enabled;
                (x.url, x.key, x.opts) = (d.url, d.key, d.opts);
                out.push(x);
            }
        }
        self.outputs = out;
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let p = Self::path(data_dir);
        // Atomique, un fichier temporaire par écriture, mis sur le disque avant le renommage.
        let done = strata_core::files::write_json(&p, self, true).map_err(|e| format!("cannot write {}: {e}", p.display()));
        if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            c.remove(&p);
        }
        done
    }

    /// Vérifie et complète : identifiants, noms, ports du relais (uniques).
    pub fn check(&mut self) -> Result<(), String> {
        self.split_old_outputs();
        let valid_id = |id: &str| !id.is_empty() && id.len() <= 48 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        let mut ids = std::collections::HashSet::new();
        let mut ports = std::collections::HashSet::new();
        for i in &mut self.inputs {
            i.id = i.id.trim().to_ascii_lowercase();
            i.name = i.name.trim().to_string();
            i.url = i.url.trim().to_string();
            if !valid_id(&i.id) || !ids.insert(format!("in/{}", i.id)) {
                return Err(format!("input {:?}: give it a unique id (a-z, 0-9, -)", i.id));
            }
            if i.name.is_empty() {
                i.name = i.id.clone();
            }
            if scheme(&i.url).is_none() {
                return Err(format!("{}: not a stream address (srt://, rtmp://, rtsp://, http(s)://, udp://, rtp://, rist://)", i.name));
            }
            let label = i.name.clone();
            i.opts.check(&label)?;
            if i.relay_port != 0 && !ports.insert(i.relay_port) {
                return Err(format!("{}: relay port {} is already used", i.name, i.relay_port));
            }
        }
        crate::gate::check(&self.inputs)?;
        let mut paths = std::collections::HashSet::new();
        for o in &mut self.outputs {
            o.id = o.id.trim().to_ascii_lowercase();
            o.name = o.name.trim().to_string();
            if !valid_id(&o.id) || !ids.insert(format!("out/{}", o.id)) {
                return Err(format!("output {:?}: give it a unique id (a-z, 0-9, -)", o.id));
            }
            if o.name.is_empty() {
                o.name = o.id.clone();
            }
            if !o.format.trim().is_empty() && crate::hardware::parse_format(&o.format).is_none_or(|f| f.3) {
                return Err(format!("{}: {} is not a progressive format (1080p50, 720p50…)", o.name, o.format));
            }
            if !["auto", "nvenc", "vaapi", "x264"].contains(&o.encoder.as_str()) {
                o.encoder = "auto".into();
            }
            o.video_kbps = o.video_kbps.clamp(300, 100_000);
            o.audio_kbps = o.audio_kbps.clamp(32, 512);
            o.url = o.url.trim().to_string();
            o.key = o.key.trim().to_string();
            if !matches!(o.url.as_str(), "hls" | "html5") && !matches!(scheme(&o.url), Some("rtmp" | "rtmps" | "srt" | "udp" | "rtp" | "rist")) {
                return Err(format!("{}: {} is not a destination (rtmp://, rtmps://, srt://, udp://, rtp://, rist://, hls or html5)", o.name, o.url));
            }
            if !["h264", "hevc", "hevc10"].contains(&o.codec.as_str()) || matches!(o.url.as_str(), "hls" | "html5") {
                o.codec = "h264".into();
            }
            let label = o.name.clone();
            o.opts.check(&label)?;
            if o.url == "html5" {
                o.path = o.path.trim().trim_matches('/').to_string();
                if o.path.is_empty() {
                    o.path = o.id.clone();
                }
                let ok =
                    o.path.len() <= 128 && o.path.split('/').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
                if !ok {
                    return Err(format!("{}: HTML5 output address: letters, digits, - or _ only", o.name));
                }
                if !paths.insert(o.path.to_ascii_lowercase()) {
                    return Err(format!("{}: HTML5 output address already used: `{}`", o.name, o.path));
                }
                o.background = o.background.trim().to_string();
                if o.background.len() > 64 || o.background.chars().any(|c| !(c.is_ascii_alphanumeric() || "#(),.% ".contains(c))) {
                    return Err(format!("{}: the background is a CSS colour (#000000, transparent…)", o.name));
                }
            } else {
                o.path.clear();
                o.background.clear();
            }
        }
        // Chaque entrée remet son flux d'origine en local ; celles sans port : les suivants libres.
        self.give_relays();
        Ok(())
    }
}

/// Tient les flux réseau en accord avec leurs réglages (bloquant).
pub fn reconcile(s: &crate::state::AppState) {
    // yt-dlp (directs YouTube) gardé à jour, une fois lancé pour toute la vie du Core.
    static YTDLP: std::sync::Once = std::sync::Once::new();
    YTDLP.call_once(|| web::keep_updated(s.data_dir.clone()));
    // Coupés (Réglages › Fonctions) : rien ne tourne.
    let mut cfg = if s.features.on(crate::features::STREAMS) {
        // Un fichier illisible n'arrête rien : ce qui tourne continue tel quel.
        match StreamsConfig::try_load(&s.data_dir) {
            Ok(c) => c,
            Err(_) => return,
        }
    } else {
        StreamsConfig::default()
    };
    // La règle d'activation (`flows::rule`) : une sortie sans source envoie du noir (elle lit son
    // propre flux, que personne n'écrit) ; réservée à un plugin, elle attend qu'il la lance.
    for o in &mut cfg.outputs {
        o.enabled = crate::flows::rule::output_runs(o.enabled, &o.source, &o.plugin);
        if o.source.trim().is_empty() {
            o.source = output_flow(&o.id);
        }
    }
    let given = crate::sources::meta::load(&s.data_dir);
    for i in &mut cfg.inputs {
        i.limits = given.get(&format!("stream-in/{}", i.id)).map(|m| m.limits.clone()).unwrap_or_default();
        // Son aperçu, à côté de son relais (les applis le recopient au lieu de refaire le leur).
        i.proxy_port = if i.relay && i.relay_port != 0 { s.relays.proxy_port(&s.data_dir, &format!("stream-in/{}", i.id)).unwrap_or(0) } else { 0 };
    }
    // Celles qui passent par Gate : une adresse locale, que la liaison porte.
    crate::gate::local(s, &mut cfg.inputs);
    // Les entrées SRT reçues par le Core (libsrt), ffmpeg les lit sur un port local.
    let srt_inputs: Vec<(String, srt::Params, String, String)> = if srt::available() {
        cfg.inputs
            .iter()
            .filter(|i| i.enabled)
            .filter_map(|i| Some((i.id.clone(), srt::params_of(i)?, i.name.clone(), format!("stream-in/{}", i.id))))
            .collect()
    } else {
        Vec::new()
    };
    // Le flux d'origine des entrées multicast et SRT, pour les applis qui analysent le transport.
    tap::keep(
        cfg.inputs
            .iter()
            .filter(|i| i.enabled)
            .filter_map(|i| {
                let key = format!("stream-in/{}", i.id);
                let feed = match tap::group_of(i) {
                    Some(g) => tap::Feed::Group(g),
                    None if srt_inputs.iter().any(|(id, ..)| *id == i.id) => tap::Feed::Pushed,
                    None => return None,
                };
                Some((key.clone(), feed, s.relays.raw_port(&s.data_dir, &key)?))
            })
            .collect(),
    );
    srt::keep(srt_inputs);
    let mxl = match s.mxl.get() {
        Some(Ok(m)) => Ok(m.clone()),
        Some(Err(e)) => Err(e.clone()),
        None => Err("not opened yet".to_string()),
    };
    let hw = crate::hardware::HardwareConfig::load(&s.data_dir);
    let env = mxl.map(|mxl| engine::Env {
        mxl,
        idle: hw.idle_video(),
        sounds: hw.received_sounds(),
        hls_dir: s.data_dir.join("streams").join("hls"),
        live: s.streams.live.clone(),
    });
    s.streams.reconcile(&cfg, env);
}

/// Une entrée que le Core attend (l'émetteur se connecte à lui) : SRT en écoute (ou en
/// rendez-vous), RTMP poussé, UDP / RTP / RIST sur une adresse qui n'est pas un groupe multicast.
/// Le Core ne peut pas la mettre en veille : l'émetteur échouerait.
pub fn listens(i: &InputCfg) -> bool {
    let url = i.url.trim();
    let host = url.split_once("://").map_or("", |x| x.1).trim_start_matches('@');
    let host = host.split(['/', '?']).next().unwrap_or("");
    let ip = host.rsplit_once(':').map_or(host, |x| x.0).trim_matches(['[', ']']);
    match scheme(url) {
        Some("srt") => srt::params_of(i).is_some_and(|p| p.mode != srt::Mode::Caller),
        Some("rtmp" | "rtmps") => i.opts.rtmp_listen || ip.is_empty() || ip == "0.0.0.0",
        Some("udp" | "rtp" | "rist") => !ip.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_multicast()),
        _ => false,
    }
}

/// Le protocole d'une adresse (`srt`, `rtmp`, `https`…), s'il est connu.
pub fn scheme(url: &str) -> Option<&'static str> {
    let s = url.split_once("://")?.0.to_ascii_lowercase();
    ["srt", "rtmp", "rtmps", "rtsp", "rtsps", "http", "https", "udp", "rtp", "rist"].into_iter().find(|k| *k == s)
}

/// Les noms des flux MXL.
pub fn input_flow(id: &str) -> String {
    format!("stream-in/{id}")
}

pub fn output_flow(id: &str) -> String {
    format!("stream-out/{id}")
}

/// Le flux audio qui va avec un flux vidéo.
pub fn audio_of(flow: &str) -> String {
    format!("{flow}/audio")
}

/// Une seule écriture de `streams.json` à la fois (la page, les applis) : relu, changé, écrit
/// sous ce verrou.
pub fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Le verrou d'écriture s'il est libre (une lecture ne l'attend jamais : celui qui le tient peut
/// être en train de lire).
fn write_lock_try() -> Result<std::sync::MutexGuard<'static, ()>, ()> {
    match WRITE.try_lock() {
        Ok(g) => Ok(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Ok(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => Err(()),
    }
}

/// Une adresse de flux pour le journal : sans identifiants ni paramètres (mot de passe RTSP,
/// `passphrase` SRT, clé de diffusion).
pub fn redacted(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    // Les identifiants sont avant l'hôte (`user:pass@host`), jamais dans le chemin (le `@` d'une
    // chaîne YouTube, `/@chaine/live`, y reste).
    let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let rest = match rest[..auth_end].rfind('@') {
        Some(i) => &rest[i + 1..],
        None => rest,
    };
    let (host, has_query) = match rest.split_once('?') {
        Some((h, _)) => (h, true),
        None => (rest, false),
    };
    // Le chemin d'une adresse RTMP porte la clé : seul le premier segment reste.
    let host = if scheme.starts_with("rtmp") { host.split('/').take(2).collect::<Vec<_>>().join("/") } else { host.to_string() };
    let sep = if scheme.is_empty() { "" } else { "://" };
    format!("{scheme}{sep}{host}{}", if has_query { "?…" } else { "" })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_inputs_the_core_waits_for() {
        let i = |url: &str| super::InputCfg { id: "a".into(), url: url.into(), ..Default::default() };
        for url in [
            "srt://:9000",
            "srt://0.0.0.0:9000",
            "srt://1.2.3.4:9000?mode=listener",
            "rtmp://0.0.0.0:1935/live/a",
            "rtmp://@:1935/live/a",
            "udp://@:5000",
            "rtp://0.0.0.0:5004",
        ] {
            assert!(super::listens(&i(url)), "{url}");
        }
        for url in ["srt://1.2.3.4:9000", "rtmp://a.rtmp.youtube.com/live2/x", "udp://@239.1.1.1:5000", "https://x/index.m3u8", "rtsp://cam/1"] {
            assert!(!super::listens(&i(url)), "{url}");
        }
        let mut pushed = i("rtmp://10.0.0.1:1935/live/a");
        pushed.opts.rtmp_listen = true;
        assert!(super::listens(&pushed));
    }

    #[test]
    fn settings_are_kept_until_the_file_changes_and_a_broken_file_stops_nothing() {
        let dir = std::env::temp_dir().join(format!("strata-streams-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::StreamsConfig::try_load(&dir).unwrap(), super::StreamsConfig::default());
        let mut c = super::StreamsConfig::default();
        c.inputs.push(super::InputCfg { id: "a".into(), name: "A".into(), url: "srt://1.2.3.4:9000".into(), ..Default::default() });
        c.save(&dir).unwrap();
        let read = super::StreamsConfig::load(&dir);
        assert_eq!(read.inputs.len(), 1);
        // Le relais donné au chargement.
        assert!(read.inputs[0].relay && read.inputs[0].relay_port != 0);
        c.inputs.push(super::InputCfg { id: "b".into(), name: "B".into(), url: "srt://1.2.3.4:9002".into(), ..Default::default() });
        c.save(&dir).unwrap();
        assert_eq!(super::StreamsConfig::load(&dir).inputs.len(), 2);
        std::fs::write(super::StreamsConfig::path(&dir), b"{ broken").unwrap();
        assert!(super::StreamsConfig::try_load(&dir).is_err());
        assert_eq!(super::StreamsConfig::load(&dir), super::StreamsConfig::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn addresses_for_the_journal() {
        assert_eq!(redacted("rtsp://user:secret@cam.local/stream"), "rtsp://cam.local/stream");
        assert_eq!(redacted("srt://10.0.0.1:9000?passphrase=abc"), "srt://10.0.0.1:9000?…");
        assert_eq!(redacted("rtmp://a.rtmp.youtube.com/live2/KEY"), "rtmp://a.rtmp.youtube.com/live2");
        assert_eq!(redacted("https://www.youtube.com/@chaine/live"), "https://www.youtube.com/@chaine/live");
        assert_eq!(redacted("https://www.youtube.com/watch?v=abc"), "https://www.youtube.com/watch?…");
    }

    #[test]
    fn settings_are_checked_and_completed() {
        let mut c = StreamsConfig {
            inputs: vec![
                InputCfg { id: "Studio-A".into(), url: "srt://10.0.0.1:9000".into(), enabled: true, relay: true, ..Default::default() },
                InputCfg { id: "cam2".into(), url: "rtmp://0.0.0.0:1935/live/cam2".into(), relay: true, ..Default::default() },
            ],
            outputs: vec![OutputCfg {
                id: "prog".into(),
                name: "Prog".into(),
                video_kbps: 50,
                encoder: "quantum".into(),
                // L'ancien format, découpé : une sortie par destination.
                destinations: vec![
                    Destination { url: "rtmp://a.rtmp.youtube.com/live2".into(), key: " abcd ".into(), enabled: true, ..Default::default() },
                    Destination { id: "web".into(), name: "Web".into(), url: "hls".into(), enabled: false, ..Default::default() },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        c.check().unwrap();
        assert_eq!(c.inputs[0].id, "studio-a");
        assert_eq!(c.inputs[0].name, "studio-a");
        assert_eq!((c.inputs[0].relay_port, c.inputs[1].relay_port), (20000, 20002));
        assert!(c.inputs.iter().all(|i| i.relay));
        let o = &c.outputs[0];
        assert_eq!((o.video_kbps, o.encoder.as_str()), (300, "auto"));
        // HEVC : gardé en SRT, pas pour un navigateur, et un codec inconnu est du H.264.
        for (url, codec, want) in
            [("srt://1.2.3.4:9000", "hevc10", "hevc10"), ("hls", "hevc", "h264"), ("html5", "hevc", "h264"), ("udp://239.1.1.1:5000", "av9", "h264")]
        {
            let out = OutputCfg { id: "x".into(), url: url.into(), codec: codec.into(), ..Default::default() };
            let mut c = StreamsConfig { outputs: vec![out], ..Default::default() };
            c.check().unwrap();
            assert_eq!(c.outputs[0].codec, want, "{url}");
        }
        assert_eq!(c.outputs.len(), 2);
        assert_eq!((o.id.as_str(), o.name.as_str(), o.key.as_str(), o.enabled), ("prog", "Prog · RTMP", "abcd", true));
        let w = &c.outputs[1];
        assert_eq!((w.id.as_str(), w.name.as_str(), w.url.as_str(), w.enabled, w.video_kbps), ("prog-web", "Prog · Web", "hls", false, 300));
        assert_eq!(w.source, "stream-out/prog");
        assert!(!serde_json::to_string(&c).unwrap().contains("destinations"));
        let mut bad = c.clone();
        bad.inputs[1].url = "ftp://x".into();
        assert!(bad.check().is_err());
        let mut bad = c.clone();
        bad.outputs[0].format = "1080i50".into();
        assert!(bad.check().is_err());
        let mut bad = c.clone();
        bad.outputs[0].url = "http://x".into();
        assert!(bad.check().is_err());
    }

    #[test]
    fn every_input_passes_its_stream_on() {
        let mut c = StreamsConfig {
            inputs: vec![
                InputCfg { id: "a".into(), url: "udp://@239.1.1.1:5000".into(), relay: true, relay_port: 20000, ..Default::default() },
                InputCfg { id: "b".into(), url: "srt://10.0.0.1:9000".into(), ..Default::default() },
                InputCfg { id: "c".into(), url: "https://x/live.m3u8".into(), relay_port: 20004, ..Default::default() },
            ],
            ..Default::default()
        };
        assert!(c.give_relays());
        assert!(c.inputs.iter().all(|i| i.relay));
        assert_eq!(c.inputs.iter().map(|i| i.relay_port).collect::<Vec<_>>(), vec![20000, 20002, 20004]);
        assert!(!c.give_relays());
    }
}
