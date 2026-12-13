//! La synchro d'image (frame-sync) : une sortie qui a sa propre horloge (SDI, NDI, encodeur)
//! lit un flux MXL à latence fixe derrière maintenant, une image de plus à chaque image de sortie,
//! au lieu de la tête (qui avance par à-coups selon l'heure d'écriture).
//!
//! La latence est constante : trois images derrière l'image en cours ([`LATENCY`]), ce qu'il faut
//! à une appli qui écrit l'image N dans le grain N avec jusqu'à deux images de retard. Elle ne
//! bouge que pour une source plus en retard que cela (elle monte d'une image, et y reste) et, sur
//! la dérive entre l'horloge de la sortie et celle de MXL, d'une image répétée ou sautée de temps
//! en temps ; jamais de rattrapage qui la ferait varier. Un créneau sans image (un trou de
//! l'écrivain) fait répéter la précédente.
//! Côté écrivain, [`place`] pose une image à l'index de son instant, avec la même hystérésis.

/// La latence visée : trois images derrière l'image en cours.
pub const LATENCY: u64 = 3;
/// Plus près de maintenant que la latence visée (horloge de sortie plus rapide) : l'image est
/// répétée.
const AHEAD: u64 = 0;
/// Plus de deux images au-delà de la latence (horloge de sortie plus lente ; l'image d'après là) :
/// une image est sautée. Deux : la gigue du réveil de la sortie (une image) n'en fait pas sauter.
const BEHIND: u64 = 2;
/// La latence ne monte pas au-delà de ce temps (MXL garde 200 ms).
const MAX_LATENCY_S: f64 = 0.15;
/// Combien d'images derrière la tête on cherche une image entière.
const BACK: u64 = 4;

/// Un grain (une image : son premier grain) vu par le lecteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Avail {
    /// Entier : lisible.
    Ready,
    /// Passé sans image (sauté par l'écrivain, ou plus dans MXL).
    Missing,
    /// Pas encore écrit.
    NotYet,
}

/// L'image à sortir à cette image de sortie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    /// Son premier grain (pair en entrelacé).
    pub first: u64,
    /// Une nouvelle image (faux : la précédente répétée).
    pub new: bool,
}

/// L'état d'une synchro d'image, et ses compteurs.
#[derive(Debug, Clone, Default)]
pub struct FrameSync {
    /// Le dernier créneau consommé (premier grain).
    pos: Option<u64>,
    /// L'image sortie en dernier.
    shown: Option<u64>,
    /// Images répétées (la suivante pas encore là, ou en avance).
    pub repeats: u64,
    /// Images sautées (trop de retard).
    pub drops: u64,
    /// Recalages (l'écart trop grand : l'heure a sauté, la source a repris).
    pub resyncs: u64,
    /// La latence tenue, en images (0 : [`LATENCY`]) : montée pour une source plus en retard.
    lat: u64,
}

impl FrameSync {
    pub fn new() -> FrameSync {
        FrameSync::default()
    }

    /// Repart de zéro (les compteurs restent).
    pub fn reset(&mut self) {
        self.pos = None;
        self.shown = None;
        self.lat = 0;
    }

    /// La latence tenue, en images derrière l'image en cours.
    pub fn latency(&self) -> u64 {
        self.lat.max(LATENCY)
    }

    /// L'image à sortir maintenant. `now` : l'index de grain de maintenant ; `head` : le dernier
    /// grain écrit ; `step` : grains par image (2 en entrelacé) ; `rate` : images par seconde ;
    /// `avail(i)` : l'image qui commence au grain `i`.
    pub fn decide(&mut self, now: u64, head: u64, step: u64, rate: f64, avail: impl Fn(u64) -> Avail) -> Option<Pick> {
        let step = step.max(1);
        let align = |i: u64| i / step * step;
        let lat = self.latency();
        let max_lat = ((rate * MAX_LATENCY_S) as u64).max(LATENCY);
        let target = align(now.saturating_sub(lat * step));
        // Au-delà, on recale (100 ms d'images : moins que ce que MXL garde).
        let resync = ((rate * 0.1).round() as u64).max(BEHIND + 1);
        // La plus récente image entière jusqu'à `limit`.
        let newest = |limit: u64| {
            let top = align((head + 1).saturating_sub(step));
            let start = top.min(limit);
            (0..BACK).filter_map(|k| start.checked_sub(k * step)).find(|&i| avail(i) == Avail::Ready)
        };
        let Some(pos) = self.pos else {
            let p = newest(target)?;
            self.pos = Some(p);
            self.shown = Some(p);
            return Some(Pick { first: p, new: true });
        };
        let next = pos + step;
        let mut want = next;
        if next > target + AHEAD * step {
            // En avance (horloge de sortie plus rapide, ou l'heure revenue en arrière).
            if next > target + resync * step {
                if let Some(p) = newest(target) {
                    return Some(self.jump(p));
                }
            }
            self.repeats += 1;
            return self.again(&newest, target);
        }
        if target > next + BEHIND * step {
            // En retard : on rattrape seulement s'il y a plus récent.
            match newest(target) {
                Some(p) if p >= next + resync * step => return Some(self.jump(p)),
                Some(p) if p > next => {
                    self.drops += 1;
                    want = next + step;
                }
                _ => {}
            }
        }
        match avail(want) {
            Avail::Ready => {
                self.pos = Some(want);
                self.shown = Some(want);
                Some(Pick { first: want, new: true })
            }
            Avail::Missing => {
                // Un trou de l'écrivain : son créneau passe, l'image d'avant reste.
                self.pos = Some(want);
                self.repeats += 1;
                self.again(&newest, target)
            }
            Avail::NotYet if lat < max_lat => {
                // La source est plus en retard que la latence : elle monte d'une image (attendue
                // au prochain tour), et y reste.
                self.lat = lat + 1;
                self.repeats += 1;
                self.again(&newest, target)
            }
            Avail::NotYet => {
                // Au plus haut : le créneau passe, comme un trou (la latence ne monte plus).
                self.pos = Some(want);
                self.repeats += 1;
                self.again(&newest, target)
            }
        }
    }

