//! Les flux ST 2110 reçus et envoyés par le Core, vidéo (2110-20) et son (2110-30), avec Intel
//! Media Transport Library (MTL) sur les ports média, et MXL pour les applis :
//!
//! - **Reçu** : MTL reçoit le flux (une ou deux pattes, 2022-7) et le Core l'écrit en flux MXL
//!   `2110/<flux>` ; les applis le lisent comme une entrée SDI.
//! - **Envoyé** : l'appli écrit le flux MXL `2110/<flux>` ; le Core l'envoie avec MTL (cadencé
//!   ST 2110-21) ; du noir quand rien n'arrive.
//! - Le mode des ports (Réglages › Réseau) : socket du noyau, AF_XDP ou DPDK. « Off » : les flux
//!   sont seulement réglés (et regardés dans l'aperçu), comme avant.
//! - **Son** : reçu en blocs de 10 ms (L24 ou L16), écrit en flux audio MXL `2110/<flux>` (float32
//!   48 kHz) ; envoyé depuis le flux audio MXL que l'appli écrit, du silence sans lui.
//! - MTL s'ouvre une fois sur les ports réglés et reste ouvert (DPDK ne se réinitialise pas dans
//!   le même processus : des ports changés demandent un redémarrage du Core) ; un flux changé,
//!   ajouté, coupé ou retiré est relancé seul, sans couper les autres (un branchement NMOS ne
//!   touche que le récepteur branché).
use serde::Serialize;
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mtl::{Leg, Mtl, Pmd, Port};
use strata_mxl::Mxl;

use super::{net, Direction, Essence, HardwareConfig, MediaIo, MediaMode};

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum IoState {
    #[default]
    Opening,
    /// Des images arrivent (reçu) ou partent (envoyé).
    Running,
    /// Rien n'arrive (reçu), ou aucune appli n'écrit (envoyé : du noir part).
    Idle,
    Error,
}

/// Où en est un flux tenu par le Core.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct IoStatus {
    pub state: IoState,
    pub format: Option<String>,
    pub frames: u64,
    /// Reçu : paquets acceptés, manquants sur une patte (avant 2022-7), perdus pour de bon.
    pub packets: u64,
    pub lost: u64,
    pub unrecovered: u64,
    /// Reçu, par patte (rouge, bleue) : paquets reçus, manquants.
    pub legs: Vec<LegIo>,
    /// Reçu : l'avance moyenne de l'horodatage RTP sur l'arrivée (µs, la latence de l'émetteur) ;
    /// None : l'émetteur n'est pas sur la même horloge (posé à l'arrivée).
    pub rtp_late_us: Option<f64>,
    /// Reçu : le plus petit et le plus grand de cette avance depuis l'ouverture (µs).
    pub rtp_late_min_us: Option<f64>,
    pub rtp_late_max_us: Option<f64>,
    /// Reçu : débit (Mb/s, toutes pattes) et débit de paquets (paquets/s) de la dernière seconde,
    /// avec le plus bas et le plus haut depuis l'ouverture.
    pub mbps: Option<f64>,
    pub mbps_min: Option<f64>,
    pub mbps_max: Option<f64>,
    pub pps: Option<f64>,
    pub pps_min: Option<f64>,
    pub pps_max: Option<f64>,
    /// Reçu : paquets rejetés (SSRC, type de charge utile), doublons 2022-7 écartés.
    pub wrong_ssrc: u64,
    pub wrong_pt: u64,
    pub redundant: u64,
    /// Reçu (vidéo) : images arrivées incomplètes (paquets perdus), jetées avant d'être lues
    /// (le Core ne suit pas), écrites trop tard (sautées) ; par patte, celles que l'autre patte a
    /// complétées. Paquets écartés : taille (format différent), trame (entrelacé ou progressif),
    /// place ou anneau pleins, hors de l'image.
    pub incomplete: u64,
    pub dropped: u64,
    pub skipped: u64,
    pub partial: [u64; 2],
    pub wrong_len: u64,
    pub wrong_interlace: u64,
    pub overflow: u64,
    pub out_of_frame: u64,
    pub error: Option<String>,
    /// La lecture précédente des compteurs (instant, octets, paquets) : les débits.
    #[serde(skip)]
    prev: Option<(std::time::Instant, u64, u64)>,
    /// Son : la crête de chaque canal (linéaire, 0 à 1) des 100 dernières ms, et quand.
    #[serde(skip)]
    peaks: Option<(Instant, Vec<f32>)>,
}

#[derive(Serialize, Clone, Copy, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LegIo {
    pub packets: u64,
    pub lost: u64,
}

impl IoStatus {
    fn count(&mut self, st: strata_mtl::RxStats, legs: usize) {
        self.packets = st.received;
        self.lost = st.lost;
        self.unrecovered = st.unrecovered;
        self.legs = st.legs.iter().take(legs).map(|&(packets, lost)| LegIo { packets, lost }).collect();
        self.wrong_ssrc = st.wrong_ssrc;
        self.wrong_pt = st.wrong_pt;
        self.redundant = st.redundant;
        self.incomplete = self.incomplete.max(st.frames_incomplete);
        self.dropped = st.frames_dropped;
        self.partial = st.partial;
        self.wrong_len = st.wrong_len;
        self.wrong_interlace = st.wrong_interlace;
        self.overflow = st.no_slot + st.ring_full;
        self.out_of_frame = st.out_of_frame;
        // Les débits : l'écart des compteurs depuis la lecture précédente.
        let now = std::time::Instant::now();
        let bytes: u64 = st.bytes.iter().take(legs.max(1)).sum();
        let pkts: u64 = st.legs.iter().take(legs.max(1)).map(|l| l.0).sum();
        if let Some((t, b0, p0)) = self.prev {
            let dt = now.duration_since(t).as_secs_f64();
            if dt >= 0.2 && bytes >= b0 && pkts >= p0 && (bytes > 0 || pkts > 0) {
                let mbps = (bytes - b0) as f64 * 8.0 / dt / 1e6;
                let pps = (pkts - p0) as f64 / dt;
                let r = |x: f64| (x * 100.0).round() / 100.0;
                self.mbps = Some(r(mbps));
                self.pps = Some(pps.round());
                if mbps > 0.0 {
                    self.mbps_min = Some(r(self.mbps_min.map_or(mbps, |m| m.min(mbps))));
                    self.mbps_max = Some(r(self.mbps_max.map_or(mbps, |m| m.max(mbps))));
                    self.pps_min = Some(self.pps_min.map_or(pps, |m| m.min(pps)).round());
                    self.pps_max = Some(self.pps_max.map_or(pps, |m| m.max(pps)).round());
                }
            }
        }
        self.prev = Some((now, bytes, pkts));
    }

    /// L'avance RTP → arrivée : la moyenne, et le plus petit et le plus grand vus.
    fn late(&mut self, avg: Option<f64>, range: Option<(f64, f64)>) {
        self.rtp_late_us = avg;
        if let Some((lo, hi)) = range {
            self.rtp_late_min_us = Some(self.rtp_late_min_us.map_or(lo, |m| m.min(lo)));
            self.rtp_late_max_us = Some(self.rtp_late_max_us.map_or(hi, |m| m.max(hi)));
        }
    }
}

/// Ce qui fait ouvrir MTL : les ports et les flux. Un changement rouvre tout.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    ports: Vec<(String, Pmd, Ipv4Addr, Ipv4Addr)>,
    flows: Vec<FlowPlan>,
    tai_offset: u32,
    /// Les flux mal réglés (format inconnu) : leur erreur, sans toucher aux autres.
    bad: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
struct FlowPlan {
    id: String,
    name: String,
    /// Envoyé : le flux MXL lu (celui de l'appli, `2110/<id>`, ou un flux du serveur).
    mxl: String,
    input: bool,
    legs: Vec<(usize, Ipv4Addr, u16, Option<Ipv4Addr>)>,
    payload_type: u8,
    kind: Kind,
    pacing: strata_mtl::Pacing,
    /// Vidéo JPEG XS (ST 2110-22) : ses bits par pixel.
    jpegxs: Option<f32>,
    /// Reçu, sans format réglé : cherché dans les paquets (`Kind::Video` n'est alors que le
    /// format par défaut).
    detect: bool,
    /// Envoyé en IPMX : ses rapports RTCP.
    ipmx: Option<IpmxPlan>,
    /// Envoyé : l'avance de l'envoi sur l'instant du contenu (la même pour tous les flux).
    lead_ns: u64,
    /// Le décalage TAI − UTC (s) : l'heure de MTL est TAI.
    tai_offset: u32,
}

/// Les rapports RTCP d'un flux envoyé en IPMX (VSF TR-10-1 § 8.7).
#[derive(Debug, Clone, PartialEq)]
struct IpmxPlan {
    ssrc: u32,
    /// Le bloc d'information IPMX (fixe tant que le flux ne change pas).
    block: Vec<u8>,
    /// Par patte : l'adresse de l'interface du port média, l'adresse et le port du flux.
    legs: Vec<(Ipv4Addr, std::net::SocketAddrV4)>,
    /// Le décalage TAI − UTC (s) : l'heure interne est TAI.
    tai_offset: u32,
    /// Octets et paquets RTP d'une image (ou d'un bloc de son), pour les compteurs du rapport.
    packets: u32,
    octets: u32,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Video(strata_mtl::Video),
    Audio(strata_mtl::Audio),
    /// Données annexes (2110-40), au rythme de cette vidéo.
    Data(strata_mtl::Video),
}

struct Running {
    /// Les ports et le décalage TAI avec lesquels MTL est ouvert.
    ports: (Vec<(String, Pmd, Ipv4Addr, Ipv4Addr)>, u32),
    flows: HashMap<String, FlowRun>,
    // Lâché après les fils : ses sessions sont fermées par eux.
    mtl: Arc<Mtl>,
}

struct FlowRun {
    plan: FlowPlan,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    started: Instant,
}

/// MTL a déjà été ouvert dans ce processus (DPDK ne se réinitialise pas).
static OPENED: AtomicBool = AtomicBool::new(false);
/// L'échec de la première ouverture de MTL : DPDK (son EAL) ne s'initialise qu'une fois par
/// processus, un nouvel essai échouerait de toute façon (« dev_eal_init fail ») ; gardé tel quel
/// jusqu'au redémarrage du Core.
static OPEN_FAILED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Default)]
pub struct Engine {
    running: Mutex<Option<Running>>,
    status: Arc<Mutex<HashMap<String, IoStatus>>>,
    /// Pourquoi rien ne tourne (bibliothèque absente, ports mal réglés…).
    problem: Mutex<Option<String>>,
    /// À appeler quand un flux envoyé voit sa source changer de format : les réglages sont revus
    /// sans attendre (le flux suit sa source).
    kick: Mutex<Option<Kick>>,
}

/// Demande une révision des réglages (voir `Engine::kick`).
pub type Kick = Arc<dyn Fn() + Send + Sync>;

