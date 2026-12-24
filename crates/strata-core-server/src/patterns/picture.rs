//! Les images des mires, en UYVY 8 bits (BT.709, niveaux légaux) : la mire elle-même (calculée
//! une fois), puis ce qui change à chaque image (identification, timecode, horloge, repère animé).

/// Une couleur Y, Cb, Cr (8 bits, niveaux légaux) d'après R, G, B entre 0 et 1 (BT.709).
pub fn ycc(r: f32, g: f32, b: f32) -> [u8; 3] {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let cb = (b - y) / 1.8556;
    let cr = (r - y) / 1.5748;
    [
        (16.0 + 219.0 * y).round().clamp(1.0, 254.0) as u8,
        (128.0 + 224.0 * cb).round().clamp(1.0, 254.0) as u8,
        (128.0 + 224.0 * cr).round().clamp(1.0, 254.0) as u8,
    ]
}

/// Un gris (0 à 1 : du noir au blanc).
pub fn grey(l: f32) -> [u8; 3] {
    ycc(l, l, l)
}

/// Une image UYVY de `w` × `h` (largeur paire).
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(w: usize, h: usize, c: [u8; 3]) -> Frame {
        let mut f = Frame { w, h, data: vec![0; w * h * 2] };
        f.fill(0, 0, w, h, c);
        f
    }

    pub fn stride(&self) -> usize {
        self.w * 2
    }

    /// Un rectangle plein (bornes rognées ; x arrondi aux paires de pixels).
    pub fn fill(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, [y, cb, cr]: [u8; 3]) {
        let (x0, x1) = (x0.min(self.w) & !1, x1.min(self.w).div_ceil(2) * 2);
        let (y0, y1) = (y0.min(self.h), y1.min(self.h));
        if x0 >= x1 {
            return;
        }
        let quad = [cb, y, cr, y];
        for row in y0..y1 {
            let line = &mut self.data[row * self.w * 2..(row + 1) * self.w * 2];
            for q in line[x0 * 2..x1 * 2].as_chunks_mut::<4>().0 {
                q.copy_from_slice(&quad);
            }
        }
    }

    /// Pose un pixel de couleur `c` couvert à `a` (0 à 1) : la luminance du pixel, la chrominance
    /// de la paire (chaque pixel y compte pour moitié).
    pub fn blend(&mut self, x: usize, y: usize, a: f32, c: [u8; 3]) {
        if x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let at = y * self.w * 2 + (x & !1) * 2;
        let q = &mut self.data[at..at + 4];
        let yi = 1 + (x & 1) * 2;
        q[yi] = (q[yi] as f32 * (1.0 - a) + c[0] as f32 * a).round() as u8;
        let h = a / 2.0;
        q[0] = (q[0] as f32 * (1.0 - h) + c[1] as f32 * h).round() as u8;
        q[2] = (q[2] as f32 * (1.0 - h) + c[2] as f32 * h).round() as u8;
    }

    /// Pose une paire de pixels (`x` pair) de couleur `c`, couverts à `a0` et `a1` : la luminance
    /// pixel par pixel, la chrominance de la paire à leur moyenne (une paire couverte prend toute
    /// la couleur).
    pub fn blend_pair(&mut self, x: usize, y: usize, a0: f32, a1: f32, [cy, cb, cr]: [u8; 3]) {
        let x = x & !1;
        if x + 1 >= self.w || y >= self.h || (a0 <= 0.0 && a1 <= 0.0) {
            return;
        }
        let mix = |v: u8, to: u8, a: f32| (v as f32 + (to as f32 - v as f32) * a.clamp(0.0, 1.0)).round() as u8;
        let at = y * self.w * 2 + x * 2;
        let q = &mut self.data[at..at + 4];
        let a = (a0.clamp(0.0, 1.0) + a1.clamp(0.0, 1.0)) / 2.0;
        q[1] = mix(q[1], cy, a0);
        q[3] = mix(q[3], cy, a1);
        q[0] = mix(q[0], cb, a);
        q[2] = mix(q[2], cr, a);
    }

    /// Couvre le rectangle (`x0`..`x1`, `y0`..`y1`) de `c`, chaque pixel à la couverture que
    /// donne `cov` pour son centre (formes lissées).
    pub fn cover(&mut self, x0: usize, x1: usize, y0: usize, y1: usize, c: [u8; 3], cov: impl Fn(f32, f32) -> f32) {
        let (x1, y1) = (x1.min(self.w), y1.min(self.h));
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in (x0 & !1..x1).step_by(2) {
                let (a0, a1) = (cov(x as f32 + 0.5, py), cov(x as f32 + 1.5, py));
                self.blend_pair(x, y, a0, a1, c);
            }
        }
    }

    /// Un pixel de luminance seule (chrominance neutre), pour les dégradés et la zone plate.
    fn set_luma_pair(&mut self, x: usize, row: usize, y0: u8, y1: u8) {
        let at = row * self.w * 2 + x * 2;
        self.data[at..at + 4].copy_from_slice(&[128, y0, 128, y1]);
    }
}

