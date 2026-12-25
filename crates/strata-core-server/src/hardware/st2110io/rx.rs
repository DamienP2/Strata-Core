//! Reçu : MTL → flux MXL.
use super::*;

/// Les horodatages RTP d'un flux reçu, ramenés à l'heure TAI du serveur (en ticks de l'horloge
/// média) : l'image et le son reçus sont posés dans MXL à l'instant où ils ont été pris, pas à leur
/// arrivée (une image n'arrive entière qu'après sa durée, le son par petits blocs) ; ils restent
/// calés comme à l'émission. L'émetteur et nous sur le même PTP (ST 2059), à des secondes entières
/// près (TAI et UTC mélangés) : sinon, posé à l'arrivée.
pub(crate) struct RtpTime {
    pub(super) clock: i64,
    /// Le décalage en secondes entières, appris au premier horodatage.
    pub(super) shift: Option<i64>,
    /// Les horodatages refusés de suite : au-delà de 50, le décalage est réappris.
    pub(super) misses: u32,
    /// L'avance moyenne de l'horodatage sur l'arrivée (ticks), lissée.
    pub(super) late: Option<f64>,
    /// Le plus petit et le plus grand de cette avance depuis la dernière lecture (ticks).
    pub(super) range: Option<(i64, i64)>,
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
    pub(super) phase: Option<f64>,
    /// Les images de suite loin de cette phase.
    pub(super) off: u32,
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
    pub(super) interlaced: bool,
    pub(super) grid: GrainGrid,
    /// Les grains par seconde (des trames en entrelacé).
    pub(super) rate: (u64, u64),
    /// La trame du haut qui vient d'être écrite : son horodatage RTP et son index.
    pub(super) top: Option<(u32, u64)>,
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
pub(super) fn receive_audio(f: &FlowPlan, a: &strata_mtl::Audio, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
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

pub(super) fn to_mxl(a: strata_mtl::Anc) -> strata_mxl::anc::Packet {
    strata_mxl::anc::Packet { c: a.c, line: a.line, offset: a.offset, s: a.s, stream: a.stream, did: a.did, sdid: a.sdid, udw: a.udw }
}

/// Données reçues : MTL → flux de données MXL `2110/<flux>` (un grain par bloc reçu).
pub(super) fn receive_data(f: &FlowPlan, v: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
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

/// Combien de temps des paquets peuvent arriver sans format reconnu (détection) ou sans image
/// entière (réception au format détecté) avant de chercher le format de nouveau.
pub(super) const DETECT_AGAIN: Duration = Duration::from_secs(3);

/// Le nombre d'images de suite à une autre cadence que celle du format détecté avant de le
/// chercher de nouveau (2 s à 50 images/s).
pub(super) const OTHER_RATE: u32 = 100;

/// Pourquoi une réception au format détecté s'est arrêtée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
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
pub(super) struct RateWatch {
    pub(super) expected: u32,
    pub(super) prev: Option<u32>,
    /// L'autre écart vu, et depuis combien d'images de suite.
    pub(super) other: Option<(u32, u32)>,
}

impl RateWatch {
    /// `fields` : images (ou trames) par seconde, en fraction.
    pub(super) fn new((num, den): (u64, u64)) -> RateWatch {
        RateWatch { expected: (90_000 * den / num.max(1)) as u32, prev: None, other: None }
    }

    /// Une image entière, d'horodatage `rtp` : true quand la cadence a changé pour de bon.
    pub(super) fn changed(&mut self, rtp: u32) -> bool {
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
pub(super) fn detect(f: &FlowPlan, mtl: &Mtl, stop: &AtomicBool, set: Setter) -> Result<Option<strata_mtl::Video>, String> {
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
pub(super) fn receive(f: &FlowPlan, video: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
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
pub(super) fn receive_as(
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
