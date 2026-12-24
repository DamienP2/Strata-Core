//! La mire « cadran de synchro » : sur des barres, un cadran rond gradué en millisecondes. Une
//! aiguille en fait le tour complet en une seconde, dans le sens des aiguilles d'une montre : au 0,
//! en haut, à l'image de l'éclair (le son y bipe sur tous les canaux), à +250 ms à droite, à ±500 ms
//! en bas, à −250 ms à gauche. À l'éclair, le disque du centre et le repère au-dessus du 0
//! s'allument en blanc (l'analyseur regarde le disque). À l'œil, on lit sur le cadran où est
//! l'aiguille quand on entend le bip : l'écart image/son (à droite : son en retard). L'analyseur
//! mesure l'écart canal par canal (le bip part au même instant sur tous).
//!
//! Le cadran est calculé une fois (`Dial::new`, dessiné dans la mire de base) ; à chaque image ne
//! changent que l'arc balayé, l'aiguille, le disque et le repère. Tout est lissé (couverture de
//! chaque pixel).

use super::picture::{grey, ycc, Frame};
use super::text::{self, Face};

// Les rayons, en part de la hauteur de l'image.
/// Le fond du cadran.
const R_FACE: f32 = 0.36;
/// Le bord intérieur de la lunette.
const R_BEZEL: f32 = 0.352;
/// L'arc balayé.
const R_TRACK: (f32, f32) = (0.331, 0.343);
/// Les graduations : le bord extérieur, puis le pied des petites, moyennes et grandes.
const R_TICK: f32 = 0.3175;
const R_MINOR: f32 = 0.302;
const R_MID: f32 = 0.294;
const R_MAJOR: f32 = 0.282;
/// Les chiffres.
const R_NUM: f32 = 0.23;
/// Le disque du centre (l'éclair).
const R_DISC: f32 = 0.13;
/// L'aiguille (hors du disque : le centre reste à l'analyseur).
const R_HAND: (f32, f32) = (0.142, 0.326);
/// La traînée derrière l'aiguille (degrés : 45 ms), qui lisse son mouvement à l'œil ; le bord
/// avant reste net, c'est lui qu'on lit.
const TRAIL: f32 = 16.0;
/// Le repère de l'éclair, au-dessus du 0 : sa distance au centre, son rayon.
const R_MARK: (f32, f32) = (0.385, 0.014);

fn zero() -> [u8; 3] {
    ycc(1.0, 0.85, 0.0)
}

fn sweep() -> [u8; 3] {
    ycc(0.95, 0.28, 0.1)
}

pub struct Dial {
    cx: f32,
    cy: f32,
    h: f32,
    /// Les paires de pixels de l'arc balayé : x (pair), y, et pour chaque pixel son angle (degrés,
    /// 0 en haut, sens horaire) et sa couverture.
    track: Vec<(u32, u32, [f32; 2], [f32; 2])>,
    /// Celles du disque du centre et du repère de l'éclair : x (pair), y, couvertures.
    disc: Vec<(u32, u32, [f32; 2])>,
}

/// L'angle (degrés, 0 en haut, de 0 à 360 dans le sens horaire) d'un point vu du centre.
fn angle(dx: f32, dy: f32) -> f32 {
    let a = dx.atan2(-dy).to_degrees();
    if a < 0.0 {
        a + 360.0
    } else {
        a
    }
}

/// La couverture d'un pixel à `r` du centre par l'anneau de `r0` à `r1` (bords lissés).
fn ring(r: f32, r0: f32, r1: f32) -> f32 {
    ((r - r0 + 0.5).clamp(0.0, 1.0)) * ((r1 - r + 0.5).clamp(0.0, 1.0))
}

/// L'angle de l'aiguille (degrés, sens horaire depuis le haut) pour `rel_ms` (−500 à +500, 0 à
/// l'éclair) : un tour complet par seconde.
pub fn hand_angle(rel_ms: f32) -> f32 {
    let a = rel_ms.clamp(-500.0, 500.0) / 500.0 * 180.0;
    if a < 0.0 {
        a + 360.0
    } else {
        a
    }
}