    fn jump(&mut self, p: u64) -> Pick {
        self.resyncs += 1;
        self.pos = Some(p);
        self.shown = Some(p);
        Pick { first: p, new: true }
    }

    /// L'image d'avant, encore ; plus là : la plus récente.
    fn again(&mut self, newest: &dyn Fn(u64) -> Option<u64>, target: u64) -> Option<Pick> {
        if let Some(s) = self.shown {
            if newest(s) == Some(s) {
                return Some(Pick { first: s, new: false });
            }
        }
        let p = newest(target)?;
        self.shown = Some(p);
        Some(Pick { first: p, new: true })
    }
}

/// Côté écrivain : où poser l'image de l'instant `at` (index de son premier grain) après la
/// dernière posée (`last`, son premier grain), `step` grains par image. Une image de plus à chaque
/// fois tant que l'instant reste à une image près (la gigue de l'arrivée ne fait ni trou ni
/// doublon) ; un trou si la source a pris plus d'une image de retard ; None (image jetée) si
/// l'écrivain a plus d'une image d'avance sur elle. `back` : au-delà de tant de grains d'avance,
/// l'heure est revenue en arrière : le flux garde sa suite.
pub fn place(last: Option<u64>, at: u64, step: u64, back: u64) -> Option<u64> {
    let step = step.max(1);
    let at = at / step * step;
    let Some(l) = last else { return Some(at) };
    let next = (l / step + 1) * step;
    if at > next + step {
        Some(at)
    } else if at + step >= next || next > at + back {
        Some(next)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un écrivain qui pose le grain `k` à l'instant `k + written_after` (en périodes), et une
    /// sortie qui tourne à `ratio` fois la cadence, de phase `phase` (en périodes).
    fn run(written_after: f64, ratio: f64, phase: f64, ticks: usize, holes: &[u64]) -> (Vec<u64>, FrameSync) {
        let mut fs = FrameSync::new();
        let mut out = Vec::new();
        for n in 0..ticks {
            let t = 100.0 + phase + n as f64 * ratio;
            let now = t.floor() as u64;
            let head = (t - written_after).floor() as u64;
            let avail = |i: u64| {
                if i > head {
                    Avail::NotYet
                } else if holes.contains(&i) {
                    Avail::Missing
                } else {
                    Avail::Ready
                }
            };
            if let Some(p) = fs.decide(now, head, 1, 50.0, avail) {
                out.push(p.first);
            }
        }
        (out, fs)
    }

    #[test]
    fn a_source_on_time_is_read_without_repeats_at_any_phase() {
        for ph in 0..20 {
            for after in [0.05, 0.5, 0.95, 1.4] {
                let (out, fs) = run(after, 1.0, ph as f64 / 20.0, 500, &[]);
                assert_eq!((fs.repeats, fs.drops, fs.resyncs), (0, 0, 0), "phase {ph} after {after}");
                assert!(out.windows(2).all(|w| w[1] == w[0] + 1));
            }
        }
    }

    #[test]
    fn a_slow_output_drops_rarely_and_a_fast_one_repeats_rarely() {
        // 1000 ppm : une image d'écart toutes les 1000 images.
        let (_, slow) = run(0.3, 1.001, 0.5, 5000, &[]);
        assert!(slow.drops <= 5 && slow.repeats == 0 && slow.resyncs == 0, "{slow:?}");
        let (_, fast) = run(0.3, 0.999, 0.5, 5000, &[]);
        assert!(fast.repeats <= 5 && fast.drops == 0 && fast.resyncs == 0, "{fast:?}");
    }

    #[test]
    fn a_hole_repeats_once_and_a_late_source_settles() {
        let (out, fs) = run(0.3, 1.0, 0.5, 100, &[150]);
        assert_eq!((fs.repeats, fs.drops), (1, 0));
        assert!(out.windows(2).all(|w| w[1] >= w[0]));
        // Une source 4 images en retard : quelques répétitions au départ, puis plus rien.
        let (_, fs) = run(4.2, 1.0, 0.5, 1000, &[]);
        assert!(fs.repeats <= 4 && fs.drops == 0 && fs.resyncs == 0, "{fs:?}");
    }

    /// Une appli qui écrit l'image N dans le grain N jusqu'à près de trois périodes après son
    /// début (deux images de retard), dans le désordre : lue trois images derrière maintenant, sans
    /// rien répéter ni sauter, à une latence qui ne bouge pas, à toute phase de la sortie.
    #[test]
    fn an_app_two_pictures_late_is_read_at_a_constant_latency() {
        // Le retard d'écriture de chaque grain : entre 0,3 et 2,95 périodes, pseudo-aléatoire.
        let late = |i: u64| 0.3 + ((i.wrapping_mul(2_654_435_761) >> 7) % 266) as f64 / 100.0;
        for ph in 0..20 {
            let mut fs = FrameSync::new();
            for n in 0..2000u64 {
                let t = 1000.0 + ph as f64 / 20.0 + n as f64;
                let now = t.floor() as u64;
                let written = |i: u64| i as f64 + late(i) <= t;
                let head = (0..now + 1).rev().find(|&i| written(i)).unwrap();
                let p = fs.decide(now, head, 1, 50.0, |i| if written(i) { Avail::Ready } else { Avail::NotYet }).unwrap();
                assert_eq!(now - p.first, LATENCY, "phase {ph} tick {n}");
                assert!(p.new);
            }
            assert_eq!((fs.repeats, fs.drops, fs.resyncs, fs.latency()), (0, 0, 0, LATENCY), "phase {ph}");
        }
    }

    /// Une source plus en retard que la latence : lue à son retard, qui ne bouge plus ; une source
    /// qui prend du retard en cours de route : la latence monte (une image répétée par cran), puis
    /// ne bouge plus.
    #[test]
    fn a_later_source_raises_the_latency_once() {
        let (out, fs) = run(4.6, 1.0, 0.5, 1000, &[]);
        assert_eq!((fs.repeats, fs.drops, fs.resyncs), (0, 0, 0), "{fs:?}");
        assert!(out.windows(2).all(|w| w[1] == w[0] + 1));
        let mut fs = FrameSync::new();
        let mut lags = Vec::new();
        for n in 0..1000u64 {
            let t = 100.5 + n as f64;
            let now = t.floor() as u64;
            let head = (t - if n < 500 { 1.4 } else { 4.6 }).floor() as u64;
            let p = fs.decide(now, head, 1, 50.0, |i| if i <= head { Avail::Ready } else { Avail::NotYet }).unwrap();
            lags.push(now - p.first);
        }
        assert!(lags[..500].iter().all(|l| *l == LATENCY), "{lags:?}");
        assert_eq!(fs.latency(), 5);
        assert!(lags[510..].iter().all(|l| *l == 5), "{lags:?}");
        assert!((fs.repeats, fs.drops, fs.resyncs) == (2, 0, 0) || (fs.repeats, fs.drops, fs.resyncs) == (3, 0, 0), "{fs:?}");
        // Bien trop en retard (plus que MXL ne garde) : plafonnée.
        let (_, fs) = run(30.0, 1.0, 0.5, 200, &[]);
        assert!(fs.latency() <= 7, "{fs:?}");
    }

    #[test]
    fn the_writer_absorbs_jitter_and_drops_when_ahead() {
        assert_eq!(place(None, 11, 2, 100), Some(10));
        assert_eq!(place(Some(10), 12, 2, 100), Some(12));
        // Arrivée un peu tôt ou un peu tard : à la suite.
        assert_eq!(place(Some(10), 10, 2, 100), Some(12));
        assert_eq!(place(Some(10), 14, 2, 100), Some(12));
        // Plus d'une image de retard : un trou ; plus d'une d'avance : jetée.
        assert_eq!(place(Some(10), 16, 2, 100), Some(16));
        assert_eq!(place(Some(10), 8, 2, 100), None);
        // L'heure revenue loin en arrière : la suite.
        assert_eq!(place(Some(1000), 8, 2, 100), Some(1002));
    }
}
