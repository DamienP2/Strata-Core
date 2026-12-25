//! Envoyé : flux MXL → MTL, à l'heure ; du noir quand rien n'arrive.
use super::*;

/// L'horloge des flux envoyés (ST 2110-10/-21). L'envoi suit l'heure de MTL (TAI, tenue par PTP),
/// pas l'appli : un créneau par époque de MTL (une image, une trame en entrelacé, un bloc de son),
/// toujours le suivant ([`Slots`]), horodaté à son époque exacte. Chaque créneau porte le contenu
/// posé dans MXL une avance fixe plus tôt (la même pour tous les flux : image et son restent
/// calés) ; une source en retard fait répéter l'image d'avant (ou un bloc muet), jamais décaler ni
/// rattraper. IPMX : le rapport RTCP de chaque image part juste avant elle (pendant la précédente).
pub(super) struct TxClock {
    /// L'heure de MTL (TAI) moins celle de MXL, en secondes entières (la même horloge, l'une en
    /// TAI, l'autre parfois en UTC). Revue chaque seconde ([`Self::refresh`]) : le décalage TAI
    /// du noyau peut être posé après le départ.
    pub(super) offset: i64,
    pub(super) checked: Instant,
    /// L'avance commune : la voulue, et celle en cours.
    pub(super) lead: crate::hardware::handover::Target<Lead>,
    pub(super) now_lead: Lead,
    /// Un créneau n'est pris que s'il commence au moins `margin_ns` après maintenant.
    pub(super) margin_ns: u64,
    /// L'image (le bloc) est remise à MTL `ahead_ns` avant son époque : MTL la garde jusque-là
    /// (cadencement par l'appelant), un retard du fil ne la met pas en retard.
    pub(super) ahead_ns: u64,
    pub(super) tai_offset_ns: u64,
    pub(super) rep: Option<crate::hardware::ipmx::Reporter>,
    /// Un nouveau bloc IPMX (la clock ref annoncée a changé).
    pub(super) update: Option<Arc<Mutex<Option<Vec<u8>>>>>,
    /// Pourquoi les rapports ne partent pas (port média en DPDK : le noyau n'a pas son adresse).
    pub(super) error: Option<String>,
    pub(super) rate: u64,
    pub(super) packets: u32,
    pub(super) octets: u32,
}