/// Un trait lissé de `a` à `b`, épais de `w0` en `a` et de `w1` en `b` (bouts arrondis).
fn segment(f: &mut Frame, a: (f32, f32), b: (f32, f32), w0: f32, w1: f32, c: [u8; 3]) {
    let pad = w0.max(w1) / 2.0 + 1.5;
    let x0 = (a.0.min(b.0) - pad).floor().max(0.0) as usize;
    let x1 = (a.0.max(b.0) + pad).ceil().max(0.0) as usize;
    let y0 = (a.1.min(b.1) - pad).floor().max(0.0) as usize;
    let y1 = (a.1.max(b.1) + pad).ceil().max(0.0) as usize;
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    f.cover(x0, x1, y0, y1, c, |px, py| {
        let t = (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0);
        let (qx, qy) = (a.0 + t * dx - px, a.1 + t * dy - py);
        let half = (w0 + (w1 - w0) * t) / 2.0;
        (half - (qx * qx + qy * qy).sqrt() + 0.5).clamp(0.0, 1.0)
    });
}

/// Un texte centré en (`x`, `y`).
fn label(f: &mut Frame, x: f32, y: f32, face: Face, px: u32, s: &str, c: [u8; 3]) {
    let (tw, th) = text::measure(face, px, s);
    let left = (x - tw as f32 / 2.0).max(0.0) as usize;
    // Le haut de la ligne : les chiffres et capitales tiennent au-dessus de la ligne de base.
    let top = (y - th as f32 * 0.42).max(0.0) as usize;
    text::draw(f, left, top, face, px, s, c);
}