/// Le nom d'un port pour MTL, son adresse et son masque.
fn port_of(io: MediaIo, iface: &str, address: &str) -> Result<(String, Pmd, Ipv4Addr, Ipv4Addr), String> {
    if iface.is_empty() {
        return Err("choose the media ports in Network".into());
    }
    let cidr = |s: &str| -> Option<(Ipv4Addr, Ipv4Addr)> {
        let (ip, bits) = s.split_once('/').unwrap_or((s, "24"));
        let bits: u32 = bits.parse().ok().filter(|b| *b <= 32)?;
        let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
        Some((ip.trim().parse().ok()?, Ipv4Addr::from(mask)))
    };
    let nic = net::nics().into_iter().find(|n| n.name == iface);
    match io {
        MediaIo::Dpdk => {
            // Déjà en DPDK, le noyau ne le voit plus : son adresse PCI est gardée.
            let pci = super::media::pci_of(iface, &super::media::read_wanted()).ok_or(format!("{iface}: its PCI address is unknown"))?;
            let (ip, mask) = cidr(address).ok_or(format!("{iface}: give its address (10.10.1.21/24), the kernel no longer sees it in DPDK"))?;
            Ok((pci, Pmd::Dpdk, ip, mask))
        }
        MediaIo::Kernel | MediaIo::AfXdp => {
            let (ip, mask) = nic.as_ref().and_then(|n| n.ipv4.first().and_then(|c| cidr(c))).ok_or(format!("{iface} has no IPv4 address"))?;
            let (prefix, pmd) = if io == MediaIo::Kernel { ("kernel", Pmd::Kernel) } else { ("native_af_xdp", Pmd::AfXdp) };
            Ok((format!("{prefix}:{iface}"), pmd, ip, mask))
        }
        MediaIo::Off => Err("off".into()),
    }
}

/// L'horodatage des flux envoyés (ST 2110-10) : l'instant de leur contenu dans MXL, là où l'appli
/// l'a posé (l'image, le son à l'instant de l'image), plus une avance fixe, la même pour tous les
/// flux. Chaque image ou bloc de son part à cet instant (MTL cadence) ; un récepteur qui suit les
/// horodatages remet l'image et le son exactement comme l'appli les a écrits : aucun décalage. IPMX :
/// le rapport RTCP de chaque image part juste avant elle (pendant la précédente).
struct TxClock {
    /// L'heure de MTL (TAI) moins celle de MXL, en secondes entières (la même horloge, l'une en
    /// TAI, l'autre parfois en UTC).
    offset: i64,
    lead_ns: u64,
    tai_offset_ns: u64,
    period_ns: u64,
    rep: Option<super::ipmx::Reporter>,
    /// Pourquoi les rapports ne partent pas (port média en DPDK : le noyau n'a pas son adresse).
    error: Option<String>,
    rate: u64,
    packets: u32,
    octets: u32,
}

impl TxClock {
    fn open(f: &FlowPlan, mxl: &Mxl, period_ns: u64, rate: u64) -> TxClock {
        let (rep, error, packets, octets) = match &f.ipmx {
            Some(p) => match super::ipmx::Reporter::open(&p.legs, p.ssrc, p.block.clone()) {
                Ok(r) => (Some(r), None, p.packets, p.octets),
                Err(e) => (None, Some(e), p.packets, p.octets),
            },
            None => (None, None, 0, 0),
        };
        let mut c = TxClock {
            offset: 0,
            lead_ns: f.lead_ns,
            tai_offset_ns: f.tai_offset as u64 * 1_000_000_000,
            period_ns: period_ns.max(1),
            rep,
            error,
            rate,
            packets,
            octets,
        };
        let d = c.now() as i64 - mxl.now_ns() as i64;
        c.offset = (d as f64 / 1e9).round() as i64 * 1_000_000_000;
        // La même horloge à des secondes entières près : sinon, les horodatages restent calés
        // entre eux mais partent en retard ou en avance (le dire).
        if (d - c.offset).abs() > 1_000_000 {
            tracing::warn!("{}: the MTL and MXL clocks differ by {} ms more than whole seconds", f.name, (d - c.offset) / 1_000_000);
        }
        c
    }

    /// L'heure de MTL (TAI), en ns.
    fn now(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) + self.tai_offset_ns
    }

    /// L'heure de MXL, en ns.
    fn mxl_now(&self) -> u64 {
        (self.now() as i64 - self.offset) as u64
    }

    /// L'instant d'envoi (heure de MTL, son horodatage RTP) d'un contenu posé dans MXL à `mxl_ns`.
    fn at(&self, mxl_ns: u64) -> u64 {
        (mxl_ns as i64 + self.offset) as u64 + self.lead_ns
    }

    /// Attend l'image (le bloc) d'avant celle qui part à `ts` : MTL la reçoit juste à temps,
    /// pas en avance (il l'enverrait plus tôt). IPMX : son rapport RTCP part alors.
    fn report(&mut self, ts: u64) {
        let now = self.now();
        if ts > now + self.period_ns {
            std::thread::sleep(Duration::from_nanos((ts - self.period_ns - now).min(1_000_000_000)));
        }
        if let Some(r) = self.rep.as_mut() {
            r.report(ts, super::ipmx::rtp_of(ts, self.rate), self.packets, self.octets);
        }
    }
}

/// L'instant (ns) du grain `g` à la cadence `num/den`, arrondi au-dessus : l'horodatage RTP qui en
/// sort retombe sur lui.
fn grain_ns(g: u64, num: u64, den: u64) -> u64 {
    (g as u128 * 1_000_000_000 * den as u128).div_ceil(num.max(1) as u128) as u64
}

/// Le SSRC d'un flux : stable (d'après son identifiant), jamais 0.
fn ssrc_of(id: &str) -> u32 {
    let d = ring::digest::digest(&ring::digest::SHA256, id.as_bytes());
    u32::from_be_bytes(d.as_ref()[..4].try_into().unwrap()) | 1
}

/// `ipmx` : l'horloge de référence à annoncer (`ts-refclk`) quand IPMX est actif.
/// Ce qu'il faut ouvrir d'après les réglages ; None : rien (mode « Off », aucun flux vidéo ou son).
fn plan(cfg: &HardwareConfig, ipmx: Option<&str>) -> Result<Option<Plan>, String> {
    let r = &cfg.network;
    if r.media_io == MediaIo::Off {
        return Ok(None);
    }
    let video: Vec<_> = cfg.flows.iter().filter(|f| f.enabled && !(f.direction == Direction::Input && f.unset())).collect();
    if video.is_empty() && r.media1.is_empty() {
        return Ok(None);
    }
    // Les deux ports réglés sont ouverts, que les flux du moment s'en servent ou non : MTL (DPDK)
    // ne se rouvre pas sans redémarrer le Core, couper ou ajouter un flux ne doit pas changer ses
    // ports.
    let two = r.media_mode == MediaMode::Redundant && video.iter().any(|f| f.blue.is_some()) || video.iter().any(|f| f.port == 2);
    let mut ports = vec![port_of(r.media_io, &r.media1, &r.media1_address)?];
    if !r.media2.is_empty() {
        match port_of(r.media_io, &r.media2, &r.media2_address) {
            Ok(p) => ports.push(p),
            Err(e) if two => return Err(e),
            Err(_) => {}
        }
    }
    let mut flows = Vec::new();
    let mut bad = Vec::new();
    let sent = cfg.send_flows();
    // 80 ms (deux images à 25 images/s) : le temps qu'une image et son son soient écrits par
    // l'appli avant de partir. Le même pour tous les flux, pour qu'image et son restent calés.
    let lead_ns = 80_000_000u64;
    for f in video {
        let kind = if f.essence == Essence::Audio {
            Kind::Audio(strata_mtl::Audio { channels: f.channels.clamp(1, 64), bits: f.bits, ptime_us: f.ptime_us, frame_ms: 10 })
        } else {
            let Some((width, height, rate, interlaced)) = cfg.video_of(f) else {
                bad.push((f.id.clone(), format!("unknown format {}", f.format)));
                continue;
            };
            let v = strata_mtl::Video { width, height, rate, interlaced };
            if f.essence == Essence::Data {
                Kind::Data(v)
            } else {
                Kind::Video(v)
            }
        };
        let legs = match (r.media_mode, f.blue) {
            (MediaMode::Redundant, Some(b)) => vec![(0, *f.red.ip(), f.red.port(), f.source), (1, *b.ip(), b.port(), f.source_blue)],
            (MediaMode::Separate, _) if f.port == 2 => vec![(1.min(ports.len() - 1), *f.red.ip(), f.red.port(), f.source)],
            _ => vec![(0, *f.red.ip(), f.red.port(), f.source)],
        };
        // IPMX : les rapports RTCP des flux envoyés, vidéo et son (le JPEG XS sans bloc de média :
        // TR-10-1/2/3 n'en définissent pas pour lui).
        let ipmx_plan = match (ipmx, f.direction, &kind) {
            (Some(refclk), Direction::Output, Kind::Video(_) | Kind::Audio(_)) => {
                let media = match &kind {
                    Kind::Video(v) if f.jpegxs().is_none() => {
                        let (htotal, vtotal, pixel_clock) = super::ipmx::video_totals(v.width, v.height, v.rate, v.interlaced);
                        super::ipmx::MediaInfo::Video(super::ipmx::VideoInfo {
                            sampling: "YCbCr-4:2:2".into(),
                            depth: 10,
                            // Comme le SDP (`PM=2110GPM`).
                            gpm: true,
                            interlaced: v.interlaced,
                            segmented: false,
                            par: (1, 1),
                            range: "NARROW".into(),
                            colorimetry: crate::nmos::sdp::colorimetry(v.height).into(),
                            tcs: "SDR".into(),
                            width: v.width as u16,
                            height: v.height as u16,
                            rate: v.rate,
                            pixel_clock,
                            htotal,
                            vtotal,
                        })
                    }
                    Kind::Audio(a) => super::ipmx::MediaInfo::Audio(super::ipmx::AudioInfo {
                        sample_rate: 48000,
                        bits: a.bits,
                        channels: a.channels.min(255) as u8,
                        ptime_us: a.ptime_us.min(u16::MAX as u32) as u16,
                        measured_rate: 48000,
                        channel_order: match a.channels {
                            1 => "SMPTE2110.(M)".into(),
                            2 => "SMPTE2110.(ST)".into(),
                            n => format!("SMPTE2110.(U{n:02})"),
                        },
                    }),
                    _ => super::ipmx::MediaInfo::None,
                };
                let (packets, octets) = match &kind {
                    Kind::Video(v) => {
                        let lines = if v.interlaced { v.height / 2 } else { v.height } as f64;
                        let bytes = match f.jpegxs() {
                            Some(bpp) => v.width as f64 * lines * bpp as f64 / 8.0,
                            None => v.width as f64 * lines * 2.5,
                        };
                        ((bytes / 1200.0).ceil() as u32, bytes as u32)
                    }
                    Kind::Audio(a) => {
                        let per = 1000 * a.frame_ms / a.ptime_us.max(125);
                        (per, 48 * a.frame_ms * a.channels as u32 * a.bits as u32 / 8)
                    }
                    Kind::Data(_) => (1, 0),
                };
                let ports_ip: Vec<Ipv4Addr> = ports.iter().map(|p| p.2).collect();
                Some(IpmxPlan {
                    ssrc: ssrc_of(&f.id),
                    block: super::ipmx::info_block(refclk, "direct=0", 0, &media),
                    legs: legs
                        .iter()
                        .map(|(port, ip, udp, _)| (ports_ip.get(*port).copied().unwrap_or(Ipv4Addr::UNSPECIFIED), std::net::SocketAddrV4::new(*ip, *udp)))
                        .collect(),
                    tai_offset: cfg.ptp.tai_offset,
                    packets,
                    octets,
                })
            }
            _ => None,
        };
        flows.push(FlowPlan {
            id: f.id.clone(),
            name: f.name.clone(),
            mxl: sent.get(&f.id).cloned().unwrap_or_else(|| format!("2110/{}", f.id)),
            input: f.direction == Direction::Input,
            legs,
            payload_type: f.pt(),
            kind,
            pacing: f.mtl_pacing(),
            jpegxs: f.jpegxs(),
            detect: f.detects(),
            ipmx: ipmx_plan,
            lead_ns,
            tai_offset: cfg.ptp.tai_offset,
        });
    }
    Ok(Some(Plan { ports, flows, tai_offset: cfg.ptp.tai_offset, bad }))
}

