//! Ce que les réglages demandent à MTL : files de la carte, ports, flux.
use super::*;

/// Les files de la carte d'un port média pour MTL : une par patte de flux, envoyée (`tx`) ou reçue
/// (`rx`). En DPDK et AF_XDP, MTL les ouvre toutes au départ et ne peut plus en ajouter (DPDK ne
/// se rouvre pas sans redémarrer le Core) ; avec les sockets du noyau, ce n'est qu'un plafond.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Queues {
    pub tx: u16,
    pub rx: u16,
}

/// Les files au plus par sens et par port en DPDK : 64 pattes (16 flux complets, vidéo, deux sons
/// et ANC), plus que ce que le débit d'un port tient en HD ; chaque file reçue prend ~8 Mo de
/// hugepages (comptées par `media::wanted`).
pub const DPDK_MAX_QUEUES: u16 = 64;

/// Les files d'avance sur ce que les flux réglés demandent : de quoi en ajouter sans redémarrer.
pub(super) const QUEUE_SPARE: u16 = 16;

/// Les ports média d'un flux (0 : port 1), dans l'ordre de ses pattes.
pub(super) fn leg_ports(mode: MediaMode, f: &crate::hardware::Flow, nports: usize) -> Vec<usize> {
    let mut ports: Vec<usize> = f.ports(mode).into_iter().map(|p| p.min(nports.max(1) - 1)).collect();
    // Reçu sans second réseau : l'adresse B, préparée, n'est pas écoutée par le port A.
    if f.direction == Direction::Input {
        ports.dedup();
    }
    ports
}

/// Les pattes demandées sur chaque port (envoyées, reçues) par tous les flux réglés, coupés ou non
/// (un flux allumé plus tard ne doit pas manquer de file).
pub fn queue_needs(cfg: &HardwareConfig) -> [Queues; 2] {
    let mut need = [Queues::default(); 2];
    for f in cfg.flows.iter().filter(|f| !f.unused && !(f.direction == Direction::Input && f.unset())) {
        for p in leg_ports(cfg.network.media_mode, f, 2) {
            let q = &mut need[p.min(1)];
            if f.direction == Direction::Input {
                q.rx += 1;
            } else {
                q.tx += 1;
            }
        }
    }
    need
}

/// Les files d'un port de la carte, d'après son pilote (AF_XDP : ses canaux, `ethtool -l`).
pub(super) fn channels_of(iface: &str) -> Option<u16> {
    let n = std::fs::read_dir(format!("/sys/class/net/{iface}/queues")).ok()?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("rx-")).count();
    (n > 0).then_some(n.min(u16::MAX as usize) as u16)
}

/// Les files à ouvrir sur un port : ce que les flux réglés demandent, plus de quoi en ajouter, au
/// plus ce que la carte peut donner. `channels` : ceux du port (AF_XDP).
pub fn queues_for(io: MediaIo, need: Queues, channels: Option<u16>) -> Queues {
    let want = |n: u16| (n + QUEUE_SPARE).max(32);
    match io {
        MediaIo::Dpdk => Queues { tx: want(need.tx).min(DPDK_MAX_QUEUES), rx: want(need.rx).min(DPDK_MAX_QUEUES) },
        // Une paire de files par canal de la carte, dont une gardée par MTL pour l'envoi du système.
        MediaIo::AfXdp => {
            let ch = channels.unwrap_or(16).max(2);
            Queues { tx: want(need.tx).min(ch - 1), rx: want(need.rx).min(ch) }
        }
        MediaIo::Kernel => Queues { tx: 128, rx: 128 },
        MediaIo::Off => Queues::default(),
    }
}

/// Les files de chaque port réglé (port 1, port 2).
pub fn queue_plan(cfg: &HardwareConfig) -> Vec<Queues> {
    let r = &cfg.network;
    let need = queue_needs(cfg);
    [&r.media1, &r.media2].iter().zip(need).filter(|(i, _)| !i.is_empty()).map(|(i, n)| queues_for(r.media_io, n, channels_of(i))).collect()
}

