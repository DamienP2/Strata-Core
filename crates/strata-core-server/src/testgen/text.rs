//! Le texte des mires, avec de vraies polices lissées : Inter (identification, légendes) et
//! JetBrains Mono (timecode, heure, chiffres : à chasse fixe, les chiffres ne bougent pas).
//! Polices sous licence SIL OFL 1.1 (assets/fonts/OFL.txt), embarquées dans le Core.
//!
//! Le texte est posé en blanc, sur un pavé sombre semi-transparent aux coins arrondis, dans
//! l'image UYVY : la luminance pixel par pixel, la chrominance par paire de pixels.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::{cell::RefCell, collections::HashMap, sync::OnceLock};

use super::picture::Frame;

static SANS_BYTES: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.otf");
static MONO_BYTES: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf");

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Face {
    /// Inter SemiBold.
    Sans,
    /// JetBrains Mono Bold.
    Mono,
}

fn font(face: Face) -> &'static FontRef<'static> {
    static SANS: OnceLock<FontRef<'static>> = OnceLock::new();
    static MONO: OnceLock<FontRef<'static>> = OnceLock::new();
    match face {
        Face::Sans => SANS.get_or_init(|| FontRef::try_from_slice(SANS_BYTES).expect("Inter")),
        Face::Mono => MONO.get_or_init(|| FontRef::try_from_slice(MONO_BYTES).expect("JetBrains Mono")),
    }
}

/// Une lettre rendue : sa couverture (0 à 255), sa place par rapport à la ligne de base.
struct Glyph {
    w: usize,
    h: usize,
    left: i32,
    top: i32,
    cov: Vec<u8>,
}

thread_local! {
    static CACHE: RefCell<HashMap<(Face, u32, char), Option<Glyph>>> = RefCell::new(HashMap::new());
}

fn with_glyph<R>(face: Face, px: u32, c: char, f: impl FnOnce(Option<&Glyph>) -> R) -> R {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 4096 {
            cache.clear();
        }
        let g = cache.entry((face, px, c)).or_insert_with(|| {
            let fnt = font(face);
            let glyph = fnt.glyph_id(c).with_scale_and_position(PxScale::from(px as f32), ab_glyph::point(0.0, 0.0));
            let og = fnt.outline_glyph(glyph)?;
            let b = og.px_bounds();
            let (w, h) = (b.width().ceil() as usize + 1, b.height().ceil() as usize + 1);
            let mut cov = vec![0u8; w * h];
            og.draw(|x, y, v| {
                let (x, y) = (x as usize, y as usize);
                if x < w && y < h {
                    cov[y * w + x] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            });
            Some(Glyph { w, h, left: b.min.x.floor() as i32, top: b.min.y.floor() as i32, cov })
        });
        f(g.as_ref())
    })
}

/// La largeur d'un texte et la hauteur de la ligne (montante + descendante), en pixels.
pub fn measure(face: Face, px: u32, text: &str) -> (usize, usize) {
    let fnt = font(face);
    let sf = fnt.as_scaled(PxScale::from(px as f32));
    let mut w = 0.0f32;
    let mut prev = None;
    for c in text.chars() {
        let id = fnt.glyph_id(c);
        if let Some(p) = prev {
            w += sf.kern(p, id);
        }
        w += sf.h_advance(id);
        prev = Some(id);
    }
    (w.ceil() as usize, (sf.ascent() - sf.descent()).ceil() as usize)
}

/// Assombrit un rectangle (les coins arrondis de `r` pixels) : `alpha` 0 (rien) à 1 (noir).
pub fn shade(f: &mut Frame, x0: usize, y0: usize, x1: usize, y1: usize, r: usize, alpha: f32) {
    let (x0, x1) = (x0.min(f.w) & !1, x1.min(f.w).div_ceil(2) * 2);
    let (y0, y1) = (y0.min(f.h), y1.min(f.h));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let keep = 1.0 - alpha.clamp(0.0, 1.0);
    let inside = |x: usize, y: usize| {
        let cx = if x < x0 + r {
            x0 + r
        } else if x >= x1 - r {
            x1 - r - 1
        } else {
            return true;
        };
        let cy = if y < y0 + r {
            y0 + r
        } else if y >= y1 - r {
            y1 - r - 1
        } else {
            return true;
        };
        let (dx, dy) = (x as f32 - cx as f32, y as f32 - cy as f32);
        dx * dx + dy * dy <= (r * r) as f32
    };
    for y in y0..y1 {
        let line = &mut f.data[y * f.w * 2..(y + 1) * f.w * 2];
        for x in (x0..x1).step_by(2) {
            if !inside(x, y) && !inside(x + 1, y) {
                continue;
            }
            let q = &mut line[x * 2..x * 2 + 4];
            q[0] = (128.0 + (q[0] as f32 - 128.0) * keep).round() as u8;
            q[2] = (128.0 + (q[2] as f32 - 128.0) * keep).round() as u8;
            q[1] = (16.0 + (q[1] as f32 - 16.0) * keep).round() as u8;
            q[3] = (16.0 + (q[3] as f32 - 16.0) * keep).round() as u8;
        }
    }
}

