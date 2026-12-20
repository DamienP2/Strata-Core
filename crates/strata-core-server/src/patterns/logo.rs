//! Les images incrustées dans les mires (un logo) : envoyées en PNG (la page convertit en PNG ce
//! qu'on lui donne : JPG, SVG, WebP…), gardées dans le dossier des données sous le nom de leur
//! empreinte (`patterns-images/<empreinte>.png` : la même image n'est gardée qu'une fois, même
//! servie à plusieurs mires). Celles qu'aucune mire n'emploie plus sont effacées au bout d'un jour.
//!
//! À l'antenne, l'image est mise à sa taille une fois (`Sprite`), en Y, Cb, Cr et transparence,
//! puis posée sur chaque image. En mouvement (`Mover`), elle file droit et rebondit sur les bords,
//! un peu au hasard à chaque rebond.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use super::picture::{ycc, Frame};

/// Un fichier de 8 Mo au plus.
pub const MAX_BYTES: usize = 8 << 20;
/// 4096 pixels de côté au plus.
const MAX_SIDE: u32 = 4096;

/// Le dossier des images des mires.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("patterns-images")
}

/// Un nom d'image valable : l'empreinte (32 chiffres hexadécimaux) et `.png`.
pub fn valid_name(name: &str) -> bool {
    name.len() == 36 && name.ends_with(".png") && name[..32].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Une image décodée, en RVBA 8 bits.
pub struct Rgba {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// Décode un PNG (toutes ses formes : gris, palette, 16 bits… ramenées en RVBA 8 bits).
pub fn decode(bytes: &[u8]) -> Result<Rgba, String> {
    let mut dec = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: 128 << 20 });
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().map_err(|e| format!("not a PNG image: {e}"))?;
    let (w, h) = (r.info().width, r.info().height);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("the image is {w}×{h}: {MAX_SIDE} pixels a side at most"));
    }
    let mut buf = vec![0u8; r.output_buffer_size().ok_or("image too large")?];
    let out = r.next_frame(&mut buf).map_err(|e| format!("not a PNG image: {e}"))?;
    let (w, h) = (out.width as usize, out.height as usize);
    let n = w * h;
    let src = &buf[..out.buffer_size()];
    let px: Vec<u8> = match out.color_type {
        png::ColorType::Rgba => src.to_vec(),
        png::ColorType::Rgb => src.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => src.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => src.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("unsupported PNG".into()),
    };
    if px.len() != n * 4 {
        return Err("unsupported PNG".into());
    }
    Ok(Rgba { w, h, px })
}

/// Garde une image envoyée : vérifiée, nommée par son empreinte. Rend son nom, sa largeur et sa hauteur.
pub fn store(data_dir: &Path, bytes: &[u8]) -> Result<(String, usize, usize), String> {
    if bytes.len() > MAX_BYTES {
        return Err("the image is larger than 8 MB".into());
    }
    let img = decode(bytes)?;
    let sum = ring::digest::digest(&ring::digest::SHA256, bytes);
    let name = format!("{}.png", sum.as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect::<String>());
    let d = dir(data_dir);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let path = d.join(&name);
    if !path.exists() {
        let tmp = d.join(format!(".{name}.part"));
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    }
    Ok((name, img.w, img.h))
}

/// Efface les images qu'aucune mire n'emploie, envoyées il y a plus d'un jour (une image envoyée
/// mais pas encore enregistrée reste le temps qu'on enregistre).
pub fn sweep(data_dir: &Path, used: &[String]) {
    let Ok(list) = std::fs::read_dir(dir(data_dir)) else { return };
    for e in list.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 86_400);
        if valid_name(&name) && old && !used.contains(&name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Une image du dossier, décodée une fois (gardée en mémoire tant qu'on la sert).
pub fn load(data_dir: &Path, name: &str) -> Option<Arc<Rgba>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Rgba>>>> = OnceLock::new();
    if !valid_name(name) {
        return None;
    }
    let path = dir(data_dir).join(name);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(img) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&path) {
        return Some(img.clone());
    }
    let img = Arc::new(decode(&std::fs::read(&path).ok()?).ok()?);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() >= 32 {
        c.clear();
    }
    c.insert(path, img.clone());
    Some(img)
}