/// Ce qu'un port média tient en files de la carte : le plafond des flux qui peuvent s'ouvrir.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortCapacity {
    /// Les files ouvertes par MTL (ou qu'il ouvrira) ; None : sans plafond (sockets du noyau).
    pub open: Option<Queues>,
    /// Les pattes des flux réglés sur ce port.
    pub needed: Queues,
    /// Ce que la carte a donné au plus, si une ouverture a été refusée avant (DPDK).
    pub card: Option<Queues>,
    /// Receveurs et émetteurs complets (vidéo, deux sons, ANC : 4 files) qui tiennent encore.
    pub receivers_left: Option<u16>,
    pub senders_left: Option<u16>,
    /// MTL ouvert avec moins de files que les flux réglés n'en demandent : redémarrer le Core.
    pub restart: bool,
}

/// Les files d'un flux complet (vidéo, deux sons, ANC).
pub(super) const FULL_FLOW_LEGS: u16 = 4;

/// La capacité d'un port : `open` (None : sans plafond), `needed`, `card` (ce que la carte a donné).
pub(super) fn port_capacity(open: Option<Queues>, needed: Queues, card: Option<Queues>) -> PortCapacity {
    let limit = open.map(|o| match card {
        Some(c) => Queues { tx: if c.tx > 0 { o.tx.min(c.tx) } else { o.tx }, rx: if c.rx > 0 { o.rx.min(c.rx) } else { o.rx } },
        None => o,
    });
    PortCapacity {
        open,
        needed,
        card,
        receivers_left: limit.map(|l| l.rx.saturating_sub(needed.rx) / FULL_FLOW_LEGS),
        senders_left: limit.map(|l| l.tx.saturating_sub(needed.tx) / FULL_FLOW_LEGS),
        restart: limit.is_some_and(|l| needed.rx > l.rx || needed.tx > l.tx),
    }
}

/// Un port média pour MTL : son nom, son mode, son adresse et son masque.
pub(super) type MediaPort = (String, Pmd, Ipv4Addr, Ipv4Addr);

/// Ce qui fait ouvrir MTL : les ports et les flux. Un changement rouvre tout.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Plan {
    pub(super) ports: Vec<(String, Pmd, Ipv4Addr, Ipv4Addr)>,
    /// Les files de chaque port (prises à l'ouverture seulement : jamais une raison de rouvrir).
    pub(super) queues: Vec<Queues>,
    pub(super) flows: Vec<FlowPlan>,
    pub(super) tai_offset: u32,
    /// Le PTP intégré de MTL tient son heure (DPDK, le port PTP est un port média).
    pub(super) ptp: bool,
    /// Les flux mal réglés (format inconnu) : leur erreur, sans toucher aux autres.
    pub(super) bad: Vec<(String, String)>,
    pub(super) lead: Lead,
    /// Un port ouvert qui n'a plus d'adresse : MTL garde la sienne.
    pub(super) lost: Option<String>,
}

/// L'avance commune des flux envoyés.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Lead {
    /// Celle de l'envoi sur l'instant du contenu.
    pub(super) ns: u64,
    /// Pour le son : la cadence des images envoyées quand elles en ont une seule (grains par
    /// seconde `num/den`, grains par image) : son avance est arrondie comme la leur.
    pub(super) video_rate: Option<(u64, u64, u64)>,
}

/// Un nom, qui ne compte pas quand on compare deux flux.
#[derive(Debug, Clone, Default)]
pub(super) struct Label(pub(super) String);

impl PartialEq for Label {
    fn eq(&self, _: &Label) -> bool {
        true
    }
}