/// Pose un pixel de couleur `c` couvert à `a` (0 à 1).
fn blend(f: &mut Frame, x: usize, y: usize, a: f32, c: [u8; 3]) {
    if x >= f.w || y >= f.h || a <= 0.0 {
        return;
    }
    let at = y * f.w * 2 + (x & !1) * 2;
    let q = &mut f.data[at..at + 4];
    let yi = 1 + (x & 1) * 2;
    q[yi] = (q[yi] as f32 * (1.0 - a) + c[0] as f32 * a).round() as u8;
    // La chrominance est partagée par la paire : chaque pixel y compte pour moitié.
    let h = a / 2.0;
    q[0] = (q[0] as f32 * (1.0 - h) + c[1] as f32 * h).round() as u8;
    q[2] = (q[2] as f32 * (1.0 - h) + c[2] as f32 * h).round() as u8;
}

/// Écrit `text` en `c`, le haut de la ligne en `y`, à partir de `x`. Rend la largeur écrite.
pub fn draw(f: &mut Frame, x: usize, y: usize, face: Face, px: u32, text: &str, c: [u8; 3]) -> usize {
    let fnt = font(face);
    let sf = fnt.as_scaled(PxScale::from(px as f32));
    let base = y as f32 + sf.ascent();
    let mut pen = x as f32;
    let mut prev = None;
    for ch in text.chars() {
        let id = fnt.glyph_id(ch);
        if let Some(p) = prev {
            pen += sf.kern(p, id);
        }
        let ox = pen.round() as i32;
        let oy = base.round() as i32;
        with_glyph(face, px, ch, |g| {
            if let Some(g) = g {
                for gy in 0..g.h {
                    for gx in 0..g.w {
                        let v = g.cov[gy * g.w + gx];
                        if v == 0 {
                            continue;
                        }
                        let (px_, py_) = (ox + g.left + gx as i32, oy + g.top + gy as i32);
                        if px_ >= 0 && py_ >= 0 {
                            blend(f, px_ as usize, py_ as usize, v as f32 / 255.0, c);
                        }
                    }
                }
            }
        });
        pen += sf.h_advance(id);
        prev = Some(id);
    }
    (pen - x as f32).ceil() as usize
}

/// Un texte sur un pavé sombre (coins arrondis), le coin haut gauche du texte en (x, y).
/// Rend le rectangle du pavé.
pub fn plate(f: &mut Frame, x: usize, y: usize, face: Face, px: u32, text: &str, c: [u8; 3]) -> (usize, usize, usize, usize) {
    let (tw, th) = measure(face, px, text);
    let pad = (px as usize / 3).max(2);
    let (x0, y0) = (x.saturating_sub(pad), y.saturating_sub(pad / 2));
    let (x1, y1) = (x + tw + pad, y + th + pad / 2);
    shade(f, x0, y0, x1, y1, pad / 2, 0.72);
    draw(f, x, y, face, px, text, c);
    (x0, y0, x1, y1)
}

/// Un texte sur un pavé, centré horizontalement en `cx`.
pub fn plate_centred(f: &mut Frame, cx: usize, y: usize, face: Face, px: u32, text: &str, c: [u8; 3]) {
    let (tw, _) = measure(face, px, text);
    plate(f, cx.saturating_sub(tw / 2), y, face, px, text, c);
}

#[cfg(test)]
mod tests {
    use super::super::picture::grey;
    use super::*;

    #[test]
    fn text_is_smooth_and_measured() {
        let mut f = Frame::new(640, 120, grey(0.5));
        let (w, h) = measure(Face::Sans, 40, "MIRE · 1080i50");
        assert!(w > 200 && w < 400 && (38..60).contains(&h), "{w}×{h}");
        plate(&mut f, 20, 20, Face::Sans, 40, "MIRE · 1080i50", grey(1.0));
        let lumas: std::collections::HashSet<u8> = f.data.as_chunks::<2>().0.iter().map(|c| c[1]).collect();
        // Du blanc, du pavé sombre, et des gris intermédiaires (le lissage).
        assert!(lumas.contains(&235), "{lumas:?}");
        assert!(lumas.iter().any(|l| *l > 40 && *l < 120), "{lumas:?}");
        assert!(lumas.len() > 20, "{}", lumas.len());
        // La police mono : tous les chiffres ont la même largeur.
        let d: Vec<usize> = "0123456789".chars().map(|c| measure(Face::Mono, 30, &c.to_string()).0).collect();
        assert!(d.iter().all(|x| *x == d[0]), "{d:?}");
        // La chrominance reste légale.
        assert!(f.data.as_chunks::<2>().0.iter().all(|c| c[0] >= 1 && c[1] >= 1 && c[1] <= 254));
    }
}
