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
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mtl::{Leg, Mtl, Pmd, Port};
use strata_mxl::Mxl;

use super::{mtl_safe, net, Direction, Essence, HardwareConfig, MediaIo, MediaMode};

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
    /// Envoyé : images (blocs de son) dont la source était en retard (la précédente répétée, ou du
    /// silence), créneaux sautés (le Core en retard : rien à cette époque, jamais rattrapé d'un
    /// coup), recalages sur l'heure (elle a sauté).
    pub source_late: u64,
    pub missed_slots: u64,
    pub resyncs: u64,
    /// Envoyé (vidéo) : les compteurs de MTL et le cadencement qu'il applique (ST 2110-21).
    pub mtl_tx: Option<TxIo>,
    /// Envoyé : la nouvelle source attendue (préchauffe : l'ancienne part jusqu'à sa première
    /// image).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<String>,
    pub error: Option<String>,
    /// La lecture précédente des compteurs (instant, octets, paquets, octets de chaque patte) :
    /// les débits.
    #[serde(skip)]
    prev: Option<(std::time::Instant, u64, u64, [u64; 2])>,
    /// Son : la crête de chaque canal (linéaire, 0 à 1) des 100 dernières ms, et quand.
    #[serde(skip)]
    peaks: Option<(Instant, Vec<f32>)>,
}

/// Les compteurs de MTL d'un émetteur vidéo (voir `strata_mtl::TxStats`).
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TxIo {
    pub sent: u64,
    /// Jetées par MTL : arrivées plus d'une image après leur instant.
    pub dropped: u64,
    pub epoch_drop: u64,
    pub epoch_onward: u64,
    pub bad_timestamp: u64,
    pub troffset_mismatch: u64,
    pub troffset_us: f64,
    pub trs_us: f64,
    pub vrx: u32,
}