impl std::ops::Deref for Label {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Label {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct FlowPlan {
    pub(super) id: String,
    /// Hors de l'identité du flux : le renommer ne le coupe pas.
    pub(super) name: Label,
    /// Envoyé : le flux MXL lu (celui de l'appli, `2110/<id>`, ou un flux du serveur). Hors de
    /// l'identité du flux : une autre source passe au fil en marche, sans relancer la session MTL
    /// (voir `handover`).
    pub(super) mxl: crate::hardware::handover::Target<String>,
    pub(super) input: bool,
    pub(super) legs: Vec<(usize, Ipv4Addr, u16, Option<Ipv4Addr>)>,
    pub(super) payload_type: u8,
    pub(super) kind: Kind,
    pub(super) pacing: strata_mtl::Pacing,
    /// Vidéo JPEG XS (ST 2110-22) : ses bits par pixel.
    pub(super) jpegxs: Option<f32>,
    /// Reçu, sans format réglé : cherché dans les paquets (`Kind::Video` n'est alors que le
    /// format par défaut).
    pub(super) detect: bool,
    /// Envoyé en IPMX : ses rapports RTCP.
    pub(super) ipmx: Option<IpmxPlan>,
    /// Envoyé : son avance, la même pour tous les flux. Hors de l'identité du flux : une sortie
    /// allumée ou coupée ne relance pas les autres, l'avance leur est passée en marche.
    pub(super) lead: crate::hardware::handover::Target<Lead>,
    /// Le décalage TAI − UTC (s) : l'heure de MTL est TAI.
    pub(super) tai_offset: u32,
}

/// Les rapports RTCP d'un flux envoyé en IPMX (VSF TR-10-1 § 8.7).
#[derive(Debug, Clone)]
pub(super) struct IpmxPlan {
    pub(super) ssrc: u32,
    /// Le bloc d'information IPMX. Hors de l'identité du flux : la clock ref annoncée qui change
    /// (le verrou PTP) ne relance pas l'émetteur, son nouveau bloc lui est passé ([`Self::update`]).
    pub(super) block: Vec<u8>,
    /// Le nouveau bloc pour l'émetteur en marche, pris à son rapport suivant.
    pub(super) update: Arc<Mutex<Option<Vec<u8>>>>,
    /// Par patte : l'adresse de l'interface du port média, l'adresse et le port du flux.
    pub(super) legs: Vec<(Ipv4Addr, std::net::SocketAddrV4)>,
    /// Le décalage TAI − UTC (s) : l'heure interne est TAI.
    pub(super) tai_offset: u32,
    /// Octets et paquets RTP d'une image (ou d'un bloc de son), pour les compteurs du rapport.
    pub(super) packets: u32,
    pub(super) octets: u32,
}

impl PartialEq for IpmxPlan {
    fn eq(&self, o: &IpmxPlan) -> bool {
        (self.ssrc, &self.legs, self.tai_offset, self.packets, self.octets) == (o.ssrc, &o.legs, o.tai_offset, o.packets, o.octets)
    }
}

/// Le nom d'un port pour MTL, son adresse et son masque.
/// « 10.10.1.21/24 » (sans préfixe : /24) : l'adresse et son masque.
pub fn media_cidr(s: &str) -> Option<(Ipv4Addr, Ipv4Addr)> {
    let (ip, bits) = s.split_once('/').unwrap_or((s, "24"));
    let bits: u32 = bits.trim().parse().ok().filter(|b| *b <= 32)?;
    let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
    let ip: Ipv4Addr = ip.trim().parse().ok()?;
    (!ip.is_unspecified() && !ip.is_multicast()).then_some((ip, Ipv4Addr::from(mask)))
}

/// L'adresse d'un port média en DPDK (le noyau ne le voit plus) : une seule par port, son adresse
/// fixe (Système › Réseau › Interfaces, `fixed`) ; sans elle, celle gardée dans les réglages du
/// ST 2110 (`given`, d'avant), sinon celle que le noyau lui donne encore (`kernel`, avant son
/// passage en DPDK).
pub fn dpdk_address(iface: &str, given: &str, fixed: &crate::hardware::ip::Wanted, kernel: Option<&str>) -> Option<String> {
    let given = Some(given.trim()).filter(|g| !g.is_empty()).map(str::to_string);
    fixed
        .interfaces
        .iter()
        .find(|i| i.name == iface && i.mode == crate::hardware::ip::Mode::Static)
        .and_then(|i| i.addresses.first().cloned())
        .or(given)
        .or_else(|| kernel.map(str::to_string))
        .filter(|a| media_cidr(a).is_some())
}

/// L'adresse d'un port média DPDK d'après ce que le serveur sait maintenant.
pub fn dpdk_address_now(iface: &str, given: &str) -> Option<String> {
    let kernel = net::nics().into_iter().find(|n| n.name == iface).and_then(|n| n.ipv4.first().cloned());
    dpdk_address(iface, given, &crate::hardware::ip::read_wanted(), kernel.as_deref())
}

/// Le message d'un port média DPDK sans adresse.
pub fn no_address(iface: &str) -> String {
    format!("{iface}: give it a fixed address (System › Network › Interfaces), the kernel no longer sees it in DPDK")
}

pub(super) fn port_of(io: MediaIo, iface: &str, address: &str) -> Result<(String, Pmd, Ipv4Addr, Ipv4Addr), String> {
    if iface.is_empty() {
        return Err("choose the media ports in Flows › 2110 › Settings".into());
    }
    match io {
        MediaIo::Dpdk => {
            // Déjà en DPDK, le noyau ne le voit plus : son adresse PCI est gardée.
            let pci = crate::hardware::media::pci_of(iface, &crate::hardware::media::read_wanted()).ok_or(format!("{iface}: its PCI address is unknown"))?;
            let (ip, mask) = dpdk_address_now(iface, address).as_deref().and_then(media_cidr).ok_or_else(|| no_address(iface))?;
            Ok((pci, Pmd::Dpdk, ip, mask))
        }
        MediaIo::Kernel | MediaIo::AfXdp => {
            let nic = net::nics().into_iter().find(|n| n.name == iface);
            let (ip, mask) = nic.as_ref().and_then(|n| n.ipv4.first().and_then(|c| media_cidr(c))).ok_or(format!("{iface} has no IPv4 address"))?;
            let (prefix, pmd) = if io == MediaIo::Kernel { ("kernel", Pmd::Kernel) } else { ("native_af_xdp", Pmd::AfXdp) };
            Ok((format!("{prefix}:{iface}"), pmd, ip, mask))
        }
        MediaIo::Off => Err("off".into()),
    }
}

/// Le port ouvert `held` est-il cette interface du noyau ? (En DPDK, l'adresse vient des réglages :
/// elle ne se perd pas.)
pub(super) fn same_port(held: &MediaPort, io: MediaIo, iface: &str) -> bool {
    let pmd = match io {
        MediaIo::Kernel => Pmd::Kernel,
        MediaIo::AfXdp => Pmd::AfXdp,
        MediaIo::Dpdk | MediaIo::Off => return false,
    };
    held.1 == pmd && held.0.split_once(':').is_some_and(|(_, name)| name == iface)
}

/// Chaque port média réglé, tel que MTL le prendrait : son adresse, ou pourquoi il ne le peut pas
/// (Système › Réseau, à côté du port).
pub fn port_report(cfg: &HardwareConfig) -> Vec<serde_json::Value> {
    let r = &cfg.network;
    [(&r.media1, &r.media1_address), (&r.media2, &r.media2_address)]
        .into_iter()
        .filter(|(iface, _)| !iface.is_empty() && r.media_io != MediaIo::Off)
        .map(|(iface, address)| match port_of(r.media_io, iface, address) {
            Ok((_, _, ip, mask)) => {
                serde_json::json!({ "iface": iface, "address": format!("{ip}/{}", u32::from(mask).count_ones()), "error": null })
            }
            Err(e) => serde_json::json!({ "iface": iface, "address": null, "error": e }),
        })
        .collect()
}

/// La marge (un créneau n'est pris que s'il commence au moins tant après maintenant) et l'avance
/// de remise à MTL, pour des créneaux de `period_ns` : deux périodes et deux et demie, à 40 et 50 ms
/// au plus (l'avance du contenu, 80 ms, doit laisser à la source le temps d'écrire).
/// Ce que chaque fil d'envoi de MTL prend au plus, en Mb/s, quand les paquets partent par le
/// logiciel : le plus gros flux vidéo envoyé (un fil le tient seul), 1 400 au moins (un 1080i50,
/// 1 070 Mb/s, seul sur son fil) ; 0 sans vidéo envoyée (le réglage de MTL).
pub(super) fn sch_quota_mbs(flows: &[FlowPlan]) -> u32 {
    let biggest = flows
        .iter()
        .filter(|f| !f.input)
        .filter_map(|f| match &f.kind {
            Kind::Video(v) => Some(match f.jpegxs {
                Some(bpp) => crate::hardware::capacity::jpegxs_mbps(v.width, v.height, v.rate, bpp),
                None => crate::hardware::capacity::video_mbps(v.width, v.height, v.rate),
            }),
            _ => None,
        })
        .fold(0.0f64, f64::max);
    quota_for(biggest)
}

pub(super) fn quota_for(biggest_mbps: f64) -> u32 {
    if biggest_mbps <= 0.0 {
        0
    } else {
        (biggest_mbps * 1.05).max(1400.0).ceil() as u32
    }
}

/// Le SSRC d'un flux : stable (d'après son identifiant), jamais 0.
pub(super) fn ssrc_of(id: &str) -> u32 {
    let d = ring::digest::digest(&ring::digest::SHA256, id.as_bytes());
    u32::from_be_bytes(d.as_ref()[..4].try_into().unwrap()) | 1
}

/// `ipmx` : l'horloge de référence à annoncer (`ts-refclk`) quand IPMX est actif.
/// Ce qu'il faut ouvrir d'après les réglages ; None : rien (mode « Off », aucun flux vidéo ou son).
/// `held` : les ports avec lesquels MTL est ouvert. Il ne se rouvre pas sans redémarrer le Core : un
/// port qui perd un moment son adresse garde la sienne, l'autre réseau continue.
pub(super) fn plan(cfg: &HardwareConfig, ipmx: Option<&str>, held: Option<&[MediaPort]>) -> Result<Option<Plan>, String> {
    let r = &cfg.network;
    if r.media_io == MediaIo::Off {
        return Ok(None);
    }
    let video: Vec<_> = cfg.flows.iter().filter(|f| f.enabled && !f.unused && !(f.direction == Direction::Input && f.unset())).collect();
    if video.is_empty() && r.media1.is_empty() {
        return Ok(None);
    }
    // Les deux ports réglés sont ouverts, que les flux du moment s'en servent ou non : MTL (DPDK)
    // ne se rouvre pas sans redémarrer le Core, couper ou ajouter un flux ne doit pas changer ses
    // ports.
    let two = video.iter().any(|f| f.ports(r.media_mode).contains(&1));
    let mut lost = None;
    let mut port = |i: usize, iface: &str, address: &str| {
        port_of(r.media_io, iface, address).or_else(|e| match held.and_then(|h| h.get(i)).filter(|p| same_port(p, r.media_io, iface)) {
            Some(p) => {
                lost.get_or_insert(e);
                Ok(p.clone())
            }
            None => Err(e),
        })
    };
    let mut ports = vec![port(0, &r.media1, &r.media1_address)?];
    if !r.media2.is_empty() {
        match port(1, &r.media2, &r.media2_address) {
            // Ouvert sans lui (il n'avait pas encore d'adresse), et rien ne s'en sert : MTL reste
            // ouvert tel quel.
            Ok(_) if !two && held.is_some_and(|h| h.len() == 1) => {}
            Ok(p) => ports.push(p),
            Err(e) if two => return Err(e),
            Err(_) => {}
        }
    }
    let mut flows = Vec::new();
    let mut bad = Vec::new();
    let sent = cfg.send_flows();
    // La cadence des images envoyées, si elles n'en ont qu'une : l'avance du son suit la leur.
    let mut rates: Vec<(u64, u64, u64)> = video
        .iter()
        .filter(|f| f.direction == Direction::Output && f.essence == Essence::Video)
        .filter_map(|f| cfg.video_of(f))
        .map(|(_, _, (num, den), interlaced)| {
            let k = 1 + interlaced as u64;
            let g = gcd(num as u64 * k, den.max(1) as u64);
            (num as u64 * k / g, den.max(1) as u64 / g, k)
        })
        .collect();
    rates.sort_unstable();
    rates.dedup();
    let video_rate = if rates.len() == 1 { rates.first().copied() } else { None };
    // Le contenu lu trois images derrière l'image en cours, comme les autres sorties (la synchro
    // d'image) : la même avance pour tous les flux, pour qu'image et son restent calés.
    let lead = Lead { ns: content_lead_ns(&rates), video_rate };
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
        // Rouge (ou la seule adresse) puis bleue, chacune par son port.
        let addrs = [(f.red, f.source), (f.blue.unwrap_or(f.red), f.source_blue)];
        let legs: Vec<_> = leg_ports(r.media_mode, f, ports.len()).into_iter().zip(addrs).map(|(p, (a, src))| (p, *a.ip(), a.port(), src)).collect();
        // IPMX : les rapports RTCP des flux envoyés, vidéo et son (le JPEG XS sans bloc de média :
        // TR-10-1/2/3 n'en définissent pas pour lui).
        let ipmx_plan = match (ipmx, f.direction, &kind) {
            (Some(refclk), Direction::Output, Kind::Video(_) | Kind::Audio(_)) => {
                let media = match &kind {
                    Kind::Video(v) if f.jpegxs().is_none() => {
                        let (htotal, vtotal, pixel_clock) = crate::hardware::ipmx::video_totals(v.width, v.height, v.rate, v.interlaced);
                        crate::hardware::ipmx::MediaInfo::Video(crate::hardware::ipmx::VideoInfo {
                            sampling: "YCbCr-4:2:2".into(),
                            depth: 10,
                            // Comme le SDP (`PM=2110BPM`) : MTL envoie en mode bloc.
                            gpm: false,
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
                    Kind::Audio(a) => crate::hardware::ipmx::MediaInfo::Audio(crate::hardware::ipmx::AudioInfo {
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
                    _ => crate::hardware::ipmx::MediaInfo::None,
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
                    block: crate::hardware::ipmx::info_block(refclk, "direct=0", 0, &media),
                    update: Arc::default(),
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
            name: Label(f.name.clone()),
            mxl: crate::hardware::handover::Target::new(sent.get(&f.id).cloned().unwrap_or_else(|| format!("2110/{}", f.id))),
            input: f.direction == Direction::Input,
            legs,
            payload_type: f.pt(),
            kind,
            pacing: f.mtl_pacing(),
            jpegxs: f.jpegxs(),
            detect: f.detects(),
            ipmx: ipmx_plan,
            lead: crate::hardware::handover::Target::new(lead),
            tai_offset: cfg.ptp.tai_offset,
        });
    }
    let mut queues = queue_plan(cfg);
    queues.truncate(ports.len());
    Ok(Some(Plan { ports, queues, flows, tai_offset: cfg.ptp.tai_offset, ptp: crate::hardware::mtl_ptp::by_mtl(cfg), bad, lead, lost }))
}