impl TxClock {
    pub(super) fn open(f: &FlowPlan, mxl: &Mxl, period_ns: u64, rate: u64) -> TxClock {
        let (rep, error, packets, octets) = match &f.ipmx {
            Some(p) => match crate::hardware::ipmx::Reporter::open(&p.legs, p.ssrc, p.block.clone()) {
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
    pub(super) fn refresh(&mut self, mxl: &Mxl, name: &str) -> bool {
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
    pub(super) fn now(&self) -> u64 {
        if let Some(t) = crate::hardware::mtl_ptp::time_ns() {
            return t;
        }
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) + self.tai_offset_ns
    }

    /// L'avance du contenu sur l'envoi, en unités à `num/den` par seconde, arrondie à un multiple
    /// de `step` (en entrelacé, 2 : une trame du haut reste sur une époque paire). Le contenu du
    /// créneau `e` est l'unité `e − avance` de MXL.
    pub(super) fn lead_units(&self, num: u64, den: u64, step: u64) -> i64 {
        lead_units(self.offset + self.now_lead.ns as i64, num, den, step)
    }

    /// Attend `ahead_ns` avant l'époque `ts` : MTL reçoit l'image en avance et la garde jusqu'à son
    /// époque (cadencement par l'appelant) ; pas plus tôt (ses tampons sont comptés). IPMX : son
    /// rapport RTCP part alors.
    pub(super) fn report(&mut self, ts: u64) {
        let now = self.now();
        if ts > now + self.ahead_ns {
            // À échéance absolue : le fil suspendu juste avant de dormir ne dort pas plus.
            crate::hardware::rt::sleep(Duration::from_nanos((ts - self.ahead_ns - now).min(1_000_000_000)));
        }
        if let Some(r) = self.rep.as_mut() {
            if let Some(b) = self.update.as_ref().and_then(|u| u.lock().unwrap_or_else(|e| e.into_inner()).take()) {
                r.set_block(b);
            }
            r.report(ts, crate::hardware::ipmx::rtp_of(ts, self.rate), self.packets, self.octets);
        }
    }
}

pub(super) fn hand_ahead(period_ns: u64) -> (u64, u64) {
    let margin = (2 * period_ns).min(40_000_000);
    (margin, (margin + period_ns / 2).min(50_000_000))
}

/// L'avance du contenu sur l'envoi, la même pour tous les flux envoyés : le contenu d'un créneau
/// est lu au plus tard une marge avant son départ (`hand_ahead`), et doit alors être au moins
/// `strata_mxl::sync::LATENCY` images derrière l'image en cours (une appli écrit l'image N dans le
/// grain N avec jusqu'à deux images de retard) : marge + trois images, pour la cadence d'images
/// qui en demande le plus ; 80 ms au moins (le son seul). `rates` : (grains par seconde `num/den`,
/// grains par image).
pub(super) fn content_lead_ns(rates: &[(u64, u64, u64)]) -> u64 {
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
pub(super) fn audio_lead(ns: i64, video: Option<(u64, u64, u64)>) -> i64 {
    match video {
        Some((num, den, step)) => {
            let units = lead_units(ns, num, den, step);
            (units as f64 * 48_000.0 * den.max(1) as f64 / num.max(1) as f64).round() as i64
        }
        None => lead_units(ns, 48_000, 1, 1),
    }
}

pub(super) fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a.max(1)
    } else {
        gcd(b, a % b)
    }
}

/// L'instant (ns) du grain `g` à la cadence `num/den`, arrondi au-dessus : l'horodatage RTP qui en
/// sort retombe sur lui.
pub(super) fn grain_ns(g: u64, num: u64, den: u64) -> u64 {
    (g as u128 * 1_000_000_000 * den as u128).div_ceil(num.max(1) as u128) as u64
}

/// `ns` en unités à `num/den` par seconde, au multiple de `step` le plus proche.
pub(super) fn lead_units(ns: i64, num: u64, den: u64, step: u64) -> i64 {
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
    pub(super) num: u64,
    pub(super) den: u64,
    pub(super) step: u64,
    pub(super) next: Option<u64>,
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
    pub(super) fn first(&self, now: u64, margin: u64) -> u64 {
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

/// Son envoyé : flux audio MXL `2110/<flux>` (écrit par l'appli) ou celui du flux du serveur réglé
/// (`FlowPlan::mxl`) → MTL ; du silence sans lui.
///
/// Un bloc de 10 ms par créneau de l'heure de MTL ([`Slots`]), horodaté sur sa grille, toujours le
/// suivant : le son posé dans MXL l'avance plus tôt. Une source en retard donne un bloc muet (et
/// l'avance grandit d'un bloc, jusqu'à 200 ms : le son ne se perd pas, il part un bloc plus tard) ;
/// l'avance reprend ensuite sa valeur, un bloc à la fois (fondu), quand la source a de nouveau de
/// l'avance. Jamais de saut d'horodatage.
pub(super) fn send_audio(f: &FlowPlan, a: &strata_mtl::Audio, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
    let tx = mtl.atx(&f.name, &legs(f), f.payload_type, a, Some(f.ipmx.as_ref().map_or(0, |p| p.ssrc)))?;
    // IPMX : un rapport RTCP par bloc de 10 ms (TR-10-1 § 8.10.1).
    let period = a.frame_ms as u64 * 1_000_000;
    let mut clock = TxClock::open(f, mxl, period, 48_000);
    // La source à l'antenne, et celle qui la remplacera dès que son son arrive.
    let mut hand = crate::hardware::handover::Handover::new(f.mxl.get());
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

pub(super) fn to_mtl(p: strata_mxl::anc::Packet) -> strata_mtl::Anc {
    strata_mtl::Anc { c: p.c, line: p.line, offset: p.offset, s: p.s, stream: p.stream, did: p.did, sdid: p.sdid, udw: p.udw }
}

/// Données envoyées : flux de données MXL `2110/<flux>` (écrit par l'appli) → MTL, un bloc par
/// image (par trame en entrelacé), vide sans elle : aux mêmes créneaux que l'image ([`Slots`]), avec
/// la même avance du contenu. Une source en retard ne décale jamais la suite.
pub(super) fn send_data(f: &FlowPlan, v: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter) -> Result<(), String> {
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
pub(super) fn source_grains(want: u64, ours: (u64, u64), theirs: (u32, u32)) -> std::ops::Range<u64> {
    let first = |w: u64| {
        let n = w as u128 * ours.1 as u128 * theirs.0.max(1) as u128;
        n.div_ceil(ours.0 as u128 * theirs.1.max(1) as u128) as u64
    };
    first(want)..first(want + 1)
}

/// Rien de remis à MTL depuis deux secondes : il ne rend plus de tampon.
pub(super) fn stuck(sent_at: Instant) -> bool {
    sent_at.elapsed() >= Duration::from_secs(2)
}

pub(super) fn stalled(s: &mut IoStatus) {
    s.state = IoState::Error;
    s.error = Some("MTL no longer sends this flow".into());
}

/// Envoyé : flux MXL `2110/<flux>` (écrit par l'appli) ou celui du flux du serveur réglé
/// (`FlowPlan::mxl`) → MTL ; du noir quand rien n'arrive.
/// Le premier grain de l'image entière la plus récente d'un flux dont le dernier grain écrit est
/// `head` (en entrelacé, `step` 2 : une image finit sur un grain impair).
pub(super) fn complete_top(head: u64, step: u64) -> Option<u64> {
    match (step, head % 2) {
        (2, 1) => Some(head - 1),
        (2, _) => head.checked_sub(2),
        _ => Some(head),
    }
}

/// Les images à essayer, de la plus récente, quand celle du créneau (`want`) n'est pas là : celles
/// d'avant elle arrivées après la dernière envoyée (`last`), quatre au plus. Jamais une image
/// après `want` (l'envoi resterait en avance sur son horloge) ni avant `last` (en arrière).
pub(super) fn fallbacks(top: Option<u64>, want: u64, last: Option<u64>, step: u64) -> Vec<u64> {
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

pub(super) fn send(f: &FlowPlan, video: &strata_mtl::Video, mtl: &Mtl, mxl: &Mxl, stop: &AtomicBool, set: Setter, kick: Option<&Kick>) -> Result<(), String> {
    // Le fil de MTL qui l'envoie ne dort pas pendant ce temps.
    let mut sending = crate::hardware::cores::Sending::begin();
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
    let mut hand = crate::hardware::handover::Handover::new(f.mxl.get());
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
            if crate::hardware::followable(&theirs).is_some() {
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