impl From<strata_mtl::TxStats> for TxIo {
    fn from(t: strata_mtl::TxStats) -> TxIo {
        let r = |x: f64| (x * 1000.0).round() / 1000.0;
        TxIo {
            sent: t.sent,
            dropped: t.dropped,
            epoch_drop: t.epoch_drop,
            epoch_onward: t.epoch_onward,
            bad_timestamp: t.bad_timestamp,
            troffset_mismatch: t.troffset_mismatch,
            troffset_us: r(t.troffset_us),
            trs_us: r(t.trs_us),
            vrx: t.vrx,
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LegIo {
    pub packets: u64,
    pub lost: u64,
    /// Le débit reçu sur cette patte à la dernière seconde (Mb/s, avant 2022-7) ; None : pas encore
    /// mesuré (une seule lecture), ou la réception ne compte pas ses octets.
    pub mbps: Option<f64>,
}

impl IoStatus {
    fn count(&mut self, st: strata_mtl::RxStats, legs: usize) {
        self.count_at(st, legs, std::time::Instant::now());
    }

    fn count_at(&mut self, st: strata_mtl::RxStats, legs: usize, now: std::time::Instant) {
        self.packets = st.received;
        self.lost = st.lost;
        self.unrecovered = st.unrecovered;
        // Le débit de chaque patte reste celui de la dernière mesure jusqu'à la suivante.
        let old: Vec<Option<f64>> = self.legs.iter().map(|l| l.mbps).collect();
        self.legs = st.legs.iter().take(legs).enumerate().map(|(i, &(packets, lost))| LegIo { packets, lost, mbps: old.get(i).copied().flatten() }).collect();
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
        let bytes: u64 = st.bytes.iter().take(legs.max(1)).sum();
        let pkts: u64 = st.legs.iter().take(legs.max(1)).map(|l| l.0).sum();
        if let Some((t, b0, p0, l0)) = self.prev {
            let dt = now.duration_since(t).as_secs_f64();
            if dt >= 0.2 && bytes >= b0 && pkts >= p0 && (bytes > 0 || pkts > 0) {
                let mbps = (bytes - b0) as f64 * 8.0 / dt / 1e6;
                let pps = (pkts - p0) as f64 / dt;
                let r = |x: f64| (x * 100.0).round() / 100.0;
                // Par patte : seulement quand la réception compte ses octets.
                if bytes > 0 {
                    for (i, l) in self.legs.iter_mut().enumerate().take(2) {
                        l.mbps = st.bytes[i].checked_sub(l0[i]).map(|d| r(d as f64 * 8.0 / dt / 1e6));
                    }
                }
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
        self.prev = Some((now, bytes, pkts, st.bytes));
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
const QUEUE_SPARE: u16 = 16;

/// Les ports média d'un flux (0 : port 1), dans l'ordre de ses pattes.
fn leg_ports(mode: MediaMode, f: &super::Flow, nports: usize) -> Vec<usize> {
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
fn channels_of(iface: &str) -> Option<u16> {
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
const FULL_FLOW_LEGS: u16 = 4;

/// La capacité d'un port : `open` (None : sans plafond), `needed`, `card` (ce que la carte a donné).
fn port_capacity(open: Option<Queues>, needed: Queues, card: Option<Queues>) -> PortCapacity {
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
type MediaPort = (String, Pmd, Ipv4Addr, Ipv4Addr);

/// Ce qui fait ouvrir MTL : les ports et les flux. Un changement rouvre tout.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    ports: Vec<(String, Pmd, Ipv4Addr, Ipv4Addr)>,
    /// Les files de chaque port (prises à l'ouverture seulement : jamais une raison de rouvrir).
    queues: Vec<Queues>,
    flows: Vec<FlowPlan>,
    tai_offset: u32,
    /// Le PTP intégré de MTL tient son heure (DPDK, le port PTP est un port média).
    ptp: bool,
    /// Les flux mal réglés (format inconnu) : leur erreur, sans toucher aux autres.
    bad: Vec<(String, String)>,
    lead: Lead,
    /// Un port ouvert qui n'a plus d'adresse : MTL garde la sienne.
    lost: Option<String>,
}

/// L'avance commune des flux envoyés.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Lead {
    /// Celle de l'envoi sur l'instant du contenu.
    ns: u64,
    /// Pour le son : la cadence des images envoyées quand elles en ont une seule (grains par
    /// seconde `num/den`, grains par image) : son avance est arrondie comme la leur.
    video_rate: Option<(u64, u64, u64)>,
}

/// Un nom, qui ne compte pas quand on compare deux flux.
#[derive(Debug, Clone, Default)]
struct Label(String);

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
struct FlowPlan {
    id: String,
    /// Hors de l'identité du flux : le renommer ne le coupe pas.
    name: Label,
    /// Envoyé : le flux MXL lu (celui de l'appli, `2110/<id>`, ou un flux du serveur). Hors de
    /// l'identité du flux : une autre source passe au fil en marche, sans relancer la session MTL
    /// (voir `handover`).
    mxl: super::handover::Target<String>,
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
    /// Envoyé : son avance, la même pour tous les flux. Hors de l'identité du flux : une sortie
    /// allumée ou coupée ne relance pas les autres, l'avance leur est passée en marche.
    lead: super::handover::Target<Lead>,
    /// Le décalage TAI − UTC (s) : l'heure de MTL est TAI.
    tai_offset: u32,
}

/// Les rapports RTCP d'un flux envoyé en IPMX (VSF TR-10-1 § 8.7).
#[derive(Debug, Clone)]
struct IpmxPlan {
    ssrc: u32,
    /// Le bloc d'information IPMX. Hors de l'identité du flux : la clock ref annoncée qui change
    /// (le verrou PTP) ne relance pas l'émetteur, son nouveau bloc lui est passé ([`Self::update`]).
    block: Vec<u8>,
    /// Le nouveau bloc pour l'émetteur en marche, pris à son rapport suivant.
    update: Arc<Mutex<Option<Vec<u8>>>>,
    /// Par patte : l'adresse de l'interface du port média, l'adresse et le port du flux.
    legs: Vec<(Ipv4Addr, std::net::SocketAddrV4)>,
    /// Le décalage TAI − UTC (s) : l'heure interne est TAI.
    tai_offset: u32,
    /// Octets et paquets RTP d'une image (ou d'un bloc de son), pour les compteurs du rapport.
    packets: u32,
    octets: u32,
}

impl PartialEq for IpmxPlan {
    fn eq(&self, o: &IpmxPlan) -> bool {
        (self.ssrc, &self.legs, self.tai_offset, self.packets, self.octets) == (o.ssrc, &o.legs, o.tai_offset, o.packets, o.octets)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Video(strata_mtl::Video),
    Audio(strata_mtl::Audio),
    /// Données annexes (2110-40), au rythme de cette vidéo.
    Data(strata_mtl::Video),
}

struct Running {
    /// Les ports, le décalage TAI et le PTP (le sien ou non) avec lesquels MTL est ouvert.
    ports: (Vec<MediaPort>, u32, bool),
    /// Les files ouvertes sur chaque port, et le mode des ports.
    queues: Vec<Queues>,
    io: MediaIo,
    /// Ce que la carte a vraiment donné, quand une ouverture a échoué avant la fin des files (MTL
    /// s'arrête au maximum de la carte) : les pattes ouvertes à ce moment.
    card: Vec<Queues>,
    flows: HashMap<String, FlowRun>,
    /// Les cœurs de MTL et des fils d'envoi.
    cpus: Cpus,
    // Lâché après les fils : ses sessions sont fermées par eux.
    mtl: Arc<Mtl>,
}

impl Running {
    /// Les pattes ouvertes sur chaque port (envoyées, reçues), `but` excepté.
    fn used(&self, but: Option<&str>) -> Vec<Queues> {
        let mut used = vec![Queues::default(); self.queues.len()];
        for f in self.flows.values().filter(|f| Some(f.plan.id.as_str()) != but && !f.thread.is_finished()) {
            for (p, ..) in &f.plan.legs {
                if let Some(q) = used.get_mut(*p) {
                    if f.plan.input {
                        q.rx += 1;
                    } else {
                        q.tx += 1;
                    }
                }
            }
        }
        used
    }

    /// Pourquoi `f` ne peut pas s'ouvrir faute de file de la carte (None : il le peut).
    fn no_queue(&self, f: &FlowPlan) -> Option<String> {
        if self.io == MediaIo::Kernel {
            return None;
        }
        let used = self.used(Some(&f.id));
        for (p, ..) in &f.legs {
            let (Some(open), Some(u)) = (self.queues.get(*p), used.get(*p)) else { continue };
            let (open, u, what) = if f.input { (open.rx, u.rx, "receive") } else { (open.tx, u.tx, "send") };
            if u >= open {
                return Some(format!(
                    "media port {}: all {open} {what} queues opened by MTL are in use (one per flow leg): restart Strata Core so that it opens more",
                    p + 1
                ));
            }
        }
        None
    }

    /// Plus de files servent que ce qu'un refus avait fait croire : la carte en a d'autres.
    fn recount(&mut self) {
        let mut used = vec![Queues::default(); self.card.len()];
        for f in self.flows.values().filter(|f| !f.thread.is_finished() && f.started.elapsed() >= Duration::from_secs(3)) {
            for (p, ..) in &f.plan.legs {
                if let Some(q) = used.get_mut(*p) {
                    *(if f.plan.input { &mut q.rx } else { &mut q.tx }) += 1;
                }
            }
        }
        for (c, u) in self.card.iter_mut().zip(used) {
            if u.rx > c.rx {
                c.rx = 0;
            }
            if u.tx > c.tx {
                c.tx = 0;
            }
        }
    }

    /// Une ouverture de `f` a échoué : en DPDK, si des files devaient rester libres, la carte en a
    /// donné moins (MTL s'arrête à son maximum) ; retenu, et dit avec l'erreur.
    fn failed(&mut self, f: &FlowPlan, e: &str) -> Option<String> {
        if self.io != MediaIo::Dpdk || !(e.contains("cannot receive") || e.contains("cannot send")) {
            return None;
        }
        let used = self.used(Some(&f.id));
        let p = f.legs.first()?.0;
        let (u, c) = (used.get(p)?, self.card.get_mut(p)?);
        let n = if f.input { u.rx } else { u.tx };
        if n == 0 {
            return None;
        }
        if f.input {
            c.rx = n;
        } else {
            c.tx = n;
        }
        Some(format!("media port {}: the card may have no more {} queues ({n} in use)", p + 1, if f.input { "receive" } else { "send" }))
    }
}

struct FlowRun {
    plan: FlowPlan,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    started: Instant,
}

/// La fin du problème quand MTL n'a pas démarré en DPDK et que le mode sûr est noté : le Core
/// redémarre tout de suite, ou le prendra à son prochain redémarrage.
const SAFE_RESTART: &str = ": restarting Strata Core in safe mode";
const SAFE_NEXT: &str = ": safe mode at the next Strata Core restart";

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
    /// Ce qui a été dit au journal en dernier (une ligne par changement, pas en boucle).
    told: Mutex<Option<String>>,
    /// Les réglages veulent MTL (un mode autre que « Non », ST 2110 en marche).
    wanted: AtomicBool,
    /// À appeler quand un flux envoyé voit sa source changer de format : les réglages sont revus
    /// sans attendre (le flux suit sa source).
    kick: Mutex<Option<Kick>>,
    /// Le plafond des files d'envoi que MTL prendra (0 : aucun) : mode sûr ou STRATA_MTL_TXQ.
    txq_cap: AtomicU16,
    /// MTL ouvert en mode sûr dans ce processus.
    safe_open: AtomicBool,
}

/// Un flux en marche que le nouveau plan garde tel quel (même identité : sa source n'en fait pas
/// partie). Sinon il est arrêté (puis relancé s'il est encore voulu).
fn kept(running: &FlowPlan, plan: &[FlowPlan]) -> bool {
    plan.iter().any(|p| p.id == running.id && p == running)
}

/// Les flux envoyés gardés dont la source change : (id, la nouvelle source).
fn retarget(running: &HashMap<String, FlowRun>, plan: &[FlowPlan]) -> Vec<(String, String)> {
    retarget_plans(running.values().map(|f| &f.plan), plan)
}

fn retarget_plans<'a>(running: impl Iterator<Item = &'a FlowPlan>, plan: &[FlowPlan]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for r in running.filter(|r| !r.input) {
        if let Some(p) = plan.iter().find(|p| p.id == r.id && *p == r) {
            let new = p.mxl.get();
            if r.mxl.get() != new {
                v.push((r.id.clone(), new));
            }
        }
    }
    v
}

/// Demande une révision des réglages (voir `Engine::kick`).
pub type Kick = Arc<dyn Fn() + Send + Sync>;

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
pub fn dpdk_address(iface: &str, given: &str, fixed: &super::ip::Wanted, kernel: Option<&str>) -> Option<String> {
    let given = Some(given.trim()).filter(|g| !g.is_empty()).map(str::to_string);
    fixed
        .interfaces
        .iter()
        .find(|i| i.name == iface && i.mode == super::ip::Mode::Static)
        .and_then(|i| i.addresses.first().cloned())
        .or(given)
        .or_else(|| kernel.map(str::to_string))
        .filter(|a| media_cidr(a).is_some())
}

/// L'adresse d'un port média DPDK d'après ce que le serveur sait maintenant.
pub fn dpdk_address_now(iface: &str, given: &str) -> Option<String> {
    let kernel = net::nics().into_iter().find(|n| n.name == iface).and_then(|n| n.ipv4.first().cloned());
    dpdk_address(iface, given, &super::ip::read_wanted(), kernel.as_deref())
}

/// Le message d'un port média DPDK sans adresse.
pub fn no_address(iface: &str) -> String {
    format!("{iface}: give it a fixed address (System › Network › Interfaces), the kernel no longer sees it in DPDK")
}

fn port_of(io: MediaIo, iface: &str, address: &str) -> Result<(String, Pmd, Ipv4Addr, Ipv4Addr), String> {
    if iface.is_empty() {
        return Err("choose the media ports in Flows › 2110 › Settings".into());
    }
    match io {
        MediaIo::Dpdk => {
            // Déjà en DPDK, le noyau ne le voit plus : son adresse PCI est gardée.
            let pci = super::media::pci_of(iface, &super::media::read_wanted()).ok_or(format!("{iface}: its PCI address is unknown"))?;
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
fn same_port(held: &MediaPort, io: MediaIo, iface: &str) -> bool {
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

/// L'horloge des flux envoyés (ST 2110-10/-21). L'envoi suit l'heure de MTL (TAI, tenue par PTP),
/// pas l'appli : un créneau par époque de MTL (une image, une trame en entrelacé, un bloc de son),
/// toujours le suivant ([`Slots`]), horodaté à son époque exacte. Chaque créneau porte le contenu
/// posé dans MXL une avance fixe plus tôt (la même pour tous les flux : image et son restent
/// calés) ; une source en retard fait répéter l'image d'avant (ou un bloc muet), jamais décaler ni
/// rattraper. IPMX : le rapport RTCP de chaque image part juste avant elle (pendant la précédente).
struct TxClock {
    /// L'heure de MTL (TAI) moins celle de MXL, en secondes entières (la même horloge, l'une en
    /// TAI, l'autre parfois en UTC). Revue chaque seconde ([`Self::refresh`]) : le décalage TAI
    /// du noyau peut être posé après le départ.
    offset: i64,
    checked: Instant,
    /// L'avance commune : la voulue, et celle en cours.
    lead: super::handover::Target<Lead>,
    now_lead: Lead,
    /// Un créneau n'est pris que s'il commence au moins `margin_ns` après maintenant.
    margin_ns: u64,
    /// L'image (le bloc) est remise à MTL `ahead_ns` avant son époque : MTL la garde jusque-là
    /// (cadencement par l'appelant), un retard du fil ne la met pas en retard.
    ahead_ns: u64,
    tai_offset_ns: u64,
    rep: Option<super::ipmx::Reporter>,
    /// Un nouveau bloc IPMX (la clock ref annoncée a changé).
    update: Option<Arc<Mutex<Option<Vec<u8>>>>>,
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
        let (margin_ns, ahead_ns) = hand_ahead(period_ns);
        let mut c = TxClock {
            offset: 0,
            checked: Instant::now(),
            now_lead: f.lead.get(),
            lead: f.lead.clone(),
            margin_ns,
            ahead_ns,
            tai_offset_ns: f.tai_offset as u64 * 1_000_000_000,
            rep,
            update: f.ipmx.as_ref().map(|p| p.update.clone()),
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
            tracing::warn!("{} : les horloges MTL et MXL diffèrent de {} ms au-delà des secondes entières", f.name, (d - c.offset) / 1_000_000);
        }
        c
    }

    /// Revoit le décalage MTL − MXL et l'avance commune (une fois par seconde au plus) ; vrai si
    /// l'un a changé (le contenu de chaque créneau change d'autant : l'appelant recalcule son
    /// avance).
    fn refresh(&mut self, mxl: &Mxl, name: &str) -> bool {
        if self.checked.elapsed() < Duration::from_secs(1) {
            return false;
        }
        self.checked = Instant::now();
        let lead = self.lead.get();
        let moved = lead != self.now_lead;
        self.now_lead = lead;
        let d = self.now() as i64 - mxl.now_ns() as i64;
        // À une demi-seconde près : le même décalage (les deux heures lues à des instants voisins).
        if (d - self.offset).abs() < 500_000_000 {
            return moved;
        }
        let offset = (d as f64 / 1e9).round() as i64 * 1_000_000_000;
        if offset == self.offset {
            return moved;
        }
        tracing::warn!("{name} : l'horloge MXL a bougé de {} s par rapport à l'horloge MTL ; suivie", (self.offset - offset) / 1_000_000_000);
        self.offset = offset;
        true
    }

    /// L'heure de MTL (TAI), en ns : celle de son PTP quand il le tient, sinon celle du système.
    fn now(&self) -> u64 {
        if let Some(t) = super::mtl_ptp::time_ns() {
            return t;
        }
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) + self.tai_offset_ns
    }

    /// L'avance du contenu sur l'envoi, en unités à `num/den` par seconde, arrondie à un multiple
    /// de `step` (en entrelacé, 2 : une trame du haut reste sur une époque paire). Le contenu du
    /// créneau `e` est l'unité `e − avance` de MXL.
    fn lead_units(&self, num: u64, den: u64, step: u64) -> i64 {
        lead_units(self.offset + self.now_lead.ns as i64, num, den, step)
    }

    /// Attend `ahead_ns` avant l'époque `ts` : MTL reçoit l'image en avance et la garde jusqu'à son
    /// époque (cadencement par l'appelant) ; pas plus tôt (ses tampons sont comptés). IPMX : son
    /// rapport RTCP part alors.
    fn report(&mut self, ts: u64) {
        let now = self.now();
        if ts > now + self.ahead_ns {
            // À échéance absolue : le fil suspendu juste avant de dormir ne dort pas plus.
            super::rt::sleep(Duration::from_nanos((ts - self.ahead_ns - now).min(1_000_000_000)));
        }
        if let Some(r) = self.rep.as_mut() {
            if let Some(b) = self.update.as_ref().and_then(|u| u.lock().unwrap_or_else(|e| e.into_inner()).take()) {
                r.set_block(b);
            }
            r.report(ts, super::ipmx::rtp_of(ts, self.rate), self.packets, self.octets);
        }
    }
}

/// La marge (un créneau n'est pris que s'il commence au moins tant après maintenant) et l'avance
/// de remise à MTL, pour des créneaux de `period_ns` : deux périodes et deux et demie, à 40 et 50 ms
/// au plus (l'avance du contenu, 80 ms, doit laisser à la source le temps d'écrire).
/// Ce que chaque fil d'envoi de MTL prend au plus, en Mb/s, quand les paquets partent par le
/// logiciel : le plus gros flux vidéo envoyé (un fil le tient seul), 1 400 au moins (un 1080i50,
/// 1 070 Mb/s, seul sur son fil) ; 0 sans vidéo envoyée (le réglage de MTL).
fn sch_quota_mbs(flows: &[FlowPlan]) -> u32 {
    let biggest = flows
        .iter()
        .filter(|f| !f.input)
        .filter_map(|f| match &f.kind {
            Kind::Video(v) => Some(match f.jpegxs {
                Some(bpp) => super::capacity::jpegxs_mbps(v.width, v.height, v.rate, bpp),
                None => super::capacity::video_mbps(v.width, v.height, v.rate),
            }),
            _ => None,
        })
        .fold(0.0f64, f64::max);
    quota_for(biggest)
}

fn quota_for(biggest_mbps: f64) -> u32 {
    if biggest_mbps <= 0.0 {
        0
    } else {
        (biggest_mbps * 1.05).max(1400.0).ceil() as u32
    }
}

fn hand_ahead(period_ns: u64) -> (u64, u64) {
    let margin = (2 * period_ns).min(40_000_000);
    (margin, (margin + period_ns / 2).min(50_000_000))
}

/// L'avance du contenu sur l'envoi, la même pour tous les flux envoyés : le contenu d'un créneau
/// est lu au plus tard une marge avant son départ (`hand_ahead`), et doit alors être au moins
/// `strata_mxl::sync::LATENCY` images derrière l'image en cours (une appli écrit l'image N dans le
/// grain N avec jusqu'à deux images de retard) : marge + trois images, pour la cadence d'images
/// qui en demande le plus ; 80 ms au moins (le son seul). `rates` : (grains par seconde `num/den`,
/// grains par image).
fn content_lead_ns(rates: &[(u64, u64, u64)]) -> u64 {
    rates
        .iter()
        .map(|&(num, den, step)| {
            let step = step.max(1);
            let grain = 1e9 * den.max(1) as f64 / num.max(1) as f64;
            // En grains entiers, arrondi au-dessus : l'image en cours à l'échéance est entamée.
            let margin = (hand_ahead(grain as u64).0 as f64 / grain).ceil() as u64;
            let units = (margin + strata_mxl::sync::LATENCY * step).div_ceil(step) * step;
            (units as f64 * grain).round() as u64
        })
        .fold(80_000_000, u64::max)
}

/// L'avance du son en échantillons : celle de l'image quand les images envoyées ont une même
/// cadence (`video` : grains par seconde `num/den`, `step` grains par image), arrondie comme elle
/// à des images entières (aux cadences 1001, sinon, le son partirait jusqu'à une demi-image à
/// côté) ; sinon exacte.
fn audio_lead(ns: i64, video: Option<(u64, u64, u64)>) -> i64 {
    match video {
        Some((num, den, step)) => {
            let units = lead_units(ns, num, den, step);
            (units as f64 * 48_000.0 * den.max(1) as f64 / num.max(1) as f64).round() as i64
        }
        None => lead_units(ns, 48_000, 1, 1),
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a.max(1)
    } else {
        gcd(b, a % b)
    }
}

/// L'instant (ns) du grain `g` à la cadence `num/den`, arrondi au-dessus : l'horodatage RTP qui en
/// sort retombe sur lui.
fn grain_ns(g: u64, num: u64, den: u64) -> u64 {
    (g as u128 * 1_000_000_000 * den as u128).div_ceil(num.max(1) as u128) as u64
}

/// `ns` en unités à `num/den` par seconde, au multiple de `step` le plus proche.
fn lead_units(ns: i64, num: u64, den: u64, step: u64) -> i64 {
    let step = step.max(1) as f64;
    let units = ns as f64 * num as f64 / (1e9 * den.max(1) as f64);
    ((units / step).round() * step) as i64
}

/// Les créneaux d'envoi d'un flux : les époques de MTL (ST 2110-21, à `num/den` par seconde, une
/// trame en entrelacé), de `step` en `step` (2 en entrelacé : une image, trame du haut sur une
/// époque paire). Toujours le suivant, jamais en arrière ; un créneau qu'on ne peut plus tenir
/// (le Core a pris du retard, l'heure a sauté en avant) est sauté et compté : MTL ne reçoit
/// jamais une image déjà en retard, qu'il enverrait d'un bloc avec un horodatage du passé.
pub(crate) struct Slots {
    num: u64,
    den: u64,
    step: u64,
    next: Option<u64>,
    /// Créneaux sautés.
    pub(crate) missed: u64,
    /// Recalages : l'heure est revenue en arrière.
    pub(crate) resyncs: u64,
}

impl Slots {
    pub(crate) fn new(num: u64, den: u64, step: u64) -> Slots {
        Slots { num: num.max(1), den: den.max(1), step: step.max(1), next: None, missed: 0, resyncs: 0 }
    }

    /// L'instant (ns TAI) de l'époque `e` : son horodatage RTP.
    pub(crate) fn at(&self, e: u64) -> u64 {
        grain_ns(e, self.num, self.den)
    }

    /// La première époque (multiple de `step`) qui commence `margin` ns après `now` au plus tôt.
    fn first(&self, now: u64, margin: u64) -> u64 {
        let t = (now + margin) as u128;
        let e = (t * self.num as u128).div_ceil(1_000_000_000 * self.den as u128) as u64;
        e.div_ceil(self.step) * self.step
    }

    /// Le créneau à remplir maintenant (`now` : l'heure de MTL, ns) : le suivant du précédent s'il
    /// commence encore `margin` ns après maintenant, sinon le premier qui le peut.
    pub(crate) fn take(&mut self, now: u64, margin: u64) -> u64 {
        let min = self.first(now, margin);
        let e = match self.next {
            // Plus d'une seconde d'avance : l'heure est revenue en arrière (PTP recalé).
            Some(n) if n >= min && self.at(n) > now + margin + 1_000_000_000 => {
                self.resyncs += 1;
                min
            }
            Some(n) if n >= min => n,
            Some(n) => {
                self.missed += (min - n) / self.step;
                min
            }
            None => min,
        };
        self.next = Some(e + self.step);
        e
    }
}

/// Le SSRC d'un flux : stable (d'après son identifiant), jamais 0.
fn ssrc_of(id: &str) -> u32 {
    let d = ring::digest::digest(&ring::digest::SHA256, id.as_bytes());
    u32::from_be_bytes(d.as_ref()[..4].try_into().unwrap()) | 1
}

/// `ipmx` : l'horloge de référence à annoncer (`ts-refclk`) quand IPMX est actif.
/// Ce qu'il faut ouvrir d'après les réglages ; None : rien (mode « Off », aucun flux vidéo ou son).
/// `held` : les ports avec lesquels MTL est ouvert. Il ne se rouvre pas sans redémarrer le Core : un
/// port qui perd un moment son adresse garde la sienne, l'autre réseau continue.
fn plan(cfg: &HardwareConfig, ipmx: Option<&str>, held: Option<&[MediaPort]>) -> Result<Option<Plan>, String> {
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
                        let (htotal, vtotal, pixel_clock) = super::ipmx::video_totals(v.width, v.height, v.rate, v.interlaced);
                        super::ipmx::MediaInfo::Video(super::ipmx::VideoInfo {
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
            mxl: super::handover::Target::new(sent.get(&f.id).cloned().unwrap_or_else(|| format!("2110/{}", f.id))),
            input: f.direction == Direction::Input,
            legs,
            payload_type: f.pt(),
            kind,
            pacing: f.mtl_pacing(),
            jpegxs: f.jpegxs(),
            detect: f.detects(),
            ipmx: ipmx_plan,
            lead: super::handover::Target::new(lead),
            tai_offset: cfg.ptp.tai_offset,
        });
    }
    let mut queues = queue_plan(cfg);
    queues.truncate(ports.len());
    Ok(Some(Plan { ports, queues, flows, tai_offset: cfg.ptp.tai_offset, ptp: super::mtl_ptp::by_mtl(cfg), bad, lead, lost }))
}

impl Engine {
    pub fn set_kick(&self, kick: Kick) {
        *self.kick.lock().unwrap_or_else(|e| e.into_inner()) = Some(kick);
    }

    /// Tient MTL en accord avec les réglages (bloquant ; rouvre tout quand ils changent).
    /// `ipmx` : l'horloge de référence (`ts-refclk`) quand IPMX est actif. `data_dir` : où le mode
    /// sûr est noté ; `uptime` : depuis quand le Core tourne. `true` : redémarrer le Core (MTL n'a
    /// pas démarré, le mode sûr est noté pour le prochain lancement).
    #[must_use]
    pub fn apply(
        &self,
        cfg: &HardwareConfig,
        mtl_loaded: Result<(), String>,
        mxl: Option<Arc<Mxl>>,
        ipmx: Option<String>,
        data_dir: &Path,
        uptime: Duration,
    ) -> bool {
        // Le mode sûr ne vaut qu'en DPDK, sur les ports où il a été noté.
        let mut safe = mtl_safe::read(data_dir);
        if safe.as_ref().is_some_and(|f| !mtl_safe::kept(f, cfg)) && mtl_safe::clear(data_dir) {
            tracing::info!("MTL : mode sûr retiré (mode ou ports média changés)");
            safe = None;
        }
        let dpdk = cfg.network.media_io == MediaIo::Dpdk;
        let txq_env = std::env::var("STRATA_MTL_TXQ").ok();
        let tx_cap = mtl_safe::tx_cap(txq_env.as_deref(), safe.is_some() && dpdk);
        self.txq_cap.store(tx_cap.unwrap_or(0), Ordering::Relaxed);
        let running_ports = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.ports.clone());
        let planned = plan(cfg, ipmx.as_deref(), running_ports.as_ref().map(|p| p.0.as_slice()));
        self.wanted.store(!matches!(planned, Ok(None)), Ordering::Relaxed);
        // MTL ouvert reste ouvert tant que ST 2110 est en marche (même sans flux : DPDK ne se
        // rouvre pas dans le même processus). Ses ports changés, ou ST 2110 coupé : il est fermé,
        // et ne repartira qu'au redémarrage du Core.
        // Une erreur passagère (réglage en cours, port pas encore là) ne le ferme pas : ses flux
        // s'arrêtent, il reste ouvert pour repartir dès qu'elle est passée.
        let ports_change = match (&running_ports, &planned) {
            (Some(rp), Ok(Some(p))) => *rp != (p.ports.clone(), p.tai_offset, p.ptp),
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
        // Les hugepages et les ports DPDK ensuite (et rendus quand on n'en veut plus, même MTL
        // ouvert sans flux : le noyau ne reprend que les pages libres, celles que MTL tient restent).
        let system = super::media::prepare(cfg);
        let want = match (planned, mtl_loaded, &mxl) {
            (Ok(None), _, _) => None,
            (Err(e), _, _) => {
                self.stop(Some(e));
                return false;
            }
            (Ok(Some(_)), Err(e), _) => {
                self.stop(Some(format!("ST 2110 by MTL is not available: {e}")));
                return false;
            }
            (Ok(Some(_)), _, None) => {
                self.stop(Some("ST 2110 needs MXL (the flows are shared with the apps through it)".into()));
                return false;
            }
            (Ok(Some(p)), Ok(()), Some(_)) => Some(p),
        };
        let opened = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        // Les hugepages ou les ports refusés pendant que MTL tourne (un flux ajouté en demande
        // plus) : MTL garde ce qu'il a, les flux en place continuent ; un nouveau flux dira s'il
        // manque de mémoire.
        if let (Some(_), Err(e)) = (&want, &system) {
            if !opened {
                self.stop(Some(e.clone()));
                return false;
            }
        }
        // AF_XDP : MTL passe par MTL Manager (root), démarré avant la première ouverture ; dans
        // les autres modes (ou ST 2110 coupé), il est arrêté. Hors du verrou : son démarrage peut
        // prendre quelques secondes.
        match &want {
            Some(p)
                if should_open(opened, p.flows.len(), p.ptp)
                    && !OPENED.load(Ordering::Relaxed)
                    && OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).is_none() =>
            {
                if p.ports.iter().any(|port| port.1 == Pmd::AfXdp) {
                    if let Err(e) = super::media::mtl_manager_up() {
                        self.stop(Some(e));
                        return false;
                    }
                } else {
                    super::media::mtl_manager_down();
                }
            }
            None => super::media::mtl_manager_down(),
            _ => {}
        }
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let Some(plan) = want else {
            if let Some(r) = run.take() {
                halt(r);
                self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            drop(run);
            self.set_problem(None);
            return false;
        };
        // Pas encore ouvert, aucun flux, et pas de PTP à tenir : rien à ouvrir (il s'ouvre au premier
        // flux actif). En DPDK avec le PTP sur un port média, il s'ouvre tout de suite : c'est lui
        // qui tient le PTP.
        if run.is_none() && !should_open(false, plan.flows.len(), plan.ptp) {
            drop(run);
            self.set_problem(None);
            self.tell(Some("MTL pas encore ouvert : aucun flux ST 2110 actif (il s'ouvre au premier)".into()), false);
            return false;
        }
        let Some(mxl) = mxl else {
            drop(run);
            self.set_problem(Some("ST 2110 needs MXL (the flows are shared with the apps through it)".into()));
            return false;
        };
        let ports = (plan.ports.clone(), plan.tai_offset, plan.ptp);
        if run.is_none() {
            // DPDK s'initialise une fois par processus : déjà ouvert puis fermé, MTL ne repart
            // qu'avec un Core relancé.
            if OPENED.load(Ordering::Relaxed) {
                drop(run);
                self.set_problem(Some("MTL was closed (ST 2110 turned off or its media ports changed): restart Strata Core to reopen it".into()));
                return false;
            }
            let failed = OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(e) = failed {
                drop(run);
                self.set_problem(Some(e));
                return false;
            }
            self.set_problem(None);
            // Les files vraiment demandées (celles d'envoi plafonnées en mode sûr ou par
            // STRATA_MTL_TXQ) : la capacité montrée est la vraie.
            let queues = mtl_safe::capped(&plan.queues, tx_cap);
            let list: Vec<Port> = plan
                .ports
                .iter()
                .zip(queues.iter().copied().chain(std::iter::repeat(Queues::default())))
                .map(|((name, pmd, ip, mask), q)| Port {
                    name: name.clone(),
                    pmd: *pmd,
                    ip: *ip,
                    mask: *mask,
                    gateway: Ipv4Addr::UNSPECIFIED,
                    tx_queues: q.tx,
                    rx_queues: q.rx,
                })
                .collect();
            // Ses fils naissent ici : ils prennent la priorité du fil qui l'ouvre. Ses cœurs : des
            // cœurs isolés s'il y en a.
            let cpus = cpus();
            // Par le noyau (ou AF_XDP), chaque paquet part d'un fil de MTL : un seul ne suit pas
            // plusieurs flux HD (« frames fall behind »). Un fil par flux vidéo envoyé, sur les
            // cœurs ordinaires (un cœur isolé n'en tiendrait qu'un) ; DPDK garde son réglage.
            let software = list.iter().all(|p| p.pmd != Pmd::Dpdk);
            let quota = if software { sch_quota_mbs(&plan.flows) } else { 0 };
            Mtl::set_sch_quota(quota);
            let lcores = if software && std::env::var("STRATA_MTL_LCORES").is_err() { None } else { cpus.mtl.clone() };
            if quota > 0 {
                tracing::info!("MTL : un fil d'envoi par {quota} Mb/s (cadencement logiciel)");
            }
            let safe_now = safe.is_some() && !software;
            Mtl::set_safe(safe_now, if safe_now { mtl_safe::TXQ } else { 0 });
            if safe_now {
                tracing::info!("MTL en mode sûr : cadencement par le processeur, {} files d'envoi", mtl_safe::TXQ);
            }
            // Avant MTL, qui épingle le fil qui l'ouvre.
            super::cores::all();
            let before = set_thread_nice(MEDIA_NICE);
            let opened = Mtl::open_with(&list, plan.tai_offset, plan.ptp, lcores.as_deref());
            set_thread_nice(before);
            let mtl = match opened {
                Ok(m) => Arc::new(m),
                Err(e) => {
                    // DPDK : le mode sûr noté pour le prochain lancement (une fois : déjà en mode
                    // sûr, l'échec reste tel quel).
                    let dpdk_ports = list.iter().any(|p| p.pmd == Pmd::Dpdk);
                    let mut then = mtl_safe::on_failure(dpdk_ports, safe_now, uptime);
                    if then != mtl_safe::OnFailure::Nothing {
                        let flag = mtl_safe::Flag { reason: e.clone(), since: mtl_safe::now(), ports: mtl_safe::ports_of(cfg) };
                        if let Err(w) = mtl_safe::write(data_dir, &flag) {
                            tracing::warn!("MTL : mode sûr pas noté ({w})");
                            then = mtl_safe::OnFailure::Nothing;
                        }
                    }
                    // AF_XDP : MTL Manager répondait ; son journal dit ce qu'il a refusé (le
                    // programme XDP, les files de la carte).
                    let xdp = list.iter().any(|p| p.pmd == Pmd::AfXdp);
                    let e = match then {
                        mtl_safe::OnFailure::Restart => format!("{e}{SAFE_RESTART}"),
                        mtl_safe::OnFailure::NextRestart => format!("{e}{SAFE_NEXT}"),
                        mtl_safe::OnFailure::Nothing => format!(
                            "{e}{}: fix it, then restart Strata Core (MTL starts once per Core run)",
                            if xdp { "; AF_XDP: see journalctl -u strata-mtl-manager (or choose the kernel or DPDK mode)" } else { "" }
                        ),
                    };
                    *OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.clone());
                    drop(run);
                    self.set_problem(Some(e));
                    if then == mtl_safe::OnFailure::Restart {
                        tracing::warn!("MTL n'a pas démarré : le Core redémarre en mode sûr (cadencement par le processeur, {} files d'envoi)", mtl_safe::TXQ);
                        return true;
                    }
                    return false;
                }
            };
            OPENED.store(true, Ordering::Relaxed);
            // Les paquets partent d'un fil de MTL : personne d'autre sur son cœur.
            if software {
                super::cores::keep(Arc::downgrade(&mtl));
            }
            self.safe_open.store(safe_now, Ordering::Relaxed);
            *self.told.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if plan.ptp {
                super::mtl_ptp::attach(&mtl);
                tracing::info!("MTL tient le PTP sur le port média (ptp4l n'est pas utilisé)");
            }
            tracing::info!(
                "MTL sur {} (files de la carte {} ; cœurs {}, senders sur {})",
                plan.ports.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", "),
                queues.iter().map(|q| format!("{} tx / {} rx", q.tx, q.rx)).collect::<Vec<_>>().join(", "),
                cpus.mtl.as_deref().unwrap_or("auto"),
                if cpus.senders.is_empty() { "any core".to_string() } else { cpus.senders.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",") }
            );
            let card = vec![Queues::default(); queues.len()];
            *run = Some(Running { ports, queues, io: cfg.network.media_io, card, flows: HashMap::new(), mtl, cpus });
        }
        let Some(r) = run.as_mut() else { return false };
        self.set_problem(system.err().or_else(|| plan.lost.clone()));
        // Les flux retirés ou changés s'arrêtent (ensemble, puis on attend leurs fils)…
        // Un flux dont le fil s'est arrêté sur une erreur (lien pas encore monté, file occupée) est
        // relancé, 5 s au plus tôt après son départ.
        let dead = |f: &FlowRun| f.thread.is_finished() && f.started.elapsed() >= Duration::from_secs(5);
        let gone: Vec<String> = r.flows.iter().filter(|(_, f)| !kept(&f.plan, &plan.flows) || dead(f)).map(|(id, _)| id.clone()).collect();
        // Une ouverture refusée : peut-être la carte à court de files (dit avec l'erreur).
        for id in &gone {
            let Some(plan) = r.flows.get(id).filter(|f| dead(f)).map(|f| f.plan.clone()) else { continue };
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = st.get_mut(id) {
                if let Some(note) = s.error.clone().and_then(|e| r.failed(&plan, &e).map(|n| format!("{e} ({n})"))) {
                    s.error = Some(note);
                }
            }
        }
        let stopping: Vec<FlowRun> = gone.iter().filter_map(|id| r.flows.remove(id)).collect();
        // Les flux gardés dont la source a changé : passée à leur fil, sans relance (il garde
        // l'ancienne jusqu'à la première image de la nouvelle).
        for (id, mxl) in retarget(&r.flows, &plan.flows) {
            if let Some(f) = r.flows.get(&id) {
                f.plan.mxl.set(mxl.clone());
                tracing::info!("ST 2110 {} : envoie maintenant {mxl}", f.plan.name);
            }
        }
        // L'avance commune, passée aux flux gardés sans relance. Elle ne raccourcit pas tant qu'un
        // flux part : ce qui est à l'antenne ne bouge pas quand on coupe une autre sortie.
        let mut lead = plan.lead;
        for f in r.flows.values().filter(|f| !f.plan.input) {
            lead.ns = lead.ns.max(f.plan.lead.get().ns);
        }
        for f in r.flows.values().map(|f| &f.plan).chain(&plan.flows) {
            f.lead.set(lead);
        }
        // Les flux gardés dont le bloc IPMX a changé (la clock ref annoncée) : passé sans relance.
        for p in &plan.flows {
            if let (Some(new), Some(old)) = (p.ipmx.as_ref(), r.flows.get_mut(&p.id).and_then(|f| f.plan.ipmx.as_mut())) {
                if new.block != old.block {
                    old.block = new.block.clone();
                    *old.update.lock().unwrap_or_else(|e| e.into_inner()) = Some(new.block.clone());
                }
            }
        }
        for f in &stopping {
            f.stop.store(true, Ordering::Relaxed);
            if plan.flows.iter().any(|p| p.id == f.plan.id && *p != f.plan) {
                tracing::info!("ST 2110 {} : réglages changés, relancé", f.plan.name);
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
            // Plus de file libre sur un de ses ports : dit clairement, sans essayer (MTL dirait
            // seulement qu'il ne peut pas).
            if let Some(e) = r.no_queue(f) {
                let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
                let s = st.entry(f.id.clone()).or_default();
                s.state = IoState::Error;
                s.error = Some(e);
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let kick = self.kick.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(thread) = spawn_flow(f, &r.mtl, &mxl, &stop, &self.status, kick, &r.cpus.senders) {
                r.flows.insert(f.id.clone(), FlowRun { plan: f.clone(), stop, thread, started: Instant::now() });
            }
        }
        r.recount();
        // L'erreur d'un flux refusé ne lui survit pas.
        let known = |id: &String| plan.flows.iter().any(|f| f.id == *id) || plan.bad.iter().any(|b| b.0 == *id);
        self.status.lock().unwrap_or_else(|e| e.into_inner()).retain(|id, _| known(id));
        false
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
        self.set_problem(problem);
    }

    /// Pourquoi rien ne tourne (ou ce qui manque) : gardé pour l'interface (Système › Réseau, les
    /// flux, le Routage) et dit au journal une fois par changement.
    fn set_problem(&self, problem: Option<String>) {
        let mut p = self.problem.lock().unwrap_or_else(|e| e.into_inner());
        if *p == problem {
            return;
        }
        *p = problem.clone();
        drop(p);
        match problem {
            Some(e) => self.tell(Some(format!("MTL pas ouvert : {}", problem_fr(&e))), true),
            None => *self.told.lock().unwrap_or_else(|e| e.into_inner()) = None,
        }
    }

    /// Une ligne au journal, seulement si elle change.
    fn tell(&self, line: Option<String>, warn: bool) {
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        if *told == line {
            return;
        }
        *told = line.clone();
        match line {
            Some(l) if warn => tracing::warn!("{l}"),
            Some(l) => tracing::info!("{l}"),
            None => {}
        }
    }

    /// Les réglages veulent-ils que le Core tienne les flux ST 2110 par MTL (dernier passage) ?
    pub fn wanted(&self) -> bool {
        self.wanted.load(Ordering::Relaxed)
    }

    /// MTL peut-il encore s'ouvrir dans ce processus (ni déjà fermé, ni en échec) ?
    pub fn may_open(&self) -> bool {
        self.active() || (!OPENED.load(Ordering::Relaxed) && OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).is_none())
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

    /// Les files de la carte de chaque port média : ouvertes (ou à ouvrir), demandées, et combien de
    /// receveurs et d'émetteurs complets tiennent encore. Vide : ST 2110 hors du Core.
    pub fn capacity(&self, cfg: &HardwareConfig) -> Vec<PortCapacity> {
        if cfg.network.media_io == MediaIo::Off {
            return Vec::new();
        }
        let need = queue_needs(cfg);
        let unlimited = cfg.network.media_io == MediaIo::Kernel;
        // MTL ouvert : ses files ; sinon celles qu'il ouvrira.
        let running = self.running.try_lock().ok().and_then(|r| r.as_ref().map(|r| (r.queues.clone(), r.card.clone())));
        let (open, card) = running.unwrap_or_else(|| {
            let cap = Some(self.txq_cap.load(Ordering::Relaxed)).filter(|c| *c > 0);
            (mtl_safe::capped(&queue_plan(cfg), cap), Vec::new())
        });
        open.iter()
            .enumerate()
            .map(|(i, o)| {
                let card = card.get(i).copied().filter(|c| c.tx > 0 || c.rx > 0);
                port_capacity((!unlimited).then_some(*o), need[i.min(1)], card)
            })
            .collect()
    }

    pub fn status_of(&self, id: &str) -> Option<IoStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// MTL ouvert en mode sûr dans ce processus.
    pub fn safe_open(&self) -> bool {
        self.safe_open.load(Ordering::Relaxed)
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
///
/// Un bloc de 10 ms par créneau de l'heure de MTL ([`Slots`]), horodaté sur sa grille, toujours le
/// suivant : le son posé dans MXL l'avance plus tôt. Une source en retard donne un bloc muet (et
/// l'avance grandit d'un bloc, jusqu'à 200 ms : le son ne se perd pas, il part un bloc plus tard) ;
/// l'avance reprend ensuite sa valeur, un bloc à la fois (fondu), quand la source a de nouveau de
/// l'avance. Jamais de saut d'horodatage.
fn send_audio(f: &FlowPlan, a: &strata_mtl::Audio, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let tx = mtl.atx(&f.name, &legs(f), f.payload_type, a, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?;
    // IPMX : un rapport RTCP par bloc de 10 ms (TR-10-1 § 8.10.1).
    let period = a.frame_ms as u64 * 1_000_000;
    let mut clock = TxClock::open(f, mxl, period, 48_000);
    // La source à l'antenne, et celle qui la remplacera dès que son son arrive.
    let mut hand = super::handover::Handover::new(f.mxl.get());
    let mut next: Option<strata_mxl::AudioReader> = None;
    let mut id = crate::sources::flow_of(hand.current());
    set(&|s| s.format = Some(audio_name(a)));
    let n = tx.frame_samples();
    let ch = a.channels as usize;
    let mut reader: Option<strata_mxl::AudioReader> = None;
    let (mut blocks, mut heard, mut late) = (0u64, 0u64, 0u64);
    // L'état chaque seconde, comme à la réception : les deux compteurs se comparent.
    let mut tick = Instant::now();
    let mut sent_at = Instant::now();
    // L'écrivain de l'appli, revu deux fois par seconde (pas à chaque bloc de 10 ms).
    let mut checked: Option<Instant> = None;
    // Les créneaux : un bloc de `n` échantillons ; l'avance en échantillons (celle de l'image :
    // secondes entières et 80 ms, en images entières), plus ce que la source a pris de retard.
    let mut slots = Slots::new(48_000, n as u64, 1);
    let lead_of = |c: &TxClock| audio_lead(c.offset + c.now_lead.ns as i64, c.now_lead.video_rate);
    let mut lead = lead_of(&clock);
    let mut extra = 0i64;
    // Ce que la source avait d'avance au plus juste depuis `since` (échantillons) : de quoi rendre
    // un bloc d'`extra`.
    let (mut spare, mut since, mut late_since) = (i64::MAX, Instant::now(), false);
    let mut buf = Vec::new();
    let mut fade = Vec::new();
    let mut peaks = Peaks::new(ch);
    while !stop.load(Ordering::Relaxed) {
        if checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            checked = Some(Instant::now());
            hand.want(&f.mxl.get(), Instant::now());
            match hand.pending().map(|x| crate::sources::flow_of(x)) {
                Some(nid) if mxl.is_active(nid) => {
                    if next.as_ref().is_none_or(|r| mxl.stale(nid, r.stamp)) {
                        next = mxl.audio_reader(nid).ok();
                    }
                }
                _ => next = None,
            }
            let ready = next.as_ref().is_some_and(|r| r.written().is_some());
            if hand.settle(ready, Instant::now()) {
                id = crate::sources::flow_of(hand.current());
                reader = next.take();
                extra = 0;
            }
            let pending = hand.pending().cloned();
            set(&|s| s.pending = pending.clone());
            if mxl.is_active(id) {
                if reader.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(reader.take());
                    reader = mxl.audio_reader(id).ok();
                    extra = 0;
                }
            } else {
                reader = None;
            }
        }
        if clock.refresh(mxl, &f.name) {
            lead = lead_of(&clock);
            extra = 0;
        }
        let e = slots.take(clock.now(), clock.margin_ns);
        let ts = slots.at(e);
        // Rendre un bloc d'avance : la source en a eu assez pendant 2 s, sans retard.
        let shrink = extra > 0 && !late_since && spare >= n as i64 + 480 && since.elapsed() >= Duration::from_secs(2);
        if since.elapsed() >= Duration::from_secs(2) {
            (spare, since, late_since) = (i64::MAX, Instant::now(), false);
        }
        // Le son de ce bloc dans MXL, attendu jusqu'à peu avant sa remise.
        let start = (e * n as u64) as i64 - lead - extra;
        let deadline = ts.saturating_sub(clock.margin_ns);
        // Les canaux de l'appli rangés dans ceux du flux (en trop : ignorés ; en moins : silence).
        let map = |buf: &[f32], rc: usize| -> Vec<f32> {
            if rc == ch {
                buf.to_vec()
            } else {
                (0..n * ch).map(|k| if k % ch < rc { buf[(k / ch) * rc + k % ch] } else { 0.0 }).collect()
            }
        };
        let pcm = reader.as_ref().filter(|_| start >= 0).and_then(|r| {
            let start = start as u64;
            loop {
                if r.read_at(start, n, &mut buf) {
                    break;
                }
                if clock.now() >= deadline || stop.load(Ordering::Relaxed) {
                    // L'écrivain est là mais pas encore à ce bloc : l'avance grandit d'un bloc.
                    if r.written().is_some_and(|w| w < start + n as u64 - 1 && w + 9_600 >= start) && extra < 9_600 {
                        extra += n as i64;
                        late_since = true;
                    }
                    return None;
                }
                std::thread::sleep(Duration::from_micros(500));
            }
            if let Some(w) = r.written() {
                spare = spare.min(w as i64 - (start + n as u64 - 1) as i64);
            }
            let rc = r.channels.max(1);
            let mut out = map(&buf, rc);
            // Un bloc d'avance rendu : celui d'après, fondu sur celui-ci (pas de clic).
            if shrink && r.read_at(start + n as u64, n, &mut fade) {
                let next = map(&fade, rc);
                for (k, (o, x)) in out.iter_mut().zip(next).enumerate() {
                    let w = (k / ch) as f32 / n as f32;
                    *o = *o * (1.0 - w) + x * w;
                }
                extra -= n as i64;
                (spare, since) = (i64::MAX, Instant::now());
            }
            Some(out)
        });
        match &pcm {
            Some(_) => heard += 1,
            None if reader.is_some() => late += 1,
            None => {}
        }
        let pcm = pcm.unwrap_or_else(|| vec![0.0; n * ch]);
        if let Some(p) = peaks.add(&pcm) {
            set(&|s| s.peaks = Some((Instant::now(), p.clone())));
        }
        clock.report(ts);
        if tx.send_at(&pcm, ts) {
            blocks += 1;
            sent_at = Instant::now();
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            if stuck(sent_at) {
                set(&stalled);
                continue;
            }
            let on = heard > 0;
            let (missed, resyncs) = (slots.missed, slots.resyncs);
            set(&|s| {
                s.state = if on { IoState::Running } else { IoState::Idle };
                s.frames = blocks;
                s.source_late = late;
                s.missed_slots = missed;
                s.resyncs = resyncs;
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
                let packets: Vec<_> = packets.into_iter().map(to_mxl).collect();
                // Plus que ce que tient un grain de MXL : les premiers paquets.
                let mut n = packets.len();
                while let Err(e) = w.write(&packets[..n], field) {
                    if n == 0 {
                        return Err(e);
                    }
                    n -= 1;
                }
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
/// image (par trame en entrelacé), vide sans elle : aux mêmes créneaux que l'image ([`Slots`]), avec
/// la même avance du contenu. Une source en retard ne décale jamais la suite.
fn send_data(f: &FlowPlan, v: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let tx = mtl.dtx(&f.name, &legs(f), f.payload_type, v)?;
    let mut id = crate::sources::flow_of(&f.mxl.get());
    set(&|s| s.format = Some(format!("ANC · {}", format_name(v))));
    let (num, den) = data_rate(v);
    let (num, den) = (num.max(1) as u64, den.max(1) as u64);
    let step = 1 + v.interlaced as u64;
    let mut clock = TxClock::open(f, mxl, grain_ns(1, num, den), 90_000);
    let mut slots = Slots::new(num, den, step);
    let mut lead = clock.lead_units(num, den, step);
    let mut reader: Option<strata_mxl::DataReader> = None;
    let (mut blocks, mut heard, mut late) = (0u64, 0u64, 0u64);
    // Le dernier grain de la source envoyé.
    let mut last: Option<u64> = None;
    let mut tick = Instant::now();
    let mut sent_at = Instant::now();
    let mut checked: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        if checked.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            checked = Some(Instant::now());
            // La source changée en marche (`Target`).
            let now = crate::sources::flow_of(&f.mxl.get());
            if now != id {
                id = now;
                reader = None;
                last = None;
            }
            if mxl.is_active(id) {
                if reader.as_ref().is_none_or(|r| mxl.stale(id, r.stamp)) {
                    drop(reader.take());
                    reader = mxl.data_reader(id).ok();
                    last = None;
                }
            } else {
                reader = None;
            }
        }
        if clock.refresh(mxl, &f.name) {
            lead = clock.lead_units(num, den, step);
            last = None;
        }
        let e = slots.take(clock.now(), clock.margin_ns);
        // En entrelacé, les deux trames d'une image à la suite : MTL les alterne.
        for k in e..e + step {
            let ts = slots.at(k);
            let deadline = ts.saturating_sub(clock.margin_ns);
            let want = (k as i64 - lead).max(0) as u64;
            let mut packets: Vec<strata_mtl::Anc> = Vec::new();
            if let Some(r) = reader.as_ref() {
                let grains = source_grains(want, (num, den), r.rate());
                let end = grains.end;
                while end > grains.start && r.head().is_some_and(|h| h + 1 < end) && clock.now() < deadline && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let head = r.head().unwrap_or(0);
                let grains = if head + 1 >= end {
                    grains
                } else {
                    // La source en retard : son dernier grain, s'il est récent et pas encore parti.
                    late += 1;
                    if end - head <= 8 && last.is_none_or(|l| head > l) {
                        head..head + 1
                    } else {
                        0..0
                    }
                };
                for i in grains {
                    if let Some((p, _)) = r.grain(i) {
                        heard += 1;
                        packets.extend(p.into_iter().map(to_mtl));
                        last = Some(i);
                    }
                }
            }
            clock.report(ts);
            // Les deux trames, ou aucune : une seule inverserait toutes les suivantes.
            let mut sent = tx.send_at(&packets, ts);
            while !sent && k > e && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
                sent = tx.send_at(&packets, ts);
                if stuck(sent_at) {
                    set(&stalled);
                }
            }
            if !sent {
                std::thread::sleep(Duration::from_millis(1));
                break;
            }
            sent_at = Instant::now();
            blocks += 1;
        }
        if tick.elapsed() >= Duration::from_secs(1) {
            tick = Instant::now();
            let on = heard > 0;
            let (missed, resyncs) = (slots.missed, slots.resyncs);
            if stuck(sent_at) {
                set(&stalled);
                continue;
            }
            set(&|s| {
                s.state = if on { IoState::Running } else { IoState::Idle };
                s.frames = blocks;
                s.source_late = late;
                s.missed_slots = missed;
                s.resyncs = resyncs;
                s.error = None;
            });
            heard = 0;
        }
    }
    Ok(())
}

/// Les grains d'une source à `theirs` grains par seconde qui commencent pendant l'unité `want` d'un
/// flux à `ours` : le même à la même cadence ; aucun, un ou plusieurs sinon.
fn source_grains(want: u64, ours: (u64, u64), theirs: (u32, u32)) -> std::ops::Range<u64> {
    let first = |w: u64| {
        let n = w as u128 * ours.1 as u128 * theirs.0.max(1) as u128;
        n.div_ceil(ours.0 as u128 * theirs.1.max(1) as u128) as u64
    };
    first(want)..first(want + 1)
}

/// Rien de remis à MTL depuis deux secondes : il ne rend plus de tampon.
fn stuck(sent_at: Instant) -> bool {
    sent_at.elapsed() >= Duration::from_secs(2)
}

fn stalled(s: &mut IoStatus) {
    s.state = IoState::Error;
    s.error = Some("MTL no longer sends this flow".into());
}

/// La priorité des fils qui tiennent les flux (ceux de MTL, nés de celui qui l'ouvre, et le fil de
/// chaque flux) : avant les encodages, qui peuvent attendre, quand le processeur manque (une image
/// lue en retard est une image perdue). Le service du Core a le droit de la monter
/// (CAP_SYS_NICE) ; sans lui, rien ne change.
pub(crate) const MEDIA_NICE: i32 = -10;

/// Change la priorité du fil appelant ; rend l'ancienne.
pub(crate) fn set_thread_nice(nice: i32) -> i32 {
    // SAFETY: plain syscalls on the calling thread.
    unsafe {
        let tid = libc::gettid() as libc::id_t;
        let before = libc::getpriority(libc::PRIO_PROCESS, tid);
        libc::setpriority(libc::PRIO_PROCESS, tid, nice);
        before
    }
}

/// La priorité temps réel (SCHED_FIFO) des fils qui envoient image et son : ils dorment jusqu'à
/// l'instant de remettre chaque image à MTL, et doivent se réveiller à l'heure même quand le
/// processeur est pris.
const SENDER_PRIORITY: i32 = 10;

/// Les cœurs donnés à MTL (`STRATA_MTL_LCORES`, sinon une moitié des cœurs isolés du noyau) et
/// ceux où tournent les fils d'envoi (les autres cœurs isolés). Sans cœur isolé : MTL choisit, les
/// fils ne sont pas épinglés.
#[derive(Debug, Clone, Default, PartialEq)]
struct Cpus {
    mtl: Option<String>,
    senders: Vec<usize>,
}

/// « 2-3,6 » → [2, 3, 6].
fn parse_cpu_list(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in s.trim().split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                    out.extend(a..=b.min(a + 1024));
                }
            }
            None => out.extend(part.parse::<usize>().ok()),
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn cpu_plan(isolated: &[usize], forced: Option<&str>) -> Cpus {
    let list = |v: &[usize]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",");
    if let Some(f) = forced.map(parse_cpu_list).filter(|f| !f.is_empty()) {
        return Cpus { mtl: Some(list(&f)), senders: isolated.iter().copied().filter(|c| !f.contains(c)).collect() };
    }
    match isolated.len() {
        0 => Cpus::default(),
        1 => Cpus { mtl: Some(list(isolated)), senders: Vec::new() },
        n => {
            let (m, rest) = isolated.split_at(n.div_ceil(2));
            Cpus { mtl: Some(list(m)), senders: rest.to_vec() }
        }
    }
}

fn cpus() -> Cpus {
    let isolated = std::fs::read_to_string("/sys/devices/system/cpu/isolated").map(|s| parse_cpu_list(&s)).unwrap_or_default();
    cpu_plan(&isolated, std::env::var("STRATA_MTL_LCORES").ok().as_deref())
}

/// Le fil appelant en temps réel (SCHED_FIFO), épinglé sur `cpus` s'il y en a ; sans le droit
/// (CAP_SYS_NICE) : la priorité des fils média, dit une fois.
fn set_sender_thread(cpus: &[usize]) {
    static SAID: AtomicBool = AtomicBool::new(false);
    // SAFETY: plain syscalls on the calling thread, with initialised arguments.
    let ok = unsafe {
        if !cpus.is_empty() {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            for c in cpus.iter().filter(|c| **c < libc::CPU_SETSIZE as usize) {
                libc::CPU_SET(*c, &mut set);
            }
            libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
        }
        let p = libc::sched_param { sched_priority: SENDER_PRIORITY };
        libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &p) == 0
    };
    if !ok {
        set_thread_nice(MEDIA_NICE);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!("senders ST 2110 : priorité temps réel non permise, nice {MEDIA_NICE}");
        }
    }
}

/// MTL a été ouvert dans ce processus (il le reste, ou ne se rouvrira qu'au redémarrage du Core).
/// Ouvrir MTL maintenant ? `opened` : il l'est déjà ; `flows` : les flux à faire tourner ; `ptp` :
/// il tient le PTP du port média (DPDK, le port PTP est un port média : ptp4l ne peut pas y
/// tourner). Sans flux ni PTP à tenir, il attend le premier flux actif ; une fois ouvert, il le
/// reste (DPDK ne s'initialise qu'une fois par processus).
pub fn should_open(opened: bool, flows: usize, ptp: bool) -> bool {
    !opened && (flows > 0 || ptp)
}

/// Un problème de MTL (texte de l'interface, en anglais) dit en français pour le journal.
pub fn problem_fr(e: &str) -> String {
    if let Some(iface) = e.strip_suffix(": give it a fixed address (System › Network › Interfaces), the kernel no longer sees it in DPDK") {
        return format!("adresse du port média {iface} manquante (DPDK) : donnez-lui une adresse fixe dans Système › Réseau › Interfaces");
    }
    if let Some(iface) = e.strip_suffix(": its PCI address is unknown") {
        return format!("port média {iface} introuvable (DPDK : adresse PCI inconnue) ; vérifiez son nom dans Système › Réseau");
    }
    if let Some(iface) = e.strip_suffix(" has no IPv4 address") {
        return format!("le port média {iface} n'a pas d'adresse IPv4");
    }
    if e.starts_with("Intel E810: its DDP package is missing") {
        return "paquet DDP de la carte Intel E810 absent (/lib/firmware/intel/ice/ddp) : installez linux-firmware".into();
    }
    if let Some(f) = e.strip_prefix("Intel E810: cannot unpack its DDP package ") {
        return format!("impossible de décompresser le paquet DDP de la carte Intel E810 ({f})");
    }
    if e.starts_with("cannot start MTL on the media ports") {
        let why = "MTL ne démarre pas sur les ports média : voir les lignes EAL et ICE_INIT du journal";
        return if e.ends_with(SAFE_RESTART) {
            format!("{why} ; le Core redémarre en mode sûr")
        } else if e.ends_with(SAFE_NEXT) {
            format!("{why} ; mode sûr au prochain redémarrage du Core")
        } else {
            why.into()
        };
    }
    if let Some(why) = e.strip_prefix("ST 2110 by MTL is not available: ") {
        return format!("MTL indisponible ({why})");
    }
    match e {
        "choose the media ports in Flows › 2110 › Settings" => "aucun port média choisi (Système › Réseau)".into(),
        "ST 2110 needs MXL (the flows are shared with the apps through it)" => "MXL manque (les flux passent par lui)".into(),
        "MTL was closed (ST 2110 turned off or its media ports changed): restart Strata Core to reopen it" => {
            "MTL fermé (ST 2110 coupé ou ports média changés) : redémarrez Strata Core".into()
        }
        _ => e.to_string(),
    }
}

/// Un problème de MTL en cause courte (le Routage, les états des flux).
pub fn problem_cause(e: &str) -> String {
    if e.ends_with("the kernel no longer sees it in DPDK") {
        "adresse du port média manquante (DPDK)".into()
    } else if e.ends_with(": its PCI address is unknown") {
        "port média introuvable (DPDK)".into()
    } else if e.ends_with(" has no IPv4 address") {
        "port média sans adresse".into()
    } else if e.starts_with("choose the media ports") {
        "aucun port média".into()
    } else {
        "MTL pas ouvert".into()
    }
}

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
    senders: &[usize],
) -> Option<JoinHandle<()>> {
    let (f, mtl, mxl, stop, status) = (f.clone(), mtl.clone(), mxl.clone(), stop.clone(), status.clone());
    let senders = senders.to_vec();
    let name = format!("2110-{}", f.id);
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            let _busy = super::MediaBusy::hold();
            match (&f.kind, f.input) {
                (Kind::Video(_) | Kind::Audio(_), false) => set_sender_thread(&senders),
                _ => {
                    set_thread_nice(MEDIA_NICE);
                }
            }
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
                tracing::warn!("flux ST 2110 {} : {e}", f.name);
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
                tracing::info!("ST 2110 {} : {} trouvé dans ses paquets", f.name, format_name(&v));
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
                tracing::warn!("ST 2110 {} : des paquets arrivent mais leur format n'est pas reconnu ({} reçus)", f.name, st.received);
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
                "ST 2110 {} : {}, recherche de son format",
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
    tracing::info!("ST 2110 {} : reçoit {} (PT {}) de {}", f.name, format_name(video), f.payload_type, legs_text(f));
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
                    "ST 2110 {} : pas d'image après 10 s : {} paquets reçus, {} perdus, {} d'une autre taille, {} entrelacé/progressif confondus, {} d'un autre sender ou payload type, {} images incomplètes",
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
/// Le premier grain de l'image entière la plus récente d'un flux dont le dernier grain écrit est
/// `head` (en entrelacé, `step` 2 : une image finit sur un grain impair).
fn complete_top(head: u64, step: u64) -> Option<u64> {
    match (step, head % 2) {
        (2, 1) => Some(head - 1),
        (2, _) => head.checked_sub(2),
        _ => Some(head),
    }
}

/// Les images à essayer, de la plus récente, quand celle du créneau (`want`) n'est pas là : celles
/// d'avant elle arrivées après la dernière envoyée (`last`), quatre au plus. Jamais une image
/// après `want` (l'envoi resterait en avance sur son horloge) ni avant `last` (en arrière).
fn fallbacks(top: Option<u64>, want: u64, last: Option<u64>, step: u64) -> Vec<u64> {
    let Some(top) = top else { return Vec::new() };
    let start = if top >= want { want.checked_sub(step) } else { Some(top) };
    let mut out = Vec::new();
    let mut c = start;
    while let Some(i) = c {
        if out.len() == 4 || last.is_some_and(|l| i <= l) {
            break;
        }
        out.push(i);
        c = i.checked_sub(step);
    }
    out
}

fn send(f: &FlowPlan, video: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter, kick: Option<&Kick>) -> Result<(), String> {
    // Le fil de MTL qui l'envoie ne dort pas pendant ce temps.
    let mut sending = super::cores::Sending::begin();
    // JPEG XS : l'image v210 est convertie et codée par le greffon en l'envoyant.
    let mut tx: Box<dyn strata_mtl::VideoTx> = match f.jpegxs {
        // Chaque image part à l'instant de son horodatage (son instant dans MXL + l'avance).
        Some(bpp) => Box::new(mtl.tx22(&f.name, &legs(f), f.payload_type, video, bpp, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?),
        None => Box::new(mtl.tx(&f.name, &legs(f), f.payload_type, video, f.pacing, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?),
    };
    // IPMX : un rapport RTCP par image, par trame en entrelacé (TR-10-1 § 8.8.2).
    let field_ns = 1_000_000_000u64 * video.rate.1 as u64 / (video.rate.0 as u64 * if video.interlaced { 2 } else { 1 }).max(1);
    let mut clock = TxClock::open(f, mxl, field_ns, 90_000);
    // Les créneaux : les époques de MTL, une par grain MXL (une trame en entrelacé), une image à
    // la fois ; le contenu d'un créneau est le grain posé l'avance plus tôt.
    let (gnum, gden) = (video.rate.0 as u64 * if video.interlaced { 2 } else { 1 }, video.rate.1.max(1) as u64);
    let step = if video.interlaced { 2 } else { 1 };
    let mut slots = Slots::new(gnum, gden, step);
    let mut lead = clock.lead_units(gnum, gden, step);
    // L'époque de l'image en cours (sa trame du haut), et le premier grain de la dernière image
    // envoyée : jamais une plus ancienne ensuite.
    let mut cur_e = 0u64;
    let mut last: Option<u64> = None;
    let mut late = 0u64;
    let mut stats_at = Instant::now();
    // La source à l'antenne, et celle qui la remplacera dès sa première image (suivie à côté,
    // revue deux fois par seconde).
    let mut hand = super::handover::Handover::new(f.mxl.get());
    let mut next: Option<strata_mxl::Follow> = None;
    let mut checked = Instant::now();
    let id = crate::sources::flow_of(hand.current());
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
    let mut sent_at = Instant::now();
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
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            hand.want(&f.mxl.get(), Instant::now());
            match hand.pending().map(|x| crate::sources::flow_of(x)) {
                Some(nid) if next.as_ref().is_none_or(|n| n.id() != nid) => next = Some(strata_mxl::Follow::new(nid)),
                Some(_) => {}
                None => next = None,
            }
            let ready = next.as_mut().and_then(|n| n.reader(mxl)).is_some_and(|r| r.with_latest(Duration::from_secs(1), |_, _| ()).is_some());
            // À la frontière d'image (jamais entre les deux trames d'une image).
            if !second && hand.settle(ready, Instant::now()) {
                follow = next.take().unwrap_or_else(|| strata_mxl::Follow::new(crate::sources::flow_of(hand.current())));
                // Les grains de l'autre flux : rien d'« ancien » à éviter.
                last = None;
                following = None;
                tracing::info!("ST 2110 {} : passé sur {}", f.name, hand.current());
            }
            let pending = hand.pending().cloned();
            set(&|s| s.pending = pending.clone());
        }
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
        let asked = Instant::now();
        let Some(mut out) = tx.next_frame() else {
            // Rendu sans attendre (session en erreur) : pas de boucle à vide (le fil est temps réel).
            if asked.elapsed() < Duration::from_millis(1) {
                std::thread::sleep(Duration::from_millis(1));
            }
            if stuck(sent_at) && tick.elapsed() >= Duration::from_secs(1) {
                tick = Instant::now();
                set(&stalled);
            }
            continue;
        };
        sent_at = Instant::now();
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
            // L'heure de MXL décalée d'autant de secondes (le décalage TAI du noyau posé après le
            // départ) : le contenu de chaque créneau aussi.
            if clock.refresh(mxl, &f.name) {
                lead = clock.lead_units(gnum, gden, step);
                last = None;
            }
            // Le créneau de cette image : le suivant, ou le premier qu'on peut encore tenir (MTL
            // la reçoit au moins deux périodes avant son époque).
            let resyncs = slots.resyncs;
            let e = slots.take(clock.now(), clock.margin_ns);
            if slots.resyncs != resyncs {
                // L'heure est revenue en arrière : les grains d'avant ne sont plus « anciens ».
                last = None;
            }
            cur_e = e;
            let deadline = slots.at(e).saturating_sub(clock.margin_ns);
            // Son contenu : l'image posée dans MXL l'avance plus tôt, attendue jusqu'à peu avant
            // son départ. Pas là : la plus récente d'avant elle arrivée depuis la dernière envoyée
            // (une source en retard), sinon la dernière encore (répétée, à la même cadence), une
            // seconde au plus, puis du noir.
            let want = (e as i64 - lead).max(0) as u64;
            live = false;
            if let Some(r) = src {
                loop {
                    if last.is_none_or(|l| want > l) && r.with_grain(want, &mut fill).is_some() {
                        live = true;
                        last = Some(want);
                        break;
                    }
                    if clock.now() >= deadline || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                if !live {
                    late += 1;
                    let top = r.head().and_then(|h| complete_top(h, step));
                    if let Some(c) = fallbacks(top, want, last, step).into_iter().find(|&c| r.with_grain(c, &mut fill).is_some()) {
                        live = true;
                        last = Some(c);
                    } else {
                        // Rien d'écrit depuis une seconde : du noir, comme les autres sorties.
                        let fresh = r.with_latest(Duration::from_secs(1), |_, _| ()).is_some();
                        live = fresh && (last.and_then(|l| r.with_grain(l, &mut fill)).is_some() || r.with_latest(Duration::from_secs(1), &mut fill).is_some());
                    }
                }
            }
            if !live {
                put(out.data, ls, &black_field);
            }
        }
        out.second_field = second;
        // La trame du bas : l'époque qui suit celle du haut.
        let ts = slots.at(cur_e + second as u64);
        out.timestamp = ts;
        clock.report(ts);
        out.send_field(second);
        frames += 1;
        if v.interlaced {
            second = !second;
        }
        if stats_at.elapsed() >= Duration::from_secs(2) {
            stats_at = Instant::now();
            sending.on(tx.thread());
            if let Some(t) = tx.counters() {
                set(&|s| s.mtl_tx = Some(t.into()));
            }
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
                s.source_late = late;
                s.missed_slots = slots.missed;
                s.resyncs = slots.resyncs;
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

    #[test]
    fn mtl_opens_without_flows_only_to_hold_the_ptp_in_dpdk() {
        use super::super::NetworkRoles;
        let cfg = |io: MediaIo, ptp: &str| HardwareConfig {
            network: NetworkRoles { media_io: io, media1: "enp1s0f0np0".into(), media2: "enp1s0f1np1".into(), ptp: ptp.into(), ..Default::default() },
            ..Default::default()
        };
        let opens = |c: &HardwareConfig, flows: usize| should_open(false, flows, super::super::mtl_ptp::by_mtl(c));
        // DPDK, le PTP sur un port média (l'un ou l'autre) : ouvert au démarrage, sans flux.
        assert!(opens(&cfg(MediaIo::Dpdk, "enp1s0f0np0"), 0));
        assert!(opens(&cfg(MediaIo::Dpdk, "enp1s0f1np1"), 0));
        // Le PTP ailleurs, ou par ptp4l (Noyau, AF_XDP) : au premier flux seulement.
        for c in [cfg(MediaIo::Dpdk, "eno1"), cfg(MediaIo::Dpdk, ""), cfg(MediaIo::Kernel, "enp1s0f0np0"), cfg(MediaIo::AfXdp, "enp1s0f0np0")] {
            assert!(!opens(&c, 0), "{:?}", c.network.media_io);
            assert!(opens(&c, 1));
        }
        // Déjà ouvert : jamais rouvert (et pas fermé faute de flux).
        assert!(!should_open(true, 0, true) && !should_open(true, 3, false));
    }

    #[test]
    fn a_dpdk_port_has_one_address() {
        use super::super::ip::{IfaceIp, Mode, Wanted};
        let fixed = Wanted {
            interfaces: vec![IfaceIp { name: "enp1s0f0np0".into(), mode: Mode::Static, addresses: vec!["10.1.1.200/24".into()], ..Default::default() }],
            ..Default::default()
        };
        // Rien de donné dans les réglages du ST 2110 : l'adresse fixe de l'interface.
        assert_eq!(dpdk_address("enp1s0f0np0", "", &fixed, None).as_deref(), Some("10.1.1.200/24"));
        // L'adresse fixe d'abord (une seule adresse : celle d'avant, gardée, ne la contredit pas) ;
        // sans adresse fixe, celle d'avant.
        assert_eq!(dpdk_address("enp1s0f0np0", "10.1.1.21/24", &fixed, None).as_deref(), Some("10.1.1.200/24"));
        assert_eq!(dpdk_address("enp1s0f1np1", "10.2.1.21/24", &fixed, Some("10.2.1.5/24")).as_deref(), Some("10.2.1.21/24"));
        // Sans adresse fixe : celle du noyau, tant qu'il la voit ; sinon aucune.
        assert_eq!(dpdk_address("enp1s0f1np1", "", &fixed, Some("10.2.1.5/24")).as_deref(), Some("10.2.1.5/24"));
        assert_eq!(dpdk_address("enp1s0f1np1", "", &fixed, None), None);
        let dhcp = Wanted { interfaces: vec![IfaceIp { name: "enp1s0f1np1".into(), mode: Mode::Dhcp, ..Default::default() }], ..Default::default() };
        assert_eq!(dpdk_address("enp1s0f1np1", "", &dhcp, None), None);
        assert_eq!(media_cidr("10.1.1.200/24"), Some(("10.1.1.200".parse().unwrap(), "255.255.255.0".parse().unwrap())));
        assert_eq!(media_cidr("10.1.1.200"), Some(("10.1.1.200".parse().unwrap(), "255.255.255.0".parse().unwrap())));
        assert_eq!(media_cidr(""), None);
        assert_eq!(media_cidr("0.0.0.0/24"), None);
    }

    #[test]
    fn a_problem_of_mtl_is_said_in_french() {
        let e = no_address("enp1s0f0np0");
        assert!(problem_fr(&e).starts_with("adresse du port média enp1s0f0np0 manquante (DPDK)"));
        assert_eq!(problem_cause(&e), "adresse du port média manquante (DPDK)");
        assert!(problem_fr("enp1s0f0np0: its PCI address is unknown").contains("introuvable"));
        assert_eq!(problem_cause("whatever"), "MTL pas ouvert");
    }

    #[test]
    fn each_leg_has_its_bit_rate() {
        let t0 = Instant::now();
        let st = |a: u64, b: u64| strata_mtl::RxStats { received: 10, legs: [(10, 0), (9, 1)], bytes: [a, b], ..Default::default() };
        let mut io = IoStatus::default();
        io.count_at(st(1_000_000, 1_000_000), 2, t0);
        assert_eq!(io.legs[0].mbps, None);
        // Une seconde : 125 000 octets sur la rouge (1 Mb/s), 62 500 sur la bleue.
        io.count_at(st(1_125_000, 1_062_500), 2, t0 + Duration::from_secs(1));
        assert_eq!(io.legs[0].mbps, Some(1.0));
        assert_eq!(io.legs[1].mbps, Some(0.5));
        assert_eq!(io.mbps, Some(1.5));
        // Une lecture trop proche : le débit de la mesure d'avant reste.
        io.count_at(st(1_130_000, 1_070_000), 2, t0 + Duration::from_millis(1_100));
        assert_eq!(io.legs[1].mbps, Some(0.5));
        // Une seule patte : une seule valeur.
        let mut one = IoStatus::default();
        one.count_at(st(0, 0), 1, t0);
        one.count_at(st(250_000, 0), 1, t0 + Duration::from_secs(1));
        assert_eq!(one.legs.len(), 1);
        assert_eq!(one.legs[0].mbps, Some(2.0));
    }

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

    fn sender(id: &str, source: &str) -> FlowPlan {
        FlowPlan {
            id: id.into(),
            name: Label(id.to_uppercase()),
            mxl: super::super::handover::Target::new(source.to_string()),
            input: false,
            legs: vec![(0, Ipv4Addr::new(239, 1, 1, 1), 5004, None)],
            payload_type: 96,
            kind: Kind::Video(strata_mtl::Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true }),
            pacing: strata_mtl::Pacing::Narrow,
            jpegxs: None,
            detect: false,
            ipmx: None,
            lead: Default::default(),
            tai_offset: 37,
        }
    }

    #[test]
    fn a_new_source_does_not_restart_the_sender() {
        let running = [sender("pgm", "2110/cam1"), sender("clean", "2110/clean")];
        // PGM passe de CAM 1 à la mire : gardé (pas de relance), sa source passée au fil.
        let plan = vec![sender("pgm", "pattern/bars"), sender("clean", "2110/clean")];
        assert!(running.iter().all(|r| kept(r, &plan)), "the source is not part of the identity of a flow");
        assert_eq!(retarget_plans(running.iter(), &plan), vec![("pgm".to_string(), "pattern/bars".to_string())]);
        // Une autre adresse : relancé (et rien à passer au fil d'avant).
        let mut moved = sender("pgm", "pattern/bars");
        moved.legs[0].1 = Ipv4Addr::new(239, 1, 1, 2);
        assert!(!kept(&running[0], &[moved.clone()]));
        assert!(retarget_plans(running.iter(), &[moved]).is_empty());
        // Un flux reçu n'a pas de source à changer.
        let rx = FlowPlan { input: true, ..sender("cam", "2110/cam") };
        assert!(retarget_plans([rx].iter(), &[FlowPlan { input: true, ..sender("cam", "x") }]).is_empty());
    }

    /// Une sortie allumée ou coupée change l'avance commune, un nouveau nom change le flux : aucun
    /// des deux ne coupe ceux qui partent.
    #[test]
    fn neither_the_lead_nor_the_name_restarts_a_flow() {
        let run = sender("pgm", "2110/cam1");
        let mut plan = sender("pgm", "2110/cam1");
        plan.lead = super::super::handover::Target::new(Lead { ns: 40_000_000, video_rate: Some((50, 1, 2)) });
        plan.name = Label("Antenne".into());
        assert!(kept(&run, &[plan.clone()]));
        plan.payload_type = 97;
        assert!(!kept(&run, &[plan]));
    }

    #[test]
    fn ancillary_grains_follow_the_picture() {
        // La même cadence : le même grain.
        assert_eq!(source_grains(1000, (50, 1), (50, 1)), 1000..1001);
        // Une source à 25 dans un flux à 50 : un grain sur deux ; à 50 dans 25 : deux par image.
        assert_eq!(source_grains(1000, (50, 1), (25, 1)), 500..501);
        assert!(source_grains(1001, (50, 1), (25, 1)).is_empty());
        assert_eq!(source_grains(500, (25, 1), (50, 1)), 1000..1002);
        // 59,94 dans 50 : aucun grain perdu ni répété.
        let all: Vec<u64> = (0..5000).flat_map(|w| source_grains(w, (50, 1), (60_000, 1001))).collect();
        assert!(all.windows(2).all(|p| p[1] == p[0] + 1));
    }

    #[test]
    fn one_software_send_thread_per_hd_video() {
        use super::super::capacity::video_mbps;
        assert_eq!(quota_for(0.0), 0, "rien d'envoyé : le réglage de MTL");
        let i50 = video_mbps(1920, 1080, (25, 1));
        let p50 = video_mbps(1920, 1080, (50, 1));
        // Deux 1080i50 ne tiennent pas sur un fil ; un 1080p50 tient seul sur le sien.
        assert!(2.0 * i50 > quota_for(i50) as f64 && i50 <= quota_for(i50) as f64);
        assert!(p50 <= quota_for(p50) as f64 && 2.0 * i50 <= quota_for(p50) as f64);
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

    /// L'époque de MTL la plus proche d'un instant (`st_tai_to_nearest_epoch`).
    fn nearest_epoch(t: u64, num: u64, den: u64) -> u64 {
        let d = 1_000_000_000u128 * den as u128;
        ((t as u128 * num as u128 + d / 2) / d) as u64
    }

    /// Les créneaux d'envoi : toujours le suivant, sur la grille de MTL, jamais en arrière ; un
    /// retard saute des créneaux (sans rafale), l'heure revenue en arrière recale.
    #[test]
    fn sent_pictures_follow_the_mtl_epochs() {
        for (num, den, step) in [(50u64, 1u64, 1u64), (60_000, 1001, 1), (50, 1, 2), (60_000, 1001, 2), (30_000, 1001, 1)] {
            let mut s = Slots::new(num, den, step);
            let ft = 1_000_000_000 * den / num;
            let mut now = 1_700_000_037_000_000_000u64;
            let mut prev: Option<u64> = None;
            for _ in 0..500 {
                let e = s.take(now, ft);
                // Sur la grille : MTL la met à cette époque, l'horodatage RTP en sort exact.
                assert_eq!(nearest_epoch(s.at(e), num, den), e);
                assert_eq!(e % step, 0, "a top field on an even epoch");
                assert!(s.at(e) >= now + ft, "handed to MTL a field before its epoch");
                if let Some(p) = prev {
                    assert_eq!(e, p + step, "always the next one");
                }
                prev = Some(e);
                // L'envoi suit l'horloge : une image (deux trames) plus tard.
                now = s.at(e) - ft;
            }
            assert_eq!((s.missed, s.resyncs), (0, 0));
            // 100 ms de retard : les créneaux passés sont sautés, le suivant est à l'heure.
            let e0 = prev.unwrap() + step;
            now += 100_000_000;
            let e = s.take(now, ft);
            assert!(e > e0 && s.at(e) >= now + ft && s.at(e) < now + ft + step * ft + ft);
            assert_eq!(s.missed, (e - e0) / step);
            // L'heure revenue en arrière de 5 s : recalé, une fois.
            let e2 = s.take(now - 5_000_000_000, ft);
            assert!(e2 < e && s.resyncs == 1);
        }
    }

    /// L'avance du contenu sur l'envoi : 80 ms et le décalage TAI − UTC, en images entières (en
    /// entrelacé, un nombre pair de trames : la trame du haut reste en haut).
    #[test]
    fn the_lead_is_whole_pictures() {
        let ns = 37_080_000_000i64;
        assert_eq!(lead_units(ns, 50, 1, 1), 1854);
        assert_eq!(lead_units(ns, 50, 1, 2), 1854);
        assert_eq!(lead_units(ns, 25, 1, 1), 927);
        // 59,94 : 2222,6 images → 2223 ; en trames entrelacées, pair.
        assert_eq!(lead_units(ns, 60_000, 1001, 1), 2223);
        assert_eq!(lead_units(ns, 60_000, 1001, 2) % 2, 0);
        // Le son : à l'échantillon.
        assert_eq!(lead_units(ns, 48_000, 1, 1), 1_779_840);
        assert_eq!(lead_units(80_000_000, 48_000, 1, 1), 3_840);
    }

    /// Le son part avec la même avance que l'image, aux cadences 1001 aussi.
    #[test]
    fn audio_and_video_leads_match() {
        let ns = 37_080_000_000i64;
        for (num, den, step) in [(50, 1, 1), (50, 1, 2), (60_000, 1001, 1), (60_000, 1001, 2), (24_000, 1001, 1), (30_000, 1001, 1)] {
            let video_s = lead_units(ns, num, den, step) as f64 * den as f64 / num as f64;
            let audio_s = audio_lead(ns, Some((num, den, step))) as f64 / 48_000.0;
            assert!((video_s - audio_s).abs() < 21e-6, "{num}/{den}: {video_s} vs {audio_s}");
        }
        // Sans cadence unique : exacte.
        assert_eq!(audio_lead(ns, None), 1_779_840);
    }

    #[test]
    fn frames_are_handed_two_periods_ahead_or_more() {
        // 50p : marge 40 ms (2 périodes), remise 50 ms (2,5) ; 59,94 : 2 et 2,5 périodes.
        assert_eq!(hand_ahead(20_000_000), (40_000_000, 50_000_000));
        // L'avance du contenu : marge + trois images ; le contenu lu trois images derrière.
        assert_eq!(content_lead_ns(&[]), 80_000_000);
        assert_eq!(content_lead_ns(&[(50, 1, 1)]), 100_000_000);
        assert_eq!(content_lead_ns(&[(50, 1, 2)]), 160_000_000);
        assert_eq!(content_lead_ns(&[(25, 1, 1)]), 160_000_000);
        assert_eq!(content_lead_ns(&[(50, 1, 1), (25, 1, 1)]), 160_000_000);
        for &(num, den, step) in &[(50u64, 1u64, 1u64), (50, 1, 2), (25, 1, 1), (60000, 1001, 1), (60000, 1001, 2), (30000, 1001, 1), (24000, 1001, 1)] {
            let grain = 1_000_000_000 * den / num;
            let lead = lead_units(content_lead_ns(&[(num, den, step)]) as i64, num, den, step) as u64;
            let margin = hand_ahead(grain).0.div_ceil(grain);
            assert!(lead >= margin + 3 * step, "{num}/{den} ×{step}: {lead} grains");
            assert!(content_lead_ns(&[(num, den, step)]) < 200_000_000, "MXL keeps 200 ms");
        }
        assert_eq!(hand_ahead(16_683_350), (33_366_700, 41_708_375));
        // 25p : plafonnées (le contenu doit rester en avance de la remise).
        assert_eq!(hand_ahead(40_000_000), (40_000_000, 50_000_000));
        // Le son, des blocs de 10 ms : 20 et 25 ms.
        assert_eq!(hand_ahead(10_000_000), (20_000_000, 25_000_000));
    }

    #[test]
    fn mtl_and_senders_get_isolated_cores() {
        assert_eq!(parse_cpu_list(" 2-4,7\n"), vec![2, 3, 4, 7]);
        assert_eq!(parse_cpu_list(""), Vec::<usize>::new());
        assert_eq!(cpu_plan(&[], None), Cpus::default());
        assert_eq!(cpu_plan(&[3], None), Cpus { mtl: Some("3".into()), senders: vec![] });
        assert_eq!(cpu_plan(&[2, 3, 4, 5], None), Cpus { mtl: Some("2,3".into()), senders: vec![4, 5] });
        assert_eq!(cpu_plan(&[2, 3, 4], None), Cpus { mtl: Some("2,3".into()), senders: vec![4] });
        assert_eq!(cpu_plan(&[2, 3, 4], Some("2")), Cpus { mtl: Some("2".into()), senders: vec![3, 4] });
    }

    /// Ce qui part quand l'image du créneau n'est pas là : une image plus ancienne arrivée depuis
    /// la dernière envoyée, jamais une plus récente que le créneau, jamais en arrière.
    #[test]
    fn a_late_source_never_makes_the_picture_jump() {
        // Progressif : la source a 2 images de retard (tête 98, créneau 100, dernière envoyée 97).
        assert_eq!(fallbacks(complete_top(98, 1), 100, Some(97), 1), vec![98]);
        // Rien de neuf depuis la dernière : on la répète (pas de candidat).
        assert!(fallbacks(complete_top(97, 1), 100, Some(97), 1).is_empty());
        // La tête au-delà du créneau, mais l'image du créneau manque (sautée par l'écrivain) :
        // celles d'avant elle seulement.
        assert_eq!(fallbacks(complete_top(103, 1), 100, Some(97), 1), vec![99, 98]);
        // Au départ : quatre au plus.
        assert_eq!(fallbacks(complete_top(98, 1), 100, None, 1), vec![98, 97, 96, 95]);
        // Entrelacé : des images entières (premier grain pair).
        assert_eq!(complete_top(101, 2), Some(100));
        assert_eq!(complete_top(100, 2), Some(98));
        assert_eq!(fallbacks(complete_top(101, 2), 104, Some(96), 2), vec![100, 98]);
        assert_eq!(fallbacks(complete_top(1, 2), 4, None, 2), vec![0]);
    }

    /// Les files de la carte : une par patte de flux. Avant, 16 au plus par port : un receveur
    /// complet (vidéo, deux sons, ANC) en prend 4, le cinquième ne s'ouvrait plus.
    #[test]
    fn the_card_queues_follow_the_flows() {
        let flow = |id: &str, dir: Direction, essence: Essence, n: u8| super::super::Flow {
            id: id.into(),
            name: id.into(),
            group: id.split('-').next().unwrap().into(),
            direction: dir,
            essence,
            red: format!("239.1.{n}.1:5004").parse().unwrap(),
            blue: Some(format!("239.2.{n}.1:5004").parse().unwrap()),
            ..Default::default()
        };
        let mut cfg = HardwareConfig::default();
        cfg.network.media_mode = MediaMode::Redundant;
        let mut n = 0u8;
        for r in 0..8 {
            for (e, what) in [(Essence::Video, "v"), (Essence::Audio, "a1"), (Essence::Audio, "a2"), (Essence::Data, "anc")] {
                n += 1;
                cfg.flows.push(flow(&format!("rx{r}-{what}"), Direction::Input, e, n));
            }
        }
        let need = queue_needs(&cfg);
        // 2022-7 : chaque patte sur son port.
        assert_eq!(need, [Queues { tx: 0, rx: 32 }, Queues { tx: 0, rx: 32 }]);
        let q = queues_for(MediaIo::Dpdk, need[0], None);
        assert!(q.rx >= 32 + 16 && q.rx <= DPDK_MAX_QUEUES);
        // Huit receveurs complets ouverts, et encore de la place.
        let c = port_capacity(Some(q), need[0], None);
        assert_eq!(c.receivers_left, Some((q.rx - 32) / 4));
        assert!(!c.restart);
        // AF_XDP : les canaux de la carte décident (une paire gardée pour l'envoi du système).
        let x = queues_for(MediaIo::AfXdp, need[0], Some(24));
        assert_eq!(x, Queues { tx: 23, rx: 24 });
        let c = port_capacity(Some(x), need[0], None);
        assert!(c.restart && c.receivers_left == Some(0), "more legs than the card has queues: said, not silent");
        // La carte qui en a donné moins que demandé : sa limite compte.
        let c = port_capacity(Some(q), Queues { tx: 0, rx: 20 }, Some(Queues { tx: 0, rx: 24 }));
        assert_eq!(c.receivers_left, Some(1));
        // Socket du noyau : pas de plafond de files.
        assert_eq!(port_capacity(None, need[0], None).receivers_left, None);
        // Une ANC coupée ne prend pas de file.
        cfg.flows.iter_mut().filter(|f| f.essence == Essence::Data).for_each(|f| f.unused = true);
        assert_eq!(queue_needs(&cfg)[0].rx, 24);
    }
}