/// Les mires.
pub const PATTERNS: &[&str] = &["bars75", "bars100", "smpte", "ramp", "checker", "zoneplate", "solid", "black", "syncdial"];

/// La mire de base (sans ce qui change d'une image à l'autre). `color` : la couleur unie (#RRGGBB).
pub fn pattern(name: &str, w: usize, h: usize, color: &str) -> Frame {
    match name {
        "bars100" => bars(w, h, 1.0),
        "smpte" => smpte(w, h),
        "ramp" => ramp(w, h),
        "checker" => checker(w, h),
        "zoneplate" => zoneplate(w, h),
        "solid" => {
            let (r, g, b) = hex(color).unwrap_or((0.5, 0.5, 0.5));
            Frame::new(w, h, ycc(r, g, b))
        }
        "black" => Frame::new(w, h, grey(0.0)),
        "syncdial" => dial("bars75", w, h),
        _ => bars(w, h, 0.75),
    }
}

/// Les fonds du cadran.
pub const DIAL_GROUNDS: &[&str] = &["smpte", "bars75"];

/// Le cadran de synchro sur son fond.
pub fn dial(ground: &str, w: usize, h: usize) -> Frame {
    let mut f = pattern(ground, w, h, "");
    super::dial::Dial::new(w, h).draw_base(&mut f);
    f
}

/// `#RRGGBB` en R, G, B entre 0 et 1.
pub fn hex(s: &str) -> Option<(f32, f32, f32)> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok().map(|x| x as f32 / 255.0);
    Some((v(0)?, v(2)?, v(4)?))
}

/// Huit couleurs des barres : blanc, jaune, cyan, vert, magenta, rouge, bleu (et noir).
const BARS: [(f32, f32, f32); 7] = [(1.0, 1.0, 1.0), (1.0, 1.0, 0.0), (0.0, 1.0, 1.0), (0.0, 1.0, 0.0), (1.0, 0.0, 1.0), (1.0, 0.0, 0.0), (0.0, 0.0, 1.0)];

fn bars(w: usize, h: usize, level: f32) -> Frame {
    let mut f = Frame::new(w, h, grey(0.0));
    for (i, (r, g, b)) in BARS.iter().enumerate() {
        f.fill(w * i / 7, 0, w * (i + 1) / 7, h, ycc(r * level, g * level, b * level));
    }
    f
}