/// Une image mise à sa taille : par pixel Y, Cb, Cr, transparence.
pub struct Sprite {
    pub w: usize,
    pub h: usize,
    px: Vec<[u8; 4]>,
}

impl Sprite {
    /// `img` haute de `height` pixels (sa largeur suit), lissée (moyenne des pixels couverts en
    /// réduction, bilinéaire en agrandissement ; couleurs pondérées par leur transparence).
    pub fn new(img: &Rgba, height: usize) -> Sprite {
        let h = height.clamp(1, 4096);
        let w = ((img.w as f32 * h as f32 / img.h as f32).round() as usize).clamp(1, 8192);
        let k = img.h as f32 / h as f32;
        let at = |x: usize, y: usize| {
            let i = (y.min(img.h - 1) * img.w + x.min(img.w - 1)) * 4;
            let a = img.px[i + 3] as f32 / 255.0;
            [img.px[i] as f32 / 255.0 * a, img.px[i + 1] as f32 / 255.0 * a, img.px[i + 2] as f32 / 255.0 * a, a]
        };
        let mut px = Vec::with_capacity(w * h);
        for ty in 0..h {
            for tx in 0..w {
                let mut acc = [0f32; 4];
                if k > 1.0 {
                    let (x0, x1) = ((tx as f32 * k) as usize, (((tx + 1) as f32 * k).ceil() as usize).max(tx + 1).min(img.w));
                    let (y0, y1) = ((ty as f32 * k) as usize, (((ty + 1) as f32 * k).ceil() as usize).max(ty + 1).min(img.h));
                    let mut n = 0.0;
                    for y in y0..y1.max(y0 + 1) {
                        for x in x0..x1.max(x0 + 1) {
                            let p = at(x, y);
                            for c in 0..4 {
                                acc[c] += p[c];
                            }
                            n += 1.0;
                        }
                    }
                    for v in &mut acc {
                        *v /= n;
                    }
                } else {
                    let (sx, sy) = (((tx as f32 + 0.5) * k - 0.5).max(0.0), ((ty as f32 + 0.5) * k - 0.5).max(0.0));
                    let (x0, y0) = (sx as usize, sy as usize);
                    let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
                    for (x, y, wt) in
                        [(x0, y0, (1.0 - fx) * (1.0 - fy)), (x0 + 1, y0, fx * (1.0 - fy)), (x0, y0 + 1, (1.0 - fx) * fy), (x0 + 1, y0 + 1, fx * fy)]
                    {
                        let p = at(x, y);
                        for c in 0..4 {
                            acc[c] += p[c] * wt;
                        }
                    }
                }
                let a = acc[3];
                let q = if a > 0.0 {
                    let [y, cb, cr] = ycc(acc[0] / a, acc[1] / a, acc[2] / a);
                    [y, cb, cr, (a * 255.0).round().clamp(0.0, 255.0) as u8]
                } else {
                    [16, 128, 128, 0]
                };
                px.push(q);
            }
        }
        Sprite { w, h, px }
    }