impl Engine {
    pub fn set_kick(&self, kick: Kick) {
        *self.kick.lock().unwrap_or_else(|e| e.into_inner()) = Some(kick);
    }

    /// Tient MTL en accord avec les réglages (bloquant ; rouvre tout quand ils changent).
    /// `ipmx` : l'horloge de référence (`ts-refclk`) quand IPMX est actif.
    pub fn apply(&self, cfg: &HardwareConfig, mtl_loaded: Result<(), String>, mxl: Option<Arc<Mxl>>, ipmx: Option<String>) {
        let planned = plan(cfg, ipmx.as_deref());
        let running_ports = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.ports.clone());
        // MTL ouvert reste ouvert tant que ST 2110 est en marche (même sans flux : DPDK ne se
        // rouvre pas dans le même processus). Ses ports changés, ou ST 2110 coupé : il est fermé,
        // et ne repartira qu'au redémarrage du Core.
        // Une erreur passagère (réglage en cours, port pas encore là) ne le ferme pas : ses flux
        // s'arrêtent, il reste ouvert pour repartir dès qu'elle est passée.
        let ports_change = match (&running_ports, &planned) {
            (Some(rp), Ok(Some(p))) => *rp != (p.ports.clone(), p.tai_offset),
            (Some(_), Ok(None)) => true,
            _ => false,
        };
        if ports_change {
            let old = self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(r) = old {
                halt(r);
            }
            self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        let keep_system = !ports_change && running_ports.is_some() && matches!(&planned, Ok(Some(p)) if p.flows.is_empty());
        // Les hugepages et les ports DPDK ensuite (et rendus quand on n'en veut plus) ; pas pendant
        // que MTL ouvert attend sans flux (il les tient encore).
        let system = if keep_system { Ok(()) } else { super::media::prepare(cfg) };
        let want = match (planned, mtl_loaded, &mxl) {
            (Ok(None), _, _) => None,
            (Err(e), _, _) => {
                self.stop(Some(e));
                return;
            }
            (Ok(Some(_)), Err(e), _) => {
                self.stop(Some(format!("ST 2110 by MTL is not available: {e}")));
                return;
            }
            (Ok(Some(_)), _, None) => {
                self.stop(Some("ST 2110 needs MXL (the flows are shared with the apps through it)".into()));
                return;
            }
            (Ok(Some(p)), Ok(()), Some(_)) => Some(p),
        };
        // Les hugepages ou les ports refusés pendant que MTL tourne (un flux ajouté en demande
        // plus) : MTL garde ce qu'il a, les flux en place continuent ; un nouveau flux dira s'il
        // manque de mémoire.
        let opened = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if let (Some(_), Err(e)) = (&want, &system) {
            if !opened {
                self.stop(Some(e.clone()));
                return;
            }
        }
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let Some(plan) = want else {
            if let Some(r) = run.take() {
                halt(r);
                self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        };
        // Pas encore ouvert et aucun flux : rien à ouvrir.
        if run.is_none() && plan.flows.is_empty() {
            *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }
        let Some(mxl) = mxl else { return };
        let ports = (plan.ports.clone(), plan.tai_offset);
        if run.is_none() {
            // DPDK s'initialise une fois par processus : déjà ouvert puis fermé, MTL ne repart
            // qu'avec un Core relancé.
            if OPENED.load(Ordering::Relaxed) {
                *self.problem.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some("MTL was closed (ST 2110 turned off or its media ports changed): restart Strata Core to reopen it".into());
                return;
            }
            if let Some(e) = OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                return;
            }
            *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let list: Vec<Port> = plan
                .ports
                .iter()
                .map(|(name, pmd, ip, mask)| Port { name: name.clone(), pmd: *pmd, ip: *ip, mask: *mask, gateway: Ipv4Addr::UNSPECIFIED })
                .collect();
            // Ses fils naissent ici : ils prennent la priorité du fil qui l'ouvre.
            let before = set_thread_nice(MEDIA_NICE);
            let opened = Mtl::open(&list, plan.tai_offset, None);
            set_thread_nice(before);
            let mtl = match opened {
                Ok(m) => Arc::new(m),
                Err(e) => {
                    // AF_XDP : MTL passe par son gestionnaire (le service MTL Manager).
                    let xdp = list.iter().any(|p| p.pmd == Pmd::AfXdp);
                    let e = format!(
                        "{e}{}: fix it, then restart Strata Core (MTL starts once per Core run)",
                        if xdp { "; AF_XDP needs the MTL Manager service running (or choose the kernel or DPDK mode)" } else { "" }
                    );
                    tracing::warn!("MTL: {e}");
                    *OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.clone());
                    *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                    return;
                }
            };
            OPENED.store(true, Ordering::Relaxed);
            tracing::info!("MTL on {}", plan.ports.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", "));
            *run = Some(Running { ports, flows: HashMap::new(), mtl });
        }
        let Some(r) = run.as_mut() else { return };
        *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = system.err();
        // Les flux retirés ou changés s'arrêtent (ensemble, puis on attend leurs fils)…
        // Un flux dont le fil s'est arrêté sur une erreur (lien pas encore monté, file occupée) est
        // relancé, 5 s au plus tôt après son départ.
        let dead = |f: &FlowRun| f.thread.is_finished() && f.started.elapsed() >= Duration::from_secs(5);
        let gone: Vec<String> =
            r.flows.iter().filter(|(id, f)| !plan.flows.iter().any(|p| &p.id == *id && *p == f.plan) || dead(f)).map(|(id, _)| id.clone()).collect();
        let stopping: Vec<FlowRun> = gone.iter().filter_map(|id| r.flows.remove(id)).collect();
        for f in &stopping {
            f.stop.store(true, Ordering::Relaxed);
            if plan.flows.iter().any(|p| p.id == f.plan.id && *p != f.plan) {
                tracing::info!("ST 2110 {}: settings changed, restarting it", f.plan.name);
            }
        }
        for f in stopping {
            let _ = f.thread.join();
            // Un flux relancé sur une erreur garde son état (son erreur reste visible jusqu'à ce
            // qu'il reparte) ; retiré ou changé (une route NMOS), il repart de compteurs neufs.
            if !plan.flows.iter().any(|p| p.id == f.plan.id && *p == f.plan) {
                self.status.lock().unwrap_or_else(|e| e.into_inner()).remove(&f.plan.id);
            }
        }
        for (id, e) in &plan.bad {
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let s = st.entry(id.clone()).or_default();
            s.state = IoState::Error;
            s.error = Some(e.clone());
        }
        // … puis les nouveaux démarrent.
        let new: Vec<&FlowPlan> = plan.flows.iter().filter(|p| !r.flows.contains_key(&p.id)).collect();
        for f in new {
            let stop = Arc::new(AtomicBool::new(false));
            let kick = self.kick.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(thread) = spawn_flow(f, &r.mtl, &mxl, &stop, &self.status, kick) {
                r.flows.insert(f.id.clone(), FlowRun { plan: f.clone(), stop, thread, started: Instant::now() });
            }
        }
    }

    /// Arrête les flux sur une erreur. MTL ouvert le reste : DPDK ne se rouvre pas sans
    /// redémarrer le Core, les flux repartiront quand l'erreur sera passée.
    fn stop(&self, problem: Option<String>) {
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            for f in r.flows.values() {
                f.stop.store(true, Ordering::Relaxed);
            }
            for (_, f) in r.flows.drain() {
                let _ = f.thread.join();
            }
        }
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = problem;
    }

    /// Ferme tout, MTL compris (arrêt du Core).
    pub fn stop_all(&self) {
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).take() {
            halt(r);
        }
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Le Core tient-il les flux (MTL ouvert) ?
    pub fn active(&self) -> bool {
        match self.running.try_lock() {
            Ok(r) => r.is_some(),
            // Apply en cours : MTL ouvert ou sur le point de l'être.
            Err(_) => true,
        }
    }

    /// Les compteurs de chaque port ouvert par MTL (dans l'ordre : port 1, port 2).
    pub fn port_stats(&self) -> Vec<Option<strata_mtl::PortStats>> {
        // Pendant qu'apply ouvre MTL ou relance des flux (quelques secondes) : rien plutôt
        // qu'attendre.
        let Ok(run) = self.running.try_lock() else { return Vec::new() };
        let Some(r) = run.as_ref() else { return Vec::new() };
        (0..r.ports.0.len()).map(|i| r.mtl.port_stats(i)).collect()
    }

    /// Les crêtes du son de chaque flux audio tenu (dBFS par canal), récentes seulement.
    pub fn levels(&self) -> HashMap<String, Vec<f32>> {
        let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        st.iter()
            .filter_map(|(id, s)| {
                let (at, p) = s.peaks.as_ref()?;
                (at.elapsed() < Duration::from_secs(1)).then(|| (id.clone(), p.iter().map(|&x| dbfs(x)).collect()))
            })
            .collect()
    }

    pub fn status_of(&self, id: &str) -> Option<IoStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Le nom d'un son (« 2 can. L24 »).
/// Une crête linéaire en dBFS (au dixième, −120 pour le silence).
fn dbfs(x: f32) -> f32 {
    if x <= 1e-6 {
        -120.0
    } else {
        (20.0 * x.log10() * 10.0).round() / 10.0
    }
}

/// Les crêtes par canal d'un son, mesurées par blocs et données toutes les 100 ms.
struct Peaks {
    max: Vec<f32>,
    at: Instant,
}