impl Dial {
    pub fn new(w: usize, h: usize) -> Dial {
        let (cx, cy, hf) = (w as f32 / 2.0, h as f32 / 2.0, h as f32);
        let mut d = Dial { cx, cy, h: hf, track: Vec::new(), disc: Vec::new() };
        let (t0, t1) = (R_TRACK.0 * hf, R_TRACK.1 * hf);
        let rd = R_DISC * hf;
        let (mx, my, mr) = (cx, cy - R_MARK.0 * hf, (R_MARK.1 * hf).max(2.0));
        let reach = (R_MARK.0 + R_MARK.1) * hf + 2.0;
        let (x0, x1) = ((cx - reach).max(0.0) as usize & !1, ((cx + reach) as usize + 2).min(w) & !1);
        let (y0, y1) = ((cy - reach).max(0.0) as usize, ((cy + reach) as usize + 1).min(h));
        for y in y0..y1 {
            for x in (x0..x1).step_by(2) {
                let (mut ang, mut tr, mut dc) = ([0f32; 2], [0f32; 2], [0f32; 2]);
                for i in 0..2 {
                    let (dx, dy) = (x as f32 + i as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let r = (dx * dx + dy * dy).sqrt();
                    ang[i] = angle(dx, dy);
                    tr[i] = ring(r, t0, t1);
                    let (ex, ey) = (x as f32 + i as f32 + 0.5 - mx, y as f32 + 0.5 - my);
                    let mark = (mr - (ex * ex + ey * ey).sqrt() + 0.5).clamp(0.0, 1.0);
                    dc[i] = (rd - r + 0.5).clamp(0.0, 1.0).max(mark);
                }
                if tr[0] + tr[1] > 0.0 {
                    d.track.push((x as u32, y as u32, ang, tr));
                }
                if dc[0] + dc[1] > 0.0 {
                    d.disc.push((x as u32, y as u32, dc));
                }
            }
        }
        d
    }

    /// Le point du cadran à l'angle `a` (degrés, sens horaire depuis le haut), à `r` (part de la hauteur).
    fn at(&self, a: f32, r: f32) -> (f32, f32) {
        let (s, c) = a.to_radians().sin_cos();
        (self.cx + r * self.h * s, self.cy - r * self.h * c)
    }

    /// Le cadran fixe dans la mire de base : le fond, la lunette, l'arc éteint, les graduations
    /// (toutes les 10 ms, moyennes toutes les 50, grandes et chiffrées toutes les 100), le disque
    /// et le repère éteints, les deux sens.
    pub fn draw_base(&self, f: &mut Frame) {
        let hf = self.h;
        let reach = R_FACE * hf + 2.0;
        let (x0, x1) = ((self.cx - reach).max(0.0) as usize, (self.cx + reach) as usize + 2);
        let (y0, y1) = ((self.cy - reach).max(0.0) as usize, (self.cy + reach) as usize + 1);
        let (cx, cy) = (self.cx, self.cy);
        let r = |x: f32, y: f32| ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
        f.cover(x0, x1, y0, y1, grey(0.07), |x, y| (R_FACE * hf - r(x, y) + 0.5).clamp(0.0, 1.0));
        f.cover(x0, x1, y0, y1, grey(0.3), |x, y| ring(r(x, y), R_BEZEL * hf, R_FACE * hf));
        f.cover(x0, x1, y0, y1, grey(0.17), |x, y| ring(r(x, y), R_TRACK.0 * hf, R_TRACK.1 * hf));
        // Les graduations.
        let unit = (hf / 1000.0).max(0.5);
        for i in 0..100 {
            let a = i as f32 * 3.6;
            let (foot, width, c) = if i == 0 {
                (R_MAJOR - 0.012, 6.5 * unit, zero())
            } else if i % 10 == 0 {
                (R_MAJOR, 5.5 * unit, grey(1.0))
            } else if i % 5 == 0 {
                (R_MID, 3.5 * unit, grey(0.85))
            } else {
                (R_MINOR, 2.2 * unit, grey(0.6))
            };
            segment(f, self.at(a, foot), self.at(a, R_TICK), width.max(1.0), width.max(1.0), c);
        }
        // Les chiffres : + à droite (son en retard), − à gauche (son en avance).
        let px = ((0.028 * hf) as u32).max(10);
        for k in 0..10 {
            let ms = if k <= 5 { k * 100 } else { (k - 10) * 100 };
            let s = match ms {
                0 => "0".to_string(),
                500 => "±500".to_string(),
                m if m > 0 => format!("+{m}"),
                m => format!("−{}", -m),
            };
            let (x, y) = self.at(k as f32 * 36.0, R_NUM);
            label(f, x, y, Face::Mono, px, &s, if ms == 0 { zero() } else { grey(0.92) });
        }
        // Les deux sens, de part et d'autre du disque ; l'unité en bas.
        let wp = ((0.022 * hf) as u32).max(9);
        let line = wp as f32 * 1.15;
        for (side, word) in [(-1.0, "AVANCE"), (1.0, "RETARD")] {
            let x = self.cx + side * 0.2 * hf;
            label(f, x, self.cy - line / 2.0, Face::Sans, wp, "SON EN", grey(0.55));
            label(f, x, self.cy + line / 2.0, Face::Sans, wp, word, grey(0.85));
        }
        label(f, self.cx, self.cy + 0.17 * hf, Face::Mono, wp, "ms", grey(0.55));
        // Le disque et le repère, éteints.
        for &(x, y, [a0, a1]) in &self.disc {
            f.blend_pair(x as usize, y as usize, a0, a1, grey(0.13));
        }
    }

    /// La traînée : le secteur que l'aiguille vient de balayer, qui s'éteint derrière elle.
    fn trail(&self, f: &mut Frame, cur: f32) {
        let corners = [0.0, 0.5, 1.0].into_iter().flat_map(|k| [R_HAND.0, R_HAND.1].map(|r| self.at(cur - k * TRAIL, r)));
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, 0f32, 0f32);
        for (x, y) in corners {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let (cx, cy) = (self.cx, self.cy);
        let (r0, r1) = (R_HAND.0 * self.h, R_HAND.1 * self.h);
        let at = |v: f32, d: f32| (v + d).max(0.0) as usize;
        f.cover(at(x0, -4.0), at(x1, 5.0), at(y0, -4.0), at(y1, 5.0), grey(1.0), |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let on = ring((dx * dx + dy * dy).sqrt(), r0, r1);
            let back = (cur - angle(dx, dy)).rem_euclid(360.0);
            if on <= 0.0 || back >= TRAIL {
                return 0.0;
            }
            let k = 1.0 - back / TRAIL;
            on * 0.5 * k * k
        });
    }