    /// Pose l'image, son coin haut gauche en (`x`, `y`) (rognée aux bords). La chrominance de chaque
    /// paire de pixels mêle celles des deux selon leur transparence.
    pub fn draw(&self, f: &mut Frame, x: i64, y: i64) {
        let fx0 = x.max(0) as usize & !1;
        let fx1 = ((x + self.w as i64).max(0) as usize).min(f.w);
        for sy in 0..self.h {
            let fy = y + sy as i64;
            if fy < 0 || fy as usize >= f.h {
                continue;
            }
            let row = &self.px[sy * self.w..(sy + 1) * self.w];
            let line = &mut f.data[fy as usize * f.w * 2..(fy as usize + 1) * f.w * 2];
            let pick = |fx: usize| {
                let sx = fx as i64 - x;
                if sx < 0 || sx as usize >= self.w {
                    [0, 128, 128, 0]
                } else {
                    row[sx as usize]
                }
            };
            for fx in (fx0..fx1).step_by(2) {
                let (p0, p1) = (pick(fx), pick(fx + 1));
                if p0[3] == 0 && p1[3] == 0 {
                    continue;
                }
                let q = &mut line[fx * 2..fx * 2 + 4];
                let (a0, a1) = (p0[3] as f32 / 255.0, p1[3] as f32 / 255.0);
                q[1] = (q[1] as f32 * (1.0 - a0) + p0[0] as f32 * a0).round() as u8;
                q[3] = (q[3] as f32 * (1.0 - a1) + p1[0] as f32 * a1).round() as u8;
                let a = (a0 + a1) / 2.0;
                let mix = |c: usize| (p0[c] as f32 * a0 + p1[c] as f32 * a1) / (a0 + a1);
                q[0] = (q[0] as f32 * (1.0 - a) + mix(1) * a).round() as u8;
                q[2] = (q[2] as f32 * (1.0 - a) + mix(2) * a).round() as u8;
            }
        }
    }
}

/// Un petit générateur pseudo-aléatoire (xorshift).
struct Rng(u32);

impl Rng {
    fn seeded(salt: u32) -> Rng {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos() ^ d.as_secs() as u32);
        Rng((t ^ salt.wrapping_mul(0x9e37_79b9)) | 1)
    }

    /// Entre 0 et 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Une image en mouvement : elle file droit et rebondit sur les bords de l'image (son angle change
/// un peu au hasard à chaque rebond, jamais trop près de l'horizontale ou de la verticale).
pub struct Mover {
    /// Le coin haut gauche (pixels).
    pub x: f32,
    pub y: f32,
    /// La direction (unitaire).
    dx: f32,
    dy: f32,
    /// L'image de la dernière position.
    last: Option<u64>,
    rng: Rng,
}

/// L'écart à l'horizontale et à la verticale, au moins (degrés).
const MIN_ANGLE: f32 = 18.0;

impl Mover {
    /// Part de (`x`, `y`) dans une direction au hasard.
    pub fn new(x: f32, y: f32, salt: u32) -> Mover {
        let mut rng = Rng::seeded(salt);
        let a = (MIN_ANGLE + rng.next() * (90.0 - 2.0 * MIN_ANGLE)).to_radians();
        let (sx, sy) = (if rng.next() < 0.5 { -1.0 } else { 1.0 }, if rng.next() < 0.5 { -1.0 } else { 1.0 });
        Mover { x, y, dx: sx * a.cos(), dy: sy * a.sin(), last: None, rng }
    }