impl Peaks {
    fn new(channels: usize) -> Peaks {
        Peaks { max: vec![0.0; channels.max(1)], at: Instant::now() }
    }

    /// Ajoute un bloc entrelacé ; rend les crêtes une fois les 100 ms passées (et repart de zéro).
    fn add(&mut self, pcm: &[f32]) -> Option<Vec<f32>> {
        let ch = self.max.len();
        for (i, x) in pcm.iter().enumerate() {
            let m = &mut self.max[i % ch];
            *m = m.max(x.abs());
        }
        if self.at.elapsed() < Duration::from_millis(100) {
            return None;
        }
        self.at = Instant::now();
        Some(std::mem::replace(&mut self.max, vec![0.0; ch]))
    }
}

fn audio_name(a: &strata_mtl::Audio) -> String {
    format!("{} ch · L{}", a.channels, a.bits)
}

/// Les horodatages RTP d'un flux reçu, ramenés à l'heure TAI du serveur (en ticks de l'horloge
/// média) : l'image et le son reçus sont posés dans MXL à l'instant où ils ont été pris, pas à leur
/// arrivée (une image n'arrive entière qu'après sa durée, le son par petits blocs) ; ils restent
/// calés comme à l'émission. L'émetteur et nous sur le même PTP (ST 2059), à des secondes entières
/// près (TAI et UTC mélangés) : sinon, posé à l'arrivée.
pub(crate) struct RtpTime {
    clock: i64,
    /// Le décalage en secondes entières, appris au premier horodatage.
    shift: Option<i64>,
    /// Les horodatages refusés de suite : au-delà de 50, le décalage est réappris.
    misses: u32,
    /// L'avance moyenne de l'horodatage sur l'arrivée (ticks), lissée.
    late: Option<f64>,
    /// Le plus petit et le plus grand de cette avance depuis la dernière lecture (ticks).
    range: Option<(i64, i64)>,
}

impl RtpTime {
    pub(crate) fn new(clock: u32) -> RtpTime {
        RtpTime { clock: clock as i64, shift: None, misses: 0, late: None, range: None }
    }

    /// L'instant (ticks TAI) d'un horodatage RTP, `now` : maintenant en ticks. None : pas la même
    /// horloge (l'écart n'est pas de quelques ms à quelques secondes entières près).
    /// L'avance moyenne de l'horodatage sur l'arrivée, en µs (None : pas la même horloge).
    pub(crate) fn late_us(&self) -> Option<f64> {
        if self.misses > 0 {
            return None;
        }
        self.late.map(|l| l * 1e6 / self.clock as f64)
    }

    /// Le plus petit et le plus grand de l'avance depuis la dernière lecture (µs), remis à zéro.
    pub(crate) fn take_range_us(&mut self) -> Option<(f64, f64)> {
        let (lo, hi) = self.range.take()?;
        let us = |t: i64| t as f64 * 1e6 / self.clock as f64;
        Some((us(lo), us(hi)))
    }

    pub(crate) fn ticks(&mut self, rtp: u32, now: u64) -> Option<u64> {
        // L'horodatage complet le plus proche de maintenant (RTP n'en garde que 32 bits).
        let d = rtp.wrapping_sub(now as u32) as i32 as i64;
        let sec = self.clock;
        let shift = *self.shift.get_or_insert_with(|| (d as f64 / sec as f64).round() as i64 * sec);
        let late = shift - d;
        // Pris jusqu'à 150 ms avant (le réseau, l'image entière) et 100 ms après (un émetteur en
        // avance).
        if late < -sec / 10 || late > sec * 3 / 20 {
            self.misses += 1;
            if self.misses > 50 {
                self.shift = None;
                self.misses = 0;
            }
            return None;
        }
        self.misses = 0;
        self.late = Some(self.late.map_or(late as f64, |l| l * 0.95 + late as f64 * 0.05));
        self.range = Some(self.range.map_or((late, late), |(lo, hi)| (lo.min(late), hi.max(late))));
        Some((now as i64 + d - shift) as u64)
    }
}

/// La place d'une image reçue dans la grille des grains MXL, d'après son horodatage. Un émetteur
/// n'est pas forcément calé sur la grille (une phase quelconque, des horodatages pris à l'envoi
/// qui bougent de quelques ms) : arrondi seul, un horodatage près d'une demi-image tomberait tantôt
/// d'un côté tantôt de l'autre, deux images sur la même place (la seconde perdue), puis un trou.
/// La phase de l'émetteur est donc prise à la première image et gardée : chaque image suivante
/// tombe une place plus loin, son écart ne compte plus. Elle n'est reprise que si l'émetteur s'en
/// éloigne pour de bon (une horloge qui dérive) : une image en double ou en moins, une fois.
pub(crate) struct GrainGrid {
    /// La phase gardée, en fraction de grain.
    phase: Option<f64>,
    /// Les images de suite loin de cette phase.
    off: u32,
}

impl GrainGrid {
    pub(crate) fn new() -> GrainGrid {
        GrainGrid { phase: None, off: 0 }
    }

    /// L'index du grain de l'instant `t` (ticks d'une horloge à `clock` Hz), grains à `num/den`
    /// par seconde.
    pub(crate) fn index(&mut self, t: u64, clock: u64, num: u64, den: u64) -> u64 {
        let (q, d) = (t as u128 * num as u128, clock as u128 * den.max(1) as u128);
        let whole = (q / d) as i64;
        let frac = (q % d) as f64 / d as f64;
        let phase = *self.phase.get_or_insert(frac - frac.round());
        let k = (frac - phase).round();
        if (frac - phase - k).abs() > 0.3 {
            self.off += 1;
            if self.off > 25 {
                self.phase = Some(frac - frac.round());
                self.off = 0;
            }
        } else {
            self.off = 0;
        }
        (whole + k as i64).max(0) as u64
    }
}

/// Où va un grain reçu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// Écrit à cet index MXL (None : à la suite, à l'heure d'arrivée).
    At(Option<u64>),
    /// Sa place est déjà passée : sauté.
    Late,
    /// Une trame du bas sans sa trame du haut (perdue, incomplète ou sautée) : laissée, une image
    /// a ses deux trames ou n'est pas écrite.
    Orphan,
}

/// La place des images reçues (des trames en entrelacé) dans la grille des grains MXL.
///
/// En entrelacé, MXL range une image sur deux grains : la trame du haut sur un index pair, celle
/// du bas sur l'impair qui suit. C'est donc l'image qui est placée d'après son horodatage (celui
/// de sa trame du haut, sur la grille des images), et sa trame du bas la suit toujours, quel que
/// soit son propre horodatage (ST 2110-20 : une demi-image plus tard en entrelacé, le même en PsF,
/// et bien des émetteurs donnent aux deux celui de l'image). Placées une à une sur la grille des
/// trames, elles se décalaient : une trame du haut tombée sur un index impair, ou une trame du bas
/// posée à l'heure d'arrivée (après une trame perdue, ou au départ), et toutes les trames du haut
/// suivantes étaient « en retard », sautées sans fin (plus que des demi-images, vertes).
pub(crate) struct Placer {
    interlaced: bool,
    grid: GrainGrid,
    /// Les grains par seconde (des trames en entrelacé).
    rate: (u64, u64),
    /// La trame du haut qui vient d'être écrite : son horodatage RTP et son index.
    top: Option<(u32, u64)>,
}

impl Placer {
    pub(crate) fn new(interlaced: bool, rate: (u64, u64)) -> Placer {
        Placer { interlaced, grid: GrainGrid::new(), rate: (rate.0.max(1), rate.1.max(1)), top: None }
    }

    /// Où poser ce grain. `second` : la trame du bas ; `rtp` : son horodatage RTP ; `at` : l'instant
    /// TAI de cet horodatage en ticks à 90 kHz (None : pas la même horloge que l'émetteur) ;
    /// `last` : le dernier index écrit.
    pub(crate) fn place(&mut self, second: bool, rtp: u32, at: Option<u64>, last: Option<u64>) -> Place {
        let (num, den) = self.rate;
        if self.interlaced && second {
            // Celle du bas de l'image dont le haut vient d'être écrit : moins d'une image après.
            let frame_ticks = (90_000 * den * 2 / num) as u32;
            return match self.top.take() {
                Some((top, index)) if last == Some(index) && rtp.wrapping_sub(top) < frame_ticks.max(1) => Place::At(Some(index + 1)),
                _ => Place::Orphan,
            };
        }
        self.top = None;
        // En entrelacé, la grille des images (deux grains chacune).
        let index = at.map(|t| if self.interlaced { 2 * self.grid.index(t, 90_000, num, den * 2) } else { self.grid.index(t, 90_000, num, den) });
        // Une place déjà passée (le flux écrit plus loin : une surcharge, l'heure d'arrivée prise
        // un instant) : sautée, le flux se recale après une image figée au lieu de rester décalé.
        // Plus d'une seconde en arrière : l'horloge de l'émetteur a changé, reposée.
        if matches!((index, last), (Some(a), Some(l)) if a <= l && l - a <= num / den) {
            return Place::Late;
        }
        Place::At(index)
    }

    /// La trame du haut d'horodatage `rtp` a été écrite à l'index `index`.
    pub(crate) fn wrote_top(&mut self, rtp: u32, index: Option<u64>) {
        self.top = if self.interlaced { index.map(|i| (rtp, i)) } else { None };
    }

    /// Une trame du haut perdue (incomplète) : celle du bas qui suit n'a plus d'image.
    pub(crate) fn lost(&mut self, second: bool) {
        if !second {
            self.top = None;
        }
    }
}

/// Son reçu : MTL → flux audio MXL `2110/<flux>`.
fn receive_audio(f: &FlowPlan, a: &strata_mtl::Audio, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    // À la réception, tout type de charge est accepté : l'adresse et le port suffisent.
    let rx = mtl.arx(&f.name, &legs(f), 0, a)?;
    let id = strata_mxl::flow_id(&format!("2110/{}", f.id));
    let mut w = mxl.audio_writer(id, &f.name, a.channels as u32)?;
    set(&|s| s.format = Some(audio_name(a)));
    let mut last = Instant::now();
    let mut blocks = 0u64;
    let mut clock = RtpTime::new(48_000);
    let mut peaks = Peaks::new(a.channels as usize);
    while !stop.load(Ordering::Relaxed) {
        let got = match rx.next_stamped() {
            Some((pcm, rtp)) => {
                if let Some(p) = peaks.add(&pcm) {
                    set(&|s| s.peaks = Some((Instant::now(), p.clone())));
                }
                // À l'instant de son horodatage (calé sur l'image) ; sinon à la suite.
                match clock.ticks(rtp, w.now()) {
                    Some(at) => w.write_at(at, &pcm)?,
                    None => w.write_interleaved(&pcm)?,
                }
                blocks += 1;
                true
            }
            None => false,
        };
        if last.elapsed() >= Duration::from_secs(1) || !got {
            let st = rx.stats();
            let (late, range) = (clock.late_us(), clock.take_range_us());
            set(&|s| {
                s.state = if got { IoState::Running } else { IoState::Idle };
                s.frames = blocks;
                s.count(st, f.legs.len());
                s.late(late, range);
                s.error = None;
            });
            last = Instant::now();
        }
    }
    Ok(())
}

