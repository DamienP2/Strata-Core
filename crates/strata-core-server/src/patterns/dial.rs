//! La mire « cadran de synchro » : sur des barres, un cadran gradué de −500 ms (son en avance, à
//! gauche) à +500 ms (son en retard, à droite). Une aiguille le parcourt en une seconde ; elle passe
//! au 0, en haut, à l'image où le son bipe, et le disque du centre s'allume alors en blanc (c'est
//! lui que l'analyseur cherche). À l'œil, on lit sur le cadran où l'aiguille est quand on entend le
//! bip : l'écart image/son.
//!
//! Le cadran est calculé une fois (`Dial::new`, dessiné dans la mire de base) ; à chaque image ne
//! changent que la part balayée, l'aiguille et le disque du centre (des listes de pixels prêtes).

use super::picture::{grey, ycc, Frame};
use super::text;

/// L'arc du cadran, en degrés de part et d'autre du haut (±500 ms).
const SPAN: f32 = 135.0;

pub struct Dial {
    cx: f32,
    cy: f32,
    /// Les paires de pixels (décalage dans l'image) de la bande balayée et leur angle.
    band: Vec<(usize, f32)>,
    /// Celles de la bande graduée.
    ticks: Vec<(usize, f32)>,
    /// Celles du disque du centre.
    disc: Vec<usize>,
}

/// L'angle (degrés, 0 en haut, positif vers la droite) d'un point vu du centre.
fn angle(dx: f32, dy: f32) -> f32 {
    dx.atan2(-dy).to_degrees()
}

impl Dial {
    pub fn new(w: usize, h: usize) -> Dial {
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let hf = h as f32;
        let (r_out, r_mid, r_in, r_disc) = (0.36 * hf, 0.29 * hf, 0.24 * hf, 0.17 * hf);
        let mut d = Dial { cx, cy, band: Vec::new(), ticks: Vec::new(), disc: Vec::new() };
        let (x0, x1) = (((cx - r_out) as usize).saturating_sub(2) & !1, ((cx + r_out) as usize + 2).min(w));
        let (y0, y1) = (((cy - r_out) as usize).saturating_sub(2), ((cy + r_out) as usize + 2).min(h));
        for y in y0..y1 {
            for x in (x0..x1).step_by(2) {
                // Le centre de la paire de pixels.
                let (dx, dy) = (x as f32 + 1.0 - cx, y as f32 + 0.5 - cy);
                let r = (dx * dx + dy * dy).sqrt();
                let a = angle(dx, dy);
                let at = y * w * 2 + x * 2;
                if r < r_disc {
                    d.disc.push(at);
                } else if (r_in..r_mid).contains(&r) && a.abs() <= SPAN {
                    d.band.push((at, a));
                } else if (r_mid..r_out).contains(&r) && a.abs() <= SPAN {
                    d.ticks.push((at, a));
                }
            }
        }
        d
    }

    fn put(f: &mut Frame, at: usize, [y, cb, cr]: [u8; 3]) {
        f.data[at..at + 4].copy_from_slice(&[cb, y, cr, y]);
    }

    /// Le cadran fixe dans la mire de base : la bande sombre, les graduations, le disque, les mots.
    pub fn draw_base(&self, f: &mut Frame) {
        let dark = grey(0.06);
        for &(at, _) in &self.band {
            Self::put(f, at, grey(0.16));
        }
        for &(at, a) in &self.ticks {
            // Une graduation toutes les 20 ms, plus longue toutes les 100 ms ; le 0 en jaune.
            let ms = a / SPAN * 500.0;
            let near = |step: f32, half: f32| ((ms / step).round() * step - ms).abs() * SPAN / 500.0 <= half;
            let c = if ms.abs() * SPAN / 500.0 <= 0.9 {
                ycc(1.0, 0.85, 0.0)
            } else if near(100.0, 0.55) {
                grey(1.0)
            } else if near(20.0, 0.3) {
                grey(0.7)
            } else {
                dark
            };
            Self::put(f, at, c);
        }
        for &at in &self.disc {
            Self::put(f, at, grey(0.12));
        }
        let h = f.h;
        let (cx, cy) = (self.cx as usize, self.cy as usize);
        let px = (h / 30).max(10) as u32;
        let r = (0.36 * h as f32) as usize;
        let white = grey(1.0);
        text::plate_centred(f, cx, cy.saturating_sub(r + px as usize * 2), text::Face::Mono, px, "0", ycc(1.0, 0.85, 0.0));
        let low = cy + (r as f32 * 0.78) as usize;
        let side = (r as f32 * 0.95) as usize;
        text::plate_centred(f, cx.saturating_sub(side), low, text::Face::Sans, px, "SON EN AVANCE", white);
        text::plate_centred(f, cx + side, low, text::Face::Sans, px, "SON EN RETARD", white);
        text::plate_centred(f, cx.saturating_sub(side), low + px as usize * 2, text::Face::Mono, px, "−500 ms", white);
        text::plate_centred(f, cx + side, low + px as usize * 2, text::Face::Mono, px, "+500 ms", white);
    }

    /// Ce qui change : `rel` l'instant dans la seconde (−500 à +500 ms, 0 à l'éclair) ; `flash`
    /// allume le disque du centre.
    pub fn paint(&self, f: &mut Frame, rel_ms: f32, flash: bool) {
        let cur = rel_ms.clamp(-500.0, 500.0) / 500.0 * SPAN;
        // La part balayée depuis le début de la seconde (à gauche) : rouge.
        let red = ycc(0.85, 0.08, 0.08);
        for &(at, a) in &self.band {
            if a <= cur {
                Self::put(f, at, red);
            }
        }
        // L'aiguille, sur toute la hauteur du cadran.
        let needle = grey(1.0);
        for &(at, a) in self.band.iter().chain(self.ticks.iter()) {
            if (a - cur).abs() <= 0.7 {
                Self::put(f, at, needle);
            }
        }
        if flash {
            for &at in &self.disc {
                Self::put(f, at, grey(1.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::picture;
    use super::*;

    #[test]
    fn the_dial_flashes_where_the_analyser_looks() {
        let (w, h) = (1280, 720);
        let mut f = picture::pattern("syncdial", w, h, "#000000");
        let d = Dial::new(w, h);
        d.paint(&mut f, 0.0, true);
        // Le centre et ses voisins (les points que regarde l'analyseur) sont blancs.
        let luma = |x: usize, y: usize| f.data[y * w * 2 + x * 2 + 1];
        for (x, y) in [(w / 2, h / 2), (w / 2 - w / 24, h / 2 - h / 20), (w / 2 + w / 24, h / 2 + h / 20)] {
            assert_eq!(luma(x, y), 235, "{x},{y}");
        }
        // Hors éclair, le centre est sombre et l'aiguille est à gauche à −400 ms.
        let mut g = picture::pattern("syncdial", w, h, "#000000");
        d.paint(&mut g, -400.0, false);
        assert!(g.data[(h / 2) * w * 2 + (w / 2) * 2 + 1] < 60);
    }
}