    /// Avance jusqu'à l'image `n` (à `fps` images par seconde), à `speed` pixels par seconde, dans
    /// un cadre de `room_w` × `room_h` (la place laissée par l'image).
    pub fn step(&mut self, n: u64, fps: f32, speed: f32, room_w: f32, room_h: f32) {
        let dt = match self.last {
            Some(l) if n > l => ((n - l) as f32 / fps.max(1.0)).min(0.5),
            _ => 0.0,
        };
        self.last = Some(n);
        self.x += self.dx * speed * dt;
        self.y += self.dy * speed * dt;
        let mut hit = false;
        if room_w <= 0.0 {
            self.x = 0.0;
        } else if self.x < 0.0 {
            self.x = (-self.x).min(room_w);
            self.dx = self.dx.abs();
            hit = true;
        } else if self.x > room_w {
            self.x = (2.0 * room_w - self.x).max(0.0);
            self.dx = -self.dx.abs();
            hit = true;
        }
        if room_h <= 0.0 {
            self.y = 0.0;
        } else if self.y < 0.0 {
            self.y = (-self.y).min(room_h);
            self.dy = self.dy.abs();
            hit = true;
        } else if self.y > room_h {
            self.y = (2.0 * room_h - self.y).max(0.0);
            self.dy = -self.dy.abs();
            hit = true;
        }
        if hit {
            // Un peu de hasard : l'angle bouge de ±15°, en gardant le sens de chaque axe.
            let (sx, sy) = (self.dx.signum(), self.dy.signum());
            let a = self.dy.abs().atan2(self.dx.abs()).to_degrees() + (self.rng.next() - 0.5) * 30.0;
            let a = a.clamp(MIN_ANGLE, 90.0 - MIN_ANGLE).to_radians();
            self.dx = sx * a.cos();
            self.dy = sy * a.sin();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::picture::grey;
    use super::*;

    /// Un PNG RVBA de `w` × `h` d'une couleur.
    fn png_of(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut wr = e.write_header().unwrap();
        wr.write_image_data(&rgba.repeat((w * h) as usize)).unwrap();
        wr.finish().unwrap();
        out
    }

    #[test]
    fn an_image_is_stored_once_and_drawn_with_its_alpha() {
        let dir = std::env::temp_dir().join(format!("strata-logo-{}", std::process::id()));
        let bytes = png_of(40, 20, [255, 0, 0, 255]);
        let (name, w, h) = store(&dir, &bytes).unwrap();
        assert!(valid_name(&name) && (w, h) == (40, 20));
        assert_eq!(store(&dir, &bytes).unwrap().0, name, "same image, same name");
        assert!(store(&dir, b"not a png").is_err());
        assert!(!valid_name("../x.png"));
        let img = load(&dir, &name).unwrap();
        // Réduite à 10 pixels de haut : 20 de large ; rouge opaque.
        let s = Sprite::new(&img, 10);
        assert_eq!((s.w, s.h), (20, 10));
        let mut f = Frame::new(64, 32, grey(0.0));
        s.draw(&mut f, 3, 5);
        let red = ycc(1.0, 0.0, 0.0);
        let px = |x: usize, y: usize| (f.data[y * 128 + x * 2 + 1], f.data[y * 128 + (x & !1) * 2 + 2]);
        assert_eq!(px(10, 10), (red[0], red[2]));
        assert_eq!(px(2, 10).0, 16, "à gauche, rien");
        assert_eq!(px(10, 4).0, 16, "au-dessus, rien");
        // À moitié transparente : à mi-chemin.
        let half = decode(&png_of(4, 4, [255, 255, 255, 128])).unwrap();
        let mut g = Frame::new(8, 8, grey(0.0));
        Sprite::new(&half, 4).draw(&mut g, 0, 0);
        assert!((g.data[1] as i32 - 126).abs() <= 2, "{}", g.data[1]);
        // Hors du cadre : rognée, sans panique.
        Sprite::new(&img, 30).draw(&mut f, -20, 20);
        Sprite::new(&img, 30).draw(&mut f, 60, -10);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_moving_image_bounces_off_the_edges() {
        let mut m = Mover::new(50.0, 50.0, 1);
        let (rw, rh) = (300.0, 120.0);
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for n in 0..5000u64 {
            m.step(n, 50.0, 400.0, rw, rh);
            assert!((0.0..=rw).contains(&m.x) && (0.0..=rh).contains(&m.y), "{} {}", m.x, m.y);
            xs.push(m.x);
            ys.push(m.y);
        }
        // Elle va partout : près de chaque bord.
        let near = |v: &[f32], lo: f32, hi: f32| v.iter().any(|x| *x < lo) && v.iter().any(|x| *x > hi);
        assert!(near(&xs, 10.0, rw - 10.0) && near(&ys, 10.0, rh - 10.0));
        // Jamais à l'arrêt sur un axe.
        assert!(m.dx.abs() > 0.2 && m.dy.abs() > 0.2);
    }
}
