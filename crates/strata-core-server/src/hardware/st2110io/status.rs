//! L'état d'un flux ST 2110 : ce que l'interface et les alertes en montrent.
use super::*;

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
    pub(super) prev: Option<(std::time::Instant, u64, u64, [u64; 2])>,
    /// Son : la crête de chaque canal (linéaire, 0 à 1) des 100 dernières ms, et quand.
    #[serde(skip)]
    pub(super) peaks: Option<(Instant, Vec<f32>)>,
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
    pub(super) fn count(&mut self, st: strata_mtl::RxStats, legs: usize) {
        self.count_at(st, legs, std::time::Instant::now());
    }

    pub(super) fn count_at(&mut self, st: strata_mtl::RxStats, legs: usize, now: std::time::Instant) {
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
    pub(super) fn late(&mut self, avg: Option<f64>, range: Option<(f64, f64)>) {
        self.rtp_late_us = avg;
        if let Some((lo, hi)) = range {
            self.rtp_late_min_us = Some(self.rtp_late_min_us.map_or(lo, |m| m.min(lo)));
            self.rtp_late_max_us = Some(self.rtp_late_max_us.map_or(hi, |m| m.max(hi)));
        }
    }
}

/// Le nom d'un son (« 2 can. L24 »).
/// Une crête linéaire en dBFS (au dixième, −120 pour le silence).
pub(super) fn dbfs(x: f32) -> f32 {
    if x <= 1e-6 {
        -120.0
    } else {
        (20.0 * x.log10() * 10.0).round() / 10.0
    }
}

/// Les crêtes par canal d'un son, mesurées par blocs et données toutes les 100 ms.
pub(super) struct Peaks {
    pub(super) max: Vec<f32>,
    pub(super) at: Instant,
}

impl Peaks {
    pub(super) fn new(channels: usize) -> Peaks {
        Peaks { max: vec![0.0; channels.max(1)], at: Instant::now() }
    }

    /// Ajoute un bloc entrelacé ; rend les crêtes une fois les 100 ms passées (et repart de zéro).
    pub(super) fn add(&mut self, pcm: &[f32]) -> Option<Vec<f32>> {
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