/// La mire SMPTE RP 219 (HD), simplifiée : barres à 75 % entre deux gris à 40 %, une ligne cyan /
/// blanc 100 % / bleu, une ligne jaune / rampe / rouge, puis noir, blanc et les PLUGE (−2 %, 0,
/// +2 %, +4 %).
fn smpte(w: usize, h: usize) -> Frame {
    let mut f = Frame::new(w, h, grey(0.0));
    let side = w / 8;
    let (h1, h2, h3) = (h * 7 / 12, h * 8 / 12, h * 9 / 12);
    let inner = w - 2 * side;
    f.fill(0, 0, side, h1, grey(0.4));
    f.fill(w - side, 0, w, h1, grey(0.4));
    for (i, (r, g, b)) in BARS.iter().enumerate() {
        f.fill(side + inner * i / 7, 0, side + inner * (i + 1) / 7, h1, ycc(r * 0.75, g * 0.75, b * 0.75));
    }
    f.fill(0, h1, side, h2, ycc(0.0, 1.0, 1.0));
    f.fill(side, h1, side + inner / 7, h2, grey(1.0));
    f.fill(side + inner / 7, h1, w - side, h2, grey(0.75));
    f.fill(w - side, h1, w, h2, ycc(0.0, 0.0, 1.0));
    f.fill(0, h2, side, h3, ycc(1.0, 1.0, 0.0));
    f.fill(w - side, h2, w, h3, ycc(1.0, 0.0, 0.0));
    for x in (side..w - side).step_by(2) {
        let l = (x - side) as f32 / inner as f32;
        let y = grey(l)[0];
        for row in h2..h3 {
            f.set_luma_pair(x, row, y, y);
        }
    }
    f.fill(0, h3, side, h, grey(0.15));
    f.fill(w - side, h3, w, h, grey(0.15));
    // En sixièmes de barre : noir 9, blanc 12, noir 5, les PLUGE (−2 %, 0, +2 %, 0, +4 %) 2
    // chacune, noir 6.
    let x = |sixths: usize| side + inner * sixths / 42;
    f.fill(x(9), h3, x(21), h, grey(1.0));
    for (k, pct) in [-2.0f32, 0.0, 2.0, 0.0, 4.0].into_iter().enumerate() {
        let y = (16.0 + 219.0 * pct / 100.0).round() as u8;
        f.fill(x(26 + 2 * k), h3, x(28 + 2 * k), h, [y, 128, 128]);
    }
    f
}

fn ramp(w: usize, h: usize) -> Frame {
    let mut f = Frame::new(w, h, grey(0.0));
    for x in (0..w).step_by(2) {
        let y0 = grey(x as f32 / (w - 1).max(1) as f32)[0];
        let y1 = grey((x + 1) as f32 / (w - 1).max(1) as f32)[0];
        for row in 0..h {
            f.set_luma_pair(x, row, y0, y1);
        }
    }
    f
}

fn checker(w: usize, h: usize) -> Frame {
    let mut f = Frame::new(w, h, grey(0.0));
    let s = (h / 9).max(2);
    for by in 0..h.div_ceil(s) {
        for bx in 0..w.div_ceil(s) {
            if (bx + by) % 2 == 0 {
                f.fill(bx * s, by * s, (bx + 1) * s, (by + 1) * s, grey(1.0));
            }
        }
    }
    f
}

/// Une zone plate circulaire : la fréquence croît du centre (0) au bord de la hauteur (Nyquist).
fn zoneplate(w: usize, h: usize) -> Frame {
    let mut f = Frame::new(w, h, grey(0.5));
    let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.0, h as f32 / 2.0);
    let luma = |x: usize, y: usize| {
        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
        let phase = std::f32::consts::PI * (dx * dx + dy * dy) / (2.0 * r);
        (16.0 + 219.0 * (0.5 + 0.5 * phase.cos())).round() as u8
    };
    for row in 0..h {
        for x in (0..w).step_by(2) {
            let (a, b) = (luma(x, row), luma(x + 1, row));
            f.set_luma_pair(x, row, a, b);
        }
    }
    f
}

/// L'épaisseur d'un trait des mires pour cette hauteur d'image.
pub fn scale(h: usize) -> usize {
    (h / 135).max(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_legal() {
        assert_eq!(grey(0.0), [16, 128, 128]);
        assert_eq!(grey(1.0), [235, 128, 128]);
        // Le jaune à 75 % de la mire EBU (BT.709).
        let y = ycc(0.75, 0.75, 0.0);
        assert!((y[0] as i32 - 168).abs() <= 1, "{y:?}");
    }

    #[test]
    fn patterns_fill_the_frame() {
        for p in PATTERNS {
            let f = pattern(p, 1280, 720, "#336699");
            assert_eq!(f.data.len(), 1280 * 720 * 2, "{p}");
            assert!(f.data.as_chunks::<2>().0.iter().all(|c| c[1] >= 1 && c[1] <= 254), "{p}");
        }
        // Barres : le blanc à gauche, le bleu à droite.
        let b = pattern("bars75", 700, 10, "");
        assert_eq!(b.data[1], ycc(0.75, 0.75, 0.75)[0]);
        assert_eq!(b.data[699 * 2 - 1], ycc(0.0, 0.0, 0.75)[0]);
    }
}