/// Son envoyé : flux audio MXL `2110/<flux>` (écrit par l'appli) ou celui du flux du serveur réglé
/// (`FlowPlan::mxl`) → MTL ; du silence sans lui.
/// MTL cadence l'envoi (un bloc de 10 ms libre à la fois).
fn send_audio(f: &FlowPlan, a: &strata_mtl::Audio, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    // Chaque bloc part à l'instant de son horodatage (son instant dans MXL + l'avance).
    let tx = mtl.atx(&f.name, &legs(f), f.payload_type, a, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?;
    // IPMX : un rapport RTCP par bloc de 10 ms (TR-10-1 § 8.10.1).
    let mut clock = TxClock::open(f, mxl, a.frame_ms as u64 * 1_000_000, 48_000);
    let id = crate::sources::flow_of(&f.mxl);
    set(&|s| s.format = Some(audio_name(a)));
    let n = tx.frame_samples();
    let ch = a.channels as usize;
    let mut reader: Option<strata_mxl::AudioReader> = None;
    let (mut blocks, mut heard) = (0u64, 0u64);
    // L'état chaque seconde, comme à la réception : les deux compteurs se comparent.
    let mut tick = Instant::now();
    // L'écrivain de l'appli, revu deux fois par seconde (pas à chaque bloc de 10 ms).
    let mut checked: Option<Instant> = None;
    // Le premier échantillon du prochain bloc (index MXL, 48 kHz) : à la suite, recalé si l'appli
    // saute.
    let mut next: Option<u64> = None;
    let mut buf = Vec::new();
    let mut peaks = Peaks::new(ch);
    let sample_ns = |s: u64| (s as u128 * 1_000_000_000).div_ceil(48_000) as u64;
    while !stop.load(Ordering::Relaxed) {
        if checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            checked = Some(Instant::now());
            if mxl.is_active(id) {
                if reader.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(reader.take());
                    reader = mxl.audio_reader(id).ok();
                }
            } else {
                reader = None;
            }
        }
        let now_s = clock.mxl_now() as u128 * 48_000 / 1_000_000_000;
        let now_s = now_s as u64;
        // Le bloc le plus récent écrit par l'appli, sinon celui de maintenant (du silence).
        let written = reader.as_ref().and_then(|r| r.written()).filter(|w| now_s.abs_diff(*w) < 48_000);
        let target = written.map_or(now_s, |w| w + 1).saturating_sub(n as u64);
        // Sur la grille des blocs (MTL arrondit l'instant d'envoi d'un bloc à elle).
        let s = match next {
            Some(s) if s <= target + 9_600 && s + 9_600 >= target => s,
            _ => target / n as u64 * n as u64,
        };
        next = Some(s + n as u64);
        let ts = clock.at(sample_ns(s));
        // Le son de ce bloc : attendu jusqu'à peu avant son départ (l'appli l'écrit avec l'image).
        let pcm = reader.as_ref().and_then(|r| {
            loop {
                if r.read_at(s, n, &mut buf) {
                    break;
                }
                if clock.now() + 2_000_000 >= ts || stop.load(Ordering::Relaxed) {
                    return None;
                }
                std::thread::sleep(Duration::from_micros(500));
            }
            // Les canaux de l'appli rangés dans ceux du flux (en trop : ignorés ; en moins : silence).
            let rc = r.channels.max(1);
            Some(if rc == ch { buf.clone() } else { (0..n * ch).map(|k| if k % ch < rc { buf[(k / ch) * rc + k % ch] } else { 0.0 }).collect() })
        });
        if pcm.is_some() {
            heard += 1;
        }
        let pcm = pcm.unwrap_or_else(|| vec![0.0; n * ch]);
        if let Some(p) = peaks.add(&pcm) {
            set(&|s| s.peaks = Some((Instant::now(), p.clone())));
        }
        clock.report(ts);
        if tx.send_at(&pcm, ts) {
            blocks += 1;
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let on = heard > 0;
            set(&|s| {
                s.state = if on { IoState::Running } else { IoState::Idle };
                s.frames = blocks;
                s.error = clock.error.clone();
            });
            heard = 0;
        }
    }
    Ok(())
}

/// La cadence des grains de données MXL : une par trame en entrelacé (comme les grains vidéo).
fn data_rate(v: &strata_mtl::Video) -> (u32, u32) {
    if v.interlaced {
        (v.rate.0 * 2, v.rate.1)
    } else {
        v.rate
    }
}

fn to_mxl(a: strata_mtl::Anc) -> strata_mxl::anc::Packet {
    strata_mxl::anc::Packet { c: a.c, line: a.line, offset: a.offset, s: a.s, stream: a.stream, did: a.did, sdid: a.sdid, udw: a.udw }
}

fn to_mtl(p: strata_mxl::anc::Packet) -> strata_mtl::Anc {
    strata_mtl::Anc { c: p.c, line: p.line, offset: p.offset, s: p.s, stream: p.stream, did: p.did, sdid: p.sdid, udw: p.udw }
}

/// Données reçues : MTL → flux de données MXL `2110/<flux>` (un grain par bloc reçu).
fn receive_data(f: &FlowPlan, v: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let rx = mtl.drx(&f.name, &legs(f), 0, v.interlaced)?;
    let id = strata_mxl::flow_id(&format!("2110/{}", f.id));
    let mut w = mxl.data_writer(id, &f.name, data_rate(v))?;
    set(&|s| s.format = Some(format!("ANC · {}", format_name(v))));
    let mut last = Instant::now();
    let mut blocks = 0u64;
    while !stop.load(Ordering::Relaxed) {
        let got = match rx.next() {
            Some((packets, field)) => {
                w.write(&packets.into_iter().map(to_mxl).collect::<Vec<_>>(), field)?;
                blocks += 1;
                true
            }
            None => false,
        };
        if last.elapsed() >= Duration::from_secs(1) || !got {
            let st = rx.stats();
            set(&|s| {
                s.state = if got { IoState::Running } else { IoState::Idle };
                s.frames = blocks;
                s.count(st, f.legs.len());
                s.error = None;
            });
            last = Instant::now();
        }
    }
    Ok(())
}

/// Données envoyées : flux de données MXL `2110/<flux>` (écrit par l'appli) → MTL, un bloc par
/// image (par trame en entrelacé), vide sans elle. MTL cadence l'envoi.
fn send_data(f: &FlowPlan, v: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let tx = mtl.dtx(&f.name, &legs(f), f.payload_type, v)?;
    let id = crate::sources::flow_of(&f.mxl);
    set(&|s| s.format = Some(format!("ANC · {}", format_name(v))));
    let mut reader: Option<strata_mxl::DataReader> = None;
    let (mut blocks, mut heard) = (0u64, 0u64);
    let mut tick = Instant::now();
    let mut checked: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        if checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            checked = Some(Instant::now());
            if mxl.is_active(id) {
                if reader.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(reader.take());
                    reader = mxl.data_reader(id).ok();
                }
            } else {
                reader = None;
            }
        }
        let packets: Vec<strata_mtl::Anc> = match reader.as_mut().and_then(|r| r.next_grain()) {
            Some((p, _)) => {
                heard += 1;
                p.into_iter().map(to_mtl).collect()
            }
            None => Vec::new(),
        };
        if tx.send(&packets) {
            blocks += 1;
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let on = heard > 0;
            set(&|s| {
                s.state = if on { IoState::Running } else { IoState::Idle };
                s.frames = blocks;
                s.error = None;
            });
            heard = 0;
        }
    }
    Ok(())
}

/// La priorité des fils qui tiennent les flux (ceux de MTL, nés de celui qui l'ouvre, et le fil de
/// chaque flux) : avant les encodages, qui peuvent attendre, quand le processeur manque (une image
/// lue en retard est une image perdue). Le service du Core a le droit de la monter
/// (CAP_SYS_NICE) ; sans lui, rien ne change.
const MEDIA_NICE: i32 = -10;

/// Change la priorité du fil appelant ; rend l'ancienne.
fn set_thread_nice(nice: i32) -> i32 {
    // SAFETY: plain syscalls on the calling thread.
    unsafe {
        let tid = libc::gettid() as libc::id_t;
        let before = libc::getpriority(libc::PRIO_PROCESS, tid);
        libc::setpriority(libc::PRIO_PROCESS, tid, nice);
        before
    }
}

/// MTL a été ouvert dans ce processus (il le reste, ou ne se rouvrira qu'au redémarrage du Core).
pub fn mtl_opened() -> bool {
    OPENED.load(Ordering::Relaxed)
}

fn halt(r: Running) {
    for f in r.flows.values() {
        f.stop.store(true, Ordering::Relaxed);
    }
    for (_, f) in r.flows {
        let _ = f.thread.join();
    }
}

/// Lance le fil d'un flux.
fn spawn_flow(
    f: &FlowPlan,
    mtl: &Arc<Mtl>,
    mxl: &Arc<Mxl>,
    stop: &Arc<AtomicBool>,
    status: &Arc<Mutex<HashMap<String, IoStatus>>>,
    kick: Option<Kick>,
) -> Option<JoinHandle<()>> {
    let (f, mtl, mxl, stop, status) = (f.clone(), mtl.clone(), mxl.clone(), stop.clone(), status.clone());
    let name = format!("2110-{}", f.id);
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            set_thread_nice(MEDIA_NICE);
            let set = |s: &dyn Fn(&mut IoStatus)| s(status.lock().unwrap_or_else(|e| e.into_inner()).entry(f.id.clone()).or_default());
            let r = match (&f.kind, f.input) {
                (Kind::Video(v), true) => receive(&f, v, &mtl, &mxl, &stop, &set),
                (Kind::Video(v), false) => send(&f, v, &mtl, &mxl, &stop, &set, kick.as_ref()),
                (Kind::Audio(a), true) => receive_audio(&f, a, &mtl, &mxl, &stop, &set),
                (Kind::Audio(a), false) => send_audio(&f, a, &mtl, &mxl, &stop, &set),
                (Kind::Data(v), true) => receive_data(&f, v, &mtl, &mxl, &stop, &set),
                (Kind::Data(v), false) => send_data(&f, v, &mtl, &mxl, &stop, &set),
            };
            if let Err(e) = r {
                tracing::warn!("ST 2110 flow {}: {e}", f.name);
                set(&|s| {
                    s.state = IoState::Error;
                    s.error = Some(e.clone());
                });
            }
        })
        .ok()
}