    /// Ce qui change : `rel_ms` l'instant dans la seconde (−500 à +500 ms, 0 à l'éclair) ; `flash`
    /// allume le disque du centre et le repère.
    pub fn paint(&self, f: &mut Frame, rel_ms: f32, flash: bool) {
        let cur = hand_angle(rel_ms);
        // L'arc balayé depuis l'éclair, du 0 jusqu'à l'aiguille (bord avant lissé).
        let per_degree = (R_TRACK.0 + R_TRACK.1) / 2.0 * self.h * std::f32::consts::PI / 180.0;
        let c = sweep();
        let edge = |a: f32| ((cur - a) * per_degree + 0.5).clamp(0.0, 1.0);
        for &(x, y, [a0, a1], [c0, c1]) in &self.track {
            if a0.min(a1) <= cur + 1.0 {
                f.blend_pair(x as usize, y as usize, c0 * edge(a0), c1 * edge(a1), c);
            }
        }
        self.trail(f, cur);
        // L'aiguille : un trait net qui s'affine vers la pointe.
        let unit = (self.h / 1000.0).max(0.5);
        let white = grey(1.0);
        segment(f, self.at(cur, R_HAND.0), self.at(cur, R_HAND.1), (8.0 * unit).max(2.0), (2.5 * unit).max(1.0), white);
        if flash {
            for &(x, y, [a0, a1]) in &self.disc {
                f.blend_pair(x as usize, y as usize, a0, a1, white);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::picture;
    use super::*;

    fn luma(f: &Frame, x: usize, y: usize) -> u8 {
        f.data[y * f.w * 2 + x * 2 + 1]
    }

    #[test]
    fn the_dial_flashes_where_the_analyser_looks() {
        for (w, h) in [(1280, 720), (1920, 1080), (720, 576)] {
            let mut f = picture::pattern("syncdial", w, h, "#000000");
            let d = Dial::new(w, h);
            d.paint(&mut f, 0.0, true);
            // Le centre et ses voisins (les points que regarde l'analyseur) sont blancs.
            for (x, y) in [(w / 2, h / 2), (w / 2 - w / 24, h / 2 - h / 20), (w / 2 + w / 24, h / 2 + h / 20)] {
                assert_eq!(luma(&f, x, y), 235, "{w}×{h} {x},{y}");
            }
            // Le repère au-dessus du 0 aussi.
            assert_eq!(luma(&f, w / 2, h / 2 - (R_MARK.0 * h as f32) as usize), 235);
            // Hors éclair, le centre et le repère sont sombres.
            let mut g = picture::pattern("syncdial", w, h, "#000000");
            d.paint(&mut g, -400.0, false);
            assert!(luma(&g, w / 2, h / 2) < 60);
            assert!(luma(&g, w / 2 - w / 24, h / 2 - h / 20) < 60);
            assert!(luma(&g, w / 2, h / 2 - (R_MARK.0 * h as f32) as usize) < 80);
        }
    }

    #[test]
    fn the_hand_goes_all_the_way_round() {
        // Un tour complet par seconde, sans saut : +500 et −500 ms tombent au même endroit (en bas).
        assert_eq!(hand_angle(0.0), 0.0);
        assert_eq!(hand_angle(250.0), 90.0);
        assert_eq!(hand_angle(500.0), 180.0);
        assert_eq!(hand_angle(-500.0), 180.0);
        assert_eq!(hand_angle(-250.0), 270.0);
        let (w, h) = (1280, 720);
        let d = Dial::new(w, h);
        // L'aiguille à droite (+250 ms), en bas (±500), à gauche (−250), en haut (0) : blanche là.
        for ms in [250.0, 500.0, -500.0, -250.0, 0.0, 120.0, -380.0] {
            let mut f = picture::pattern("syncdial", w, h, "#000000");
            let (x, y) = d.at(hand_angle(ms), 0.2);
            d.paint(&mut f, ms, false);
            assert!(luma(&f, x as usize, y as usize) > 220, "{ms} ms: {}", luma(&f, x as usize, y as usize));
        }
        // L'arc balayé : à −100 ms (324°), tout le tour jusqu'à l'aiguille est allumé, à gauche
        // compris ; pas après elle.
        let mut f = picture::pattern("syncdial", w, h, "#000000");
        let lit = |f: &Frame, a: f32| {
            let (x, y) = d.at(a, 0.337);
            luma(f, x as usize, y as usize)
        };
        let (left, right, after) = (lit(&f, 270.0), lit(&f, 90.0), lit(&f, 340.0));
        d.paint(&mut f, -100.0, false);
        assert_ne!(lit(&f, 270.0), left, "à gauche");
        assert_ne!(lit(&f, 90.0), right, "à droite");
        assert_eq!(lit(&f, 340.0), after, "après l'aiguille");
    }

    #[test]
    fn the_dial_is_smooth() {
        // Lissé : des gris intermédiaires sur les bords ; des niveaux légaux partout.
        let (w, h) = (1920, 1080);
        let mut f = picture::pattern("syncdial", w, h, "#000000");
        Dial::new(w, h).paint(&mut f, 120.0, false);
        let lumas: std::collections::HashSet<u8> = f.data.as_chunks::<2>().0.iter().map(|c| c[1]).collect();
        assert!(lumas.len() > 100, "{}", lumas.len());
        assert!(f.data.as_chunks::<4>().0.iter().all(|q| q.iter().all(|v| (1..=254).contains(v))));
    }
}