fn format_name(v: &strata_mtl::Video) -> String {
    let r = v.rate.0 as f64 / v.rate.1.max(1) as f64 * if v.interlaced { 2.0 } else { 1.0 };
    let r = (r * 100.0).round() / 100.0;
    format!("{}{}{}", v.height, if v.interlaced { 'i' } else { 'p' }, if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") })
}

/// Les pattes d'un flux, pour le journal (« 239.1.1.1:5004 depuis 10.0.0.5 sur le port 1 »).
fn legs_text(f: &FlowPlan) -> String {
    f.legs
        .iter()
        .map(|(port, ip, udp, src)| format!("{ip}:{udp}{} on media port {}", src.map(|s| format!(" from {s}")).unwrap_or_default(), port + 1))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn legs(f: &FlowPlan) -> Vec<Leg> {
    f.legs.iter().map(|&(port, ip, udp, source)| Leg { port, ip, udp, source }).collect()
}

/// Change l'état d'un flux.
type Setter<'a> = &'a dyn Fn(&dyn Fn(&mut IoStatus));

fn mxl_video(v: &strata_mtl::Video) -> strata_mxl::Video {
    strata_mxl::Video { width: v.width, height: v.height, rate: v.rate, interlaced: v.interlaced }
}

/// Combien de temps des paquets peuvent arriver sans format reconnu (détection) ou sans image
/// entière (réception au format détecté) avant de chercher le format de nouveau.
const DETECT_AGAIN: Duration = Duration::from_secs(3);
/// Le nombre d'images de suite à une autre cadence que celle du format détecté avant de le
/// chercher de nouveau (2 s à 50 images/s).
const OTHER_RATE: u32 = 100;

/// Pourquoi une réception au format détecté s'est arrêtée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// Arrêtée par le Core.
    Stopped,
    /// Des paquets arrivent sans plus faire d'image entière : la source a changé de taille ou de
    /// balayage.
    NoPicture,
    /// Les images arrivent à une autre cadence.
    OtherRate,
}

/// L'écart entre les horodatages RTP de deux images de suite, comparé à celui du format : une
/// source passée à une autre cadence (1080p50 → 1080p25, la même taille : MTL continue à rendre
/// des images) se voit à un écart constant, différent de l'attendu.
struct RateWatch {
    expected: u32,
    prev: Option<u32>,
    /// L'autre écart vu, et depuis combien d'images de suite.
    other: Option<(u32, u32)>,
}

impl RateWatch {
    /// `fields` : images (ou trames) par seconde, en fraction.
    fn new((num, den): (u64, u64)) -> RateWatch {
        RateWatch { expected: (90_000 * den / num.max(1)) as u32, prev: None, other: None }
    }

    /// Une image entière, d'horodatage `rtp` : true quand la cadence a changé pour de bon.
    fn changed(&mut self, rtp: u32) -> bool {
        let Some(prev) = self.prev.replace(rtp) else { return false };
        let d = rtp.wrapping_sub(prev);
        // À 2 % près, c'est la cadence du format (24 et 25 images/s diffèrent de 4 %).
        if d.abs_diff(self.expected) <= self.expected / 50 {
            self.other = None;
            return false;
        }
        // Une autre cadence donne le même écart d'image en image (à 1 % près) ; une image perdue
        // le double une fois, des horodatages irréguliers varient.
        self.other = match self.other {
            Some((o, n)) if d.abs_diff(o) <= o / 100 => Some((o, n + 1)),
            _ => Some((d, 1)),
        };
        self.other.is_some_and(|(_, n)| n >= OTHER_RATE)
    }
}

/// Cherche le format du flux dans ses paquets (MTL). None : arrêté avant de l'avoir trouvé.
fn detect(f: &FlowPlan, mtl: &Mtl, stop: &AtomicBool, set: Setter) -> Result<Option<strata_mtl::Video>, String> {
    // Dit une fois : ensuite, l'erreur reste affichée tant que le format n'est pas trouvé.
    let mut unknown = false;
    while !stop.load(Ordering::Relaxed) {
        let det = mtl.detect(&f.name, &legs(f), f.payload_type)?;
        let mut first: Option<Instant> = None;
        let mut tick = Instant::now();
        let mut seen = 0u64;
        while !stop.load(Ordering::Relaxed) {
            if let Some(v) = det.found() {
                tracing::info!("ST 2110 {}: {} found in its packets", f.name, format_name(&v));
                return Ok(Some(v));
            }
            std::thread::sleep(Duration::from_millis(20));
            if tick.elapsed() < Duration::from_millis(500) {
                continue;
            }
            tick = Instant::now();
            let st = det.stats();
            let arriving = st.received > seen;
            seen = st.received;
            if arriving && first.is_none() {
                first = Some(Instant::now());
            }
            if !arriving {
                first = None;
            }
            let late = first.is_some_and(|t| t.elapsed() >= DETECT_AGAIN);
            if late && !unknown {
                unknown = true;
                tracing::warn!("ST 2110 {}: packets arrive but their format is not recognised ({} received)", f.name, st.received);
            }
            let n = f.legs.len();
            set(&|s| {
                s.count(st, n);
                if unknown {
                    s.state = IoState::Error;
                    s.error = Some(
                        "the format of this flow cannot be read from its packets (standard definition, an unusual size, or nothing on the first leg): choose its format in the flow's settings"
                            .into(),
                    );
                } else {
                    s.state = if arriving { IoState::Opening } else { IoState::Idle };
                    s.error = None;
                }
            });
            // MTL ne cherche plus après un échec sur la taille : une nouvelle recherche.
            if late {
                break;
            }
        }
    }
    Ok(None)
}

/// Reçu : MTL → flux MXL `2110/<flux>`. Sans format réglé, il est cherché dans les paquets, et
/// cherché de nouveau quand la source en change.
fn receive(f: &FlowPlan, video: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    // Le flux MXL, gardé d'une recherche à l'autre tant que le format reste le même (ses lecteurs
    // ne voient rien).
    let mut kept: Option<(strata_mtl::Video, strata_mxl::VideoWriter)> = None;
    if !f.detect {
        return receive_as(f, video, mtl, mxl, stop, set, &mut kept, false).map(|_| ());
    }
    // La cadence est surveillée, sauf juste après une recherche pour cadence qui a rendu le même
    // format (des horodatages irréguliers : pas de recherche en boucle).
    let mut watch_rate = true;
    while !stop.load(Ordering::Relaxed) {
        let Some(v) = detect(f, mtl, stop, set)? else { break };
        let same = kept.as_ref().is_some_and(|(k, _)| *k == v);
        let ended = receive_as(f, &v, mtl, mxl, stop, set, &mut kept, watch_rate || !same)?;
        if ended != Ended::Stopped {
            tracing::info!(
                "ST 2110 {}: {}, looking for its format again",
                f.name,
                if ended == Ended::OtherRate { "the pictures come at another rate" } else { "packets arrive but no whole picture" }
            );
        }
        watch_rate = ended != Ended::OtherRate;
    }
    Ok(())
}

/// Reçoit au format `video`. `kept` : le flux MXL d'avant, repris s'il est à ce format, et rendu
/// en sortant. Avec la détection (`FlowPlan::detect`), sort quand la source semble avoir changé
/// de format (`watch_rate` : aussi sur une autre cadence).
#[allow(clippy::too_many_arguments)]
fn receive_as(
    f: &FlowPlan,
    video: &strata_mtl::Video,
    mtl: &Mtl,
    mxl: &Mxl,
    stop: &AtomicBool,
    set: Setter,
    kept: &mut Option<(strata_mtl::Video, strata_mxl::VideoWriter)>,
    watch_rate: bool,
) -> Result<Ended, String> {
    // JPEG XS : décodé par le greffon, rendu en v210 comme le non compressé.
    let mut rx: Box<dyn strata_mtl::VideoRx> = match f.jpegxs {
        Some(_) => Box::new(mtl.rx22(&f.name, &legs(f), f.payload_type, video)?),
        None => Box::new(mtl.rx(&f.name, &legs(f), f.payload_type, video)?),
    };
    let id = strata_mxl::flow_id(&format!("2110/{}", f.id));
    let mut w = match kept.take() {
        Some((v, w)) if v == *video => w,
        // L'ancien flux (un autre format) fermé avant d'être recréé.
        old => {
            drop(old);
            mxl.video_writer(id, &f.name, &mxl_video(video))?
        }
    };
    set(&|s| s.format = Some(format_name(video)));
    tracing::info!("ST 2110 {}: receiving {} (PT {}) from {}", f.name, format_name(video), f.payload_type, legs_text(f));
    let started = Instant::now();
    let mut told = false;
    let mut last = Instant::now();
    let (mut frames, mut incomplete, mut skipped) = (0u64, 0u64, 0u64);
    let mut clock = RtpTime::new(90_000);
    let mut placer = Placer::new(video.interlaced, w.grain_rate());
    let mut rate = RateWatch::new((video.rate.0 as u64 * if video.interlaced { 2 } else { 1 }, video.rate.1.max(1) as u64));
    // La dernière image entière : quand, et les paquets reçus alors.
    let mut whole = (Instant::now(), 0u64, 0u64);
    let mut ended = Ended::Stopped;
    while !stop.load(Ordering::Relaxed) {
        let got = match rx.next_frame() {
            Some(fr) => {
                let second = video.interlaced && fr.second_field;
                if fr.complete {
                    // Le grain de son horodatage (l'instant où l'image a été prise) ; sinon celui
                    // de son arrivée. La trame du bas suit celle du haut.
                    let rtp = fr.timestamp as u32;
                    if f.detect && watch_rate && rate.changed(rtp) {
                        ended = Ended::OtherRate;
                        break;
                    }
                    let at = if second { None } else { clock.ticks(rtp, w.tai_ticks(90_000)) };
                    match placer.place(second, rtp, at, w.last_index()) {
                        Place::At(at) => {
                            w.write_grain_v210_at(fr.data, fr.linesize, second, at)?;
                            if !second {
                                placer.wrote_top(rtp, w.last_index());
                            }
                        }
                        Place::Late => skipped += 1,
                        Place::Orphan => {}
                    }
                    frames += 1;
                } else {
                    placer.lost(second);
                    incomplete += 1;
                }
                true
            }
            None => false,
        };
        if last.elapsed() >= Duration::from_secs(1) || !got {
            let st = rx.counters();
            // Aucune image au bout de 10 s : ce que MTL a vu, dans le journal (une fois).
            if !told && frames == 0 && started.elapsed() >= Duration::from_secs(10) {
                told = true;
                tracing::warn!(
                    "ST 2110 {}: no picture after 10 s: {} packets received, {} lost, {} of another size, {} interlaced/progressive mixed up, {} of another sender or payload type, {} incomplete pictures",
                    f.name,
                    st.received,
                    st.lost,
                    st.wrong_len,
                    st.wrong_interlace,
                    st.wrong_ssrc + st.wrong_pt,
                    st.frames_incomplete.max(incomplete)
                );
            }
            // Au format détecté : des paquets arrivent toujours, sans image entière depuis un
            // moment (la source a changé de taille ou de balayage).
            if frames > whole.1 {
                whole = (Instant::now(), frames, st.received);
            } else if f.detect && whole.0.elapsed() >= DETECT_AGAIN && st.received > whole.2 + 500 {
                ended = Ended::NoPicture;
            }
            let (late, range) = (clock.late_us(), clock.take_range_us());
            set(&|s| {
                s.state = if got { IoState::Running } else { IoState::Idle };
                s.frames = frames;
                s.incomplete = incomplete;
                s.skipped = skipped;
                s.count(st, f.legs.len());
                s.late(late, range);
                s.error = None;
            });
            last = Instant::now();
            if ended != Ended::Stopped {
                break;
            }
        }
    }
    drop(rx);
    *kept = Some((*video, w));
    Ok(ended)
}

/// Envoyé : flux MXL `2110/<flux>` (écrit par l'appli) ou celui du flux du serveur réglé
/// (`FlowPlan::mxl`) → MTL ; du noir quand rien n'arrive.
fn send(f: &FlowPlan, video: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter, kick: Option<&Kick>) -> Result<(), String> {
    // JPEG XS : l'image v210 est convertie et codée par le greffon en l'envoyant.
    let mut tx: Box<dyn strata_mtl::VideoTx> = match f.jpegxs {
        // Chaque image part à l'instant de son horodatage (son instant dans MXL + l'avance).
        Some(bpp) => Box::new(mtl.tx22(&f.name, &legs(f), f.payload_type, video, bpp, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?),
        None => Box::new(mtl.tx(&f.name, &legs(f), f.payload_type, video, f.pacing, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?),
    };
    // IPMX : un rapport RTCP par image, par trame en entrelacé (TR-10-1 § 8.8.2).
    let field_ns = 1_000_000_000u64 * video.rate.1 as u64 / (video.rate.0 as u64 * if video.interlaced { 2 } else { 1 }).max(1);
    let mut clock = TxClock::open(f, mxl, field_ns, 90_000);
    // Les grains MXL (des trames en entrelacé) : envoyés à la suite, chacun à son instant.
    let (gnum, gden) = (video.rate.0 as u64 * if video.interlaced { 2 } else { 1 }, video.rate.1.max(1) as u64);
    let step = if video.interlaced { 2 } else { 1 };
    let mut next_g: Option<u64> = None;
    let mut cur_g = 0u64;
    let id = crate::sources::flow_of(&f.mxl);
    let v = *video;
    set(&|s| s.format = Some(format_name(&v)));
    let stride = strata_mxl::v210_stride(v.width);
    let black: Vec<u8> = {
        let uyvy: Vec<u8> = (0..v.width as usize * 2).map(|i| if i % 2 == 0 { 128 } else { 16 }).collect();
        let mut l = vec![0u8; stride];
        strata_mxl::uyvy_to_v210(&uyvy, &mut l, v.width as usize);
        l
    };
    let mut follow = strata_mxl::Follow::new(id);
    // En entrelacé, la trame du bas de l'image en cours, gardée pour le paquet suivant (tampon
    // réutilisé).
    let mut bottom: Vec<u8> = Vec::new();
    let mut live = false;
    let mut frames = 0u64;
    let mut second = false;
    let mut tick = Instant::now();
    let lines = if v.interlaced { v.height as usize / 2 } else { v.height as usize };
    let black_field = black.repeat(lines);
    // Des lignes de `stride` octets vers le tampon de MTL (une seule copie, ligne à ligne si
    // les pas diffèrent).
    let put = |dst: &mut [u8], ls: usize, src: &[u8]| {
        if ls == stride {
            let n = (lines * stride).min(dst.len()).min(src.len());
            dst[..n].copy_from_slice(&src[..n]);
        } else {
            for y in 0..lines {
                let d = &mut dst[y * ls..y * ls + stride.min(ls)];
                d.copy_from_slice(&src[y * stride..y * stride + d.len()]);
            }
        }
    };
    // Le format de la source que ce flux va suivre (les réglages sont revus, le flux se rouvre).
    let mut following: Option<strata_mxl::Video> = None;
    while !stop.load(Ordering::Relaxed) {
        // La source à un autre format que le flux : le flux la suit (ses réglages changent, il se
        // rouvre à ce format). D'ici là, ou pour un format que le ST 2110 du Core n'envoie pas :
        // sa dernière image à la cadence du flux si la taille est la même, du noir sinon.
        let mut mismatch = None;
        let mut reopening = false;
        // Rouvert quand l'appli recrée son flux à un autre format.
        if let Some(r) = follow.reader(mxl).filter(|r| r.video != mxl_video(&v)) {
            let theirs = r.video;
            if super::followable(&theirs).is_some() {
                reopening = true;
                if following != Some(theirs) {
                    following = Some(theirs);
                    if let Some(k) = kick {
                        k();
                    }
                }
            }
            if (theirs.width, theirs.height) != (v.width, v.height) {
                mismatch = Some(format!(
                    "the source is {}×{} ({}), which this flow cannot send",
                    theirs.width,
                    theirs.height,
                    format_name(&strata_mtl::Video { width: theirs.width, height: theirs.height, rate: theirs.rate, interlaced: theirs.interlaced })
                ));
            }
        }
        let Some(mut out) = tx.next_frame() else { continue };
        let ls = out.linesize;
        if second {
            // La trame du bas, gardée avec celle du haut.
            if live {
                put(out.data, ls, &bottom);
            } else {
                put(out.data, ls, &black_field);
            }
        } else {
            // L'image la plus récente, copiée de MXL droit dans le tampon de MTL. Rien de nouveau :
            // la dernière (toujours dans MXL) pendant une seconde, puis du noir.
            let src = follow.reader(mxl).filter(|_| mismatch.is_none());
            // L'image de l'appli (une image, ou ses deux trames) vers ce flux (progressif, ou une
            // trame maintenant et l'autre au paquet suivant) : une copie par ligne, pas plus.
            let mut fill = |a: &[u8], b: Option<&[u8]>| {
                let data = &mut *out.data;
                fn row(src: &[u8], y: usize, stride: usize) -> &[u8] {
                    &src[y * stride..(y + 1) * stride]
                }
                match (v.interlaced, b) {
                    (false, None) => put(data, ls, a),
                    (false, Some(b)) => {
                        for y in 0..lines {
                            let src = if y % 2 == 0 { row(a, y / 2, stride) } else { row(b, y / 2, stride) };
                            data[y * ls..y * ls + stride.min(ls)].copy_from_slice(&src[..stride.min(ls)]);
                        }
                    }
                    (true, Some(b)) => {
                        put(data, ls, a);
                        bottom.clear();
                        bottom.extend_from_slice(b);
                    }
                    (true, None) => {
                        bottom.resize(lines * stride, 0);
                        for y in 0..lines {
                            data[y * ls..y * ls + stride.min(ls)].copy_from_slice(&row(a, 2 * y, stride)[..stride.min(ls)]);
                            bottom[y * stride..(y + 1) * stride].copy_from_slice(row(a, 2 * y + 1, stride));
                        }
                    }
                }
            };
            // L'image à envoyer : la suivante de la précédente ; au départ (ou si l'appli saute) la
            // dernière entière écrite, sinon celle de maintenant (du noir).
            let now_g = (clock.mxl_now() as u128 * gnum as u128 / (1_000_000_000u128 * gden as u128)) as u64;
            let head = src.and_then(|r| r.head()).filter(|h| now_g.abs_diff(*h) <= gnum / gden + 1);
            let target = match head {
                Some(h) if v.interlaced => h.saturating_sub(if h % 2 == 1 { 1 } else { 2 }),
                Some(h) => h,
                None => now_g.saturating_sub(step) / step * step,
            };
            let g = match next_g {
                Some(g) if g <= target + 2 * step && g + 4 * step >= target => g,
                _ => target,
            };
            next_g = Some(g + step);
            cur_g = g;
            let ts = clock.at(grain_ns(g, gnum, gden));
            // Attendue jusqu'à peu avant son départ (l'appli l'écrit à son instant) ; pas là :
            // la dernière écrite pendant une seconde, puis du noir.
            live = false;
            if let Some(r) = src {
                loop {
                    if r.with_grain(g, &mut fill).is_some() {
                        live = true;
                        break;
                    }
                    if clock.now() + field_ns / 2 >= ts || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                if !live {
                    live = r.with_latest(Duration::from_secs(1), &mut fill).is_some();
                }
            }
            if !live {
                put(out.data, ls, &black_field);
            }
        }
        out.second_field = second;
        // La trame du bas : le grain qui suit celui du haut.
        let ts = clock.at(grain_ns(cur_g + second as u64, gnum, gden));
        out.timestamp = ts;
        clock.report(ts);
        out.send_field(second);
        frames += 1;
        if v.interlaced {
            second = !second;
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let on = live;
            set(&|s| {
                s.state = if reopening {
                    IoState::Opening
                } else if on {
                    IoState::Running
                } else {
                    IoState::Idle
                };
                s.frames = frames;
                // Sur le point de se rouvrir au format de sa source : pas une erreur.
                s.error = mismatch.clone().filter(|_| !reopening).or_else(|| clock.error.clone());
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'écrivain MXL, pour les essais : l'index pris pour un grain (`VideoWriter::next_index`),
    /// `now` l'index de maintenant.
    fn written(last: Option<u64>, second: bool, at: Option<u64>, now: u64) -> u64 {
        let mut i = match (at, last) {
            (Some(w), Some(l)) if w > l => w,
            (Some(w), None) => w,
            (_, Some(l)) if now <= l => l + 1,
            _ => now,
        };
        match (second, last) {
            (false, _) if i % 2 == 1 => i += 1,
            (true, Some(l)) if l % 2 == 0 && i > l => i = l + 1,
            (true, _) if i % 2 == 0 => i += 1,
            _ => {}
        }
        i
    }

    /// Reçoit `fields` trames de 1080i50 : `(seconde, horodatage RTP, complète)`, chacune arrivée
    /// `delay` ticks après son instant. Rend les index écrits et le nombre de trames sautées.
    fn receive_fields(fields: &[(bool, u64, bool)], delay: u64) -> (Vec<(bool, u64)>, u32) {
        let mut placer = Placer::new(true, (50, 1));
        let (mut last, mut out, mut late) = (None, Vec::new(), 0);
        for &(second, t, complete) in fields {
            if !complete {
                placer.lost(second);
                continue;
            }
            let now = (t + delay) / 1800;
            match placer.place(second, t as u32, (!second).then_some(t), last) {
                Place::At(at) => {
                    let i = written(last, second, at, now);
                    last = Some(i);
                    if !second {
                        placer.wrote_top(t as u32, last);
                    }
                    out.push((second, i));
                }
                Place::Late => late += 1,
                Place::Orphan => {}
            }
        }
        (out, late)
    }

    /// Chaque image écrite a ses deux trames, la paire (paire, impaire) qui se suit.
    fn whole_frames(out: &[(bool, u64)]) -> usize {
        for pair in out.chunks(2) {
            assert!(matches!(pair, [(false, a), (true, b)] if a % 2 == 0 && *b == a + 1), "{pair:?}");
        }
        out.len() / 2
    }

    #[test]
    fn every_received_frame_has_its_two_fields() {
        // 1080i50, un émetteur calé sur une trame impaire de la grille (sa phase, quelconque), des
        // trames horodatées chacune à son instant (ST 2110-20) ou toutes deux à celui de l'image
        // (PsF, et bien des émetteurs), reçues une trame et demie après : aucune sautée.
        let base = 90_000u64 * 1_700_000_000;
        for phase in [0u64, 1800, 900, 2700] {
            for same in [false, true] {
                let fields: Vec<_> = (0..200u64).map(|k| (k % 2 == 1, base + phase + if same { k / 2 * 3600 } else { k * 1800 }, true)).collect();
                let (out, late) = receive_fields(&fields, 2700);
                assert_eq!((whole_frames(&out), late), (100, 0), "phase {phase} same {same}");
                // Une image après l'autre, sans trou.
                assert!(out.chunks(2).zip(out.chunks(2).skip(1)).all(|(a, b)| b[0].1 == a[0].1 + 2));
            }
        }
    }

    #[test]
    fn a_flow_caught_on_a_bottom_field_or_after_a_lost_one_recovers() {
        let base = 90_000u64 * 1_700_000_000 + 1800;
        // Le flux pris sur une trame du bas (une fois sur deux) : laissée, la suite entière.
        let fields: Vec<_> = (1..200u64).map(|k| (k % 2 == 1, base + k * 1800, true)).collect();
        let (out, late) = receive_fields(&fields, 2700);
        assert_eq!((whole_frames(&out), late), (99, 0));
        // Une trame du haut perdue (un paquet jeté) : son image manque, pas les suivantes.
        let fields: Vec<_> = (0..200u64).map(|k| (k % 2 == 1, base + k * 1800, k != 40)).collect();
        let (out, late) = receive_fields(&fields, 2700);
        assert_eq!((whole_frames(&out), late), (99, 0));
        // Une trame du bas perdue : son image reste à moitié (les lecteurs la passent), la
        // suivante est entière.
        let fields: Vec<_> = (0..200u64).map(|k| (k % 2 == 1, base + k * 1800, k != 41)).collect();
        let (out, late) = receive_fields(&fields, 2700);
        assert_eq!((out.len(), late), (199, 0));
        assert_eq!(out[40].1 + 2, out[41].1);
    }

    /// Avec la vraie bibliothèque MXL (`STRATA_MXL_LIB=…/libmxl.so.1 cargo test … -- --ignored`) :
    /// du 1080i50 reçu en commençant par une trame du bas, avec une trame du haut perdue en
    /// route. Un lecteur ne voit que des images entières (jamais une trame vide, verte).
    #[test]
    #[ignore]
    fn interlaced_fields_make_whole_frames_in_mxl() {
        let dir = std::env::temp_dir().join(format!("strata-2110-fields-{}", std::process::id()));
        let mxl = Mxl::open_at(&dir).unwrap();
        let v = strata_mxl::Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        let id = strata_mxl::flow_id("test/fields");
        let mut w = mxl.video_writer(id, "test", &v).unwrap();
        let r = mxl.video_reader(id).unwrap();
        let stride = strata_mxl::v210_stride(1920);
        let mut clock = RtpTime::new(90_000);
        let mut placer = Placer::new(true, w.grain_rate());
        let (mut seen, mut late) = (0, 0);
        // Les trames 1 à 120 (impaires : du bas), la 40 (du haut) perdue ; chaque image porte son
        // numéro dans ses deux trames.
        let start = w.tai_ticks(90_000);
        for k in 1..=120u64 {
            let second = k % 2 == 1;
            // Prise 30 ms avant son arrivée.
            let rtp = (start + k * 1800 - 2700) as u32;
            while w.tai_ticks(90_000) < start + k * 1800 {
                std::thread::sleep(Duration::from_millis(1));
            }
            if k == 40 {
                placer.lost(second);
                continue;
            }
            let field = vec![(k / 2) as u8 + 1; stride * 540];
            let at = if second { None } else { clock.ticks(rtp, w.tai_ticks(90_000)) };
            match placer.place(second, rtp, at, w.last_index()) {
                Place::At(at) => {
                    w.write_grain_v210_at(&field, stride, second, at).unwrap();
                    if !second {
                        placer.wrote_top(rtp, w.last_index());
                    }
                }
                Place::Late => late += 1,
                Place::Orphan => {}
            }
            if let Some((a, b)) = r.with_latest(Duration::from_secs(2), |a, b| (a[0], b.map(|b| b[0]))) {
                assert!(a != 0 && b == Some(a), "trame {k}: haut {a}, bas {b:?}");
                seen += 1;
            }
        }
        assert_eq!(late, 0);
        assert!(seen > 110, "{seen}");
        // La dernière image entière (la trame 120, du haut, attend encore celle du bas).
        assert_eq!(r.with_latest(Duration::from_secs(2), |a, _| a[0]), Some(60));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_progressive_picture_whose_place_has_passed_is_skipped() {
        let mut p = Placer::new(false, (50, 1));
        let t = 90_000u64 * 1_700_000_000;
        let Place::At(Some(i)) = p.place(false, t as u32, Some(t), None) else { panic!() };
        assert_eq!(p.place(false, 0, Some(t + 1800), Some(i)), Place::At(Some(i + 1)));
        // Sa place est passée : sautée ; plus d'une seconde en arrière : reposée.
        assert_eq!(p.place(false, 0, Some(t + 1800), Some(i + 3)), Place::Late);
        assert!(matches!(p.place(false, 0, Some(t - 90_000 * 5), Some(i + 3)), Place::At(Some(_))));
        // Sans horodatage utilisable : à la suite.
        assert_eq!(p.place(false, 0, None, Some(i + 3)), Place::At(None));
    }

    #[test]
    fn a_sender_off_the_grid_lands_one_grain_after_the_other() {
        // 1080i50 (50 trames/s, 1800 ticks à 90 kHz) : un émetteur à une demi-trame de la grille,
        // dont les horodatages bougent de ±0,2 trame. Arrondi seul, deux trames tomberaient sur la
        // même place ; avec la phase gardée, chacune a la sienne.
        let base = 90_000u64 * 1_700_000_000 + 900;
        let jitter = [0i64, 360, -360, 300, -300, 200, -200, 359, -359, 0];
        let mut grid = GrainGrid::new();
        let first = grid.index(base, 90_000, 50, 1);
        for k in 1..200u64 {
            let t = (base + k * 1800) as i64 + jitter[k as usize % jitter.len()];
            assert_eq!(grid.index(t as u64, 90_000, 50, 1), first + k, "trame {k}");
        }
        // 59,94 (1501,5 ticks par trame) : les horodatages entiers ne font pas sauter de place.
        let mut grid = GrainGrid::new();
        let start = 90_000u64 * 1_700_000_000 + 750;
        let first = grid.index(start, 90_000, 60_000, 1001);
        for k in 1..500u64 {
            assert_eq!(grid.index(start + (k * 3003) / 2, 90_000, 60_000, 1001), first + k);
        }
        // Un émetteur qui part pour de bon (sa phase a bougé d'une demi-trame) : repris.
        let mut grid = GrainGrid::new();
        let a = grid.index(base, 90_000, 50, 1);
        let mut last = a;
        for k in 1..100u64 {
            last = grid.index(base + k * 1800 + 850, 90_000, 50, 1);
        }
        assert!(last == a + 99 || last == a + 100, "{a} {last}");
    }

    #[test]
    fn a_source_gone_to_another_rate_is_noticed() {
        // 1080p50 : 1800 ticks entre deux images.
        let mut w = RateWatch::new((50, 1));
        let mut t = 1_000u32;
        let mut step = |w: &mut RateWatch, d: u32| {
            t = t.wrapping_add(d);
            w.changed(t)
        };
        // À sa cadence, avec une image perdue de temps en temps : rien.
        for k in 0..500 {
            assert!(!step(&mut w, if k % 50 == 7 { 3600 } else { 1800 }));
        }
        // Des horodatages irréguliers (un émetteur logiciel) : rien non plus.
        for k in 0..500u32 {
            assert!(!step(&mut w, [900, 2700, 4000, 1800][(k % 4) as usize]));
            assert!(!step(&mut w, 1700 + (k * 37) % 200));
        }
        assert!(!step(&mut w, 1800));
        // Passée à 25 images/s : vu au bout de 100 images de suite.
        let seen = (0..200).position(|_| step(&mut w, 3600));
        assert_eq!(seen, Some(OTHER_RATE as usize - 1));
        // En 1080i50 (50 trames/s), une source passée en 59,94.
        let mut w = RateWatch::new((50, 1));
        assert_eq!((0..200).position(|_| step(&mut w, 1501)), Some(OTHER_RATE as usize));
    }

    #[test]
    fn audio_peaks_per_channel() {
        let mut p = Peaks::new(2);
        // Gauche à −6 dBFS, droite en silence ; rien avant 100 ms.
        assert!(p.add(&[0.5, 0.0, -0.25, 0.0]).is_none());
        p.at -= Duration::from_millis(150);
        let got = p.add(&[0.1, 0.0]).unwrap();
        assert_eq!(got, vec![0.5, 0.0]);
        assert_eq!((dbfs(got[0]), dbfs(got[1]), dbfs(1.0)), (-6.0, -120.0, 0.0));
        // Repart de zéro.
        p.at -= Duration::from_millis(150);
        assert_eq!(p.add(&[0.0, 0.0]).unwrap(), vec![0.0, 0.0]);
    }

    #[test]
    fn rtp_time_to_tai() {
        let now = 90_000u64 * 1_000_000_000;
        // Pris 30 ms avant maintenant.
        let mut c = RtpTime::new(90_000);
        assert_eq!(c.ticks((now - 2_700) as u32, now), Some(now - 2_700));
        // 37 s de décalage (TAI et UTC) : appris, puis retiré.
        let mut c = RtpTime::new(90_000);
        let shifted = now + 37 * 90_000 - 2_700;
        assert_eq!(c.ticks(shifted as u32, now), Some(now - 2_700));
        assert_eq!(c.ticks((shifted + 1_800) as u32, now + 1_800), Some(now - 900));
        // Une autre horloge (0,3 s d'écart) : posé à l'arrivée.
        let mut c = RtpTime::new(48_000);
        assert_eq!(c.ticks((now / 2 - 14_400) as u32, now / 2), None);
        // Un horodatage isolé hors fenêtre ne fait pas oublier le décalage appris.
        let mut c = RtpTime::new(90_000);
        assert_eq!(c.ticks(shifted as u32, now), Some(now - 2_700));
        assert_eq!(c.ticks((shifted + 90_000) as u32, now), None);
        assert_eq!(c.ticks((shifted + 1_800) as u32, now + 1_800), Some(now - 900));
    }
}
