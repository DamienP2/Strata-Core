//! Le son des mires (48 kHz, float) : un sinus (1 kHz, 400 Hz), du bruit rose ou du silence, au
//! niveau choisi, sur tous les canaux. L'identification des canaux : le signal passe d'un canal à
//! l'autre (le 1, puis le 2… puis de nouveau le 1), `tone` ms sur chacun, `gap` ms de silence entre
//! deux ; les autres canaux se taisent. La mire de calage coupe le son pendant l'éclair ; les mires
//! Synchro AV et cadran font l'inverse : du silence, et un bip pendant l'éclair, sur tous les canaux.

pub const RATE: u64 = 48_000;
pub const TONES: &[&str] = &["1k", "400", "pink", "silence"];

/// La durée d'un fondu au début et à la fin du son d'un canal (pas de clic) : 5 ms.
const FADE: u64 = RATE / 200;

/// L'identification des canaux : le son sur un canal à la fois.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ident {
    /// Le son sur chaque canal (ms).
    pub tone_ms: u32,
    /// Le silence entre deux canaux (ms).
    pub gap_ms: u32,
}

impl Ident {
    /// Le canal qui sonne à l'échantillon `k` et le gain (fondus) ; `None` : le silence entre deux.
    fn at(&self, k: u64, channels: usize) -> Option<(usize, f32)> {
        let tone = self.tone_ms as u64 * RATE / 1000;
        let slot = tone + self.gap_ms as u64 * RATE / 1000;
        if tone == 0 || slot == 0 {
            return None;
        }
        let t = k % (slot * channels as u64);
        let (c, i) = ((t / slot) as usize, t % slot);
        if i >= tone {
            return None;
        }
        // Les fondus : seulement s'il y a un silence (sans silence, le son passe d'un canal à l'autre).
        let fade = if self.gap_ms > 0 { FADE.min(tone / 2).max(1) } else { 1 };
        let g = (i.min(tone - 1 - i) as f32 / fade as f32).min(1.0);
        Some((c, if self.gap_ms > 0 { g } else { 1.0 }))
    }
}

pub struct Sound {
    tone: String,
    amp: f32,
    channels: usize,
    ident: Option<Ident>,
    /// Le son seulement pendant l'éclair (un bip), du silence sinon.
    beep: bool,
    /// L'échantillon suivant (depuis le départ).
    k: u64,
    noise: Pink,
}

impl Sound {
    pub fn new(tone: &str, level_db: f32, channels: usize, ident: Option<Ident>) -> Sound {
        Sound { tone: tone.to_string(), amp: 10f32.powf(level_db / 20.0), channels: channels.max(1), ident, beep: false, k: 0, noise: Pink::new(0x9e37_79b9) }
    }

    /// Le son seulement pendant l'éclair (mires Synchro AV et cadran), sur tous les canaux.
    pub fn beeping(mut self, on: bool) -> Sound {
        self.beep = on;
        self
    }

    /// `n` échantillons entrelacés ; `flash` : l'image de l'éclair (coupé, ou le bip).
    pub fn next(&mut self, n: usize, flash: bool) -> Vec<f32> {
        let mut out = Vec::with_capacity(n * self.channels);
        let f = if self.tone == "400" { 400 } else { 1000 };
        let on = if self.beep { flash } else { !flash };
        // Le bip est sur tous les canaux (la mesure) : pas d'identification.
        let ident = if self.beep { None } else { self.ident };
        for i in 0..n {
            let k = self.k + i as u64;
            let v = if !on || self.tone == "silence" {
                0.0
            } else if self.tone == "pink" {
                self.noise.next()
            } else if self.beep {
                // Le bip part d'un demi-échantillon (pas de sin 0 = 0) : son premier échantillon
                // s'entend, l'analyseur le date exactement.
                (2.0 * std::f32::consts::PI * f as f32 * (i as f32 + 0.5) / RATE as f32).sin()
            } else {
                sine(k, f)
            };
            let who = ident.map(|id| id.at(k, self.channels));
            for c in 0..self.channels {
                let g = match who {
                    None => 1.0,
                    Some(Some((on, g))) if on == c => g,
                    Some(_) => 0.0,
                };
                out.push(self.amp * v * g);
            }
        }
        self.k += n as u64;
        out
    }
}

/// Un sinus de `f` Hz (entier) à l'échantillon `k`, exact sur la durée (phase en entiers).
fn sine(k: u64, f: u64) -> f32 {
    let ph = (k % RATE) * f % RATE;
    (2.0 * std::f32::consts::PI * ph as f32 / RATE as f32).sin()
}

/// Du bruit rose (filtre de Paul Kellet sur un bruit blanc xorshift), crête autour de ±1.
struct Pink {
    s: u32,
    b: [f32; 7],
}

impl Pink {
    fn new(seed: u32) -> Pink {
        Pink { s: seed | 1, b: [0.0; 7] }
    }

    fn white(&mut self) -> f32 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 17;
        self.s ^= self.s << 5;
        self.s as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn next(&mut self) -> f32 {
        let w = self.white();
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + w * 0.0555179;
        b[1] = 0.99332 * b[1] + w * 0.0750759;
        b[2] = 0.96900 * b[2] + w * 0.153852;
        b[3] = 0.86650 * b[3] + w * 0.3104856;
        b[4] = 0.55000 * b[4] + w * 0.5329522;
        b[5] = -0.7616 * b[5] - w * 0.0168980;
        let p = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
        b[6] = w * 0.115926;
        (p * 0.11).clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La crête de chaque canal sur `pcm` (entrelacé sur `ch` canaux).
    fn peaks(pcm: &[f32], ch: usize) -> Vec<f32> {
        (0..ch).map(|c| pcm.iter().skip(c).step_by(ch).fold(0f32, |m, x| m.max(x.abs()))).collect()
    }

    #[test]
    fn tone_and_level() {
        let mut s = Sound::new("1k", -18.0, 2, None);
        let pcm = s.next(4800, false);
        let peak = pcm.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((20.0 * peak.log10() + 18.0).abs() < 0.05, "{peak}");
        assert!(s.next(480, true).iter().all(|x| *x == 0.0));
        let mut p = Sound::new("pink", 0.0, 1, None);
        assert!(p.next(48_000, false).iter().any(|x| x.abs() > 0.1));
    }

    #[test]
    fn the_tone_walks_from_one_channel_to_the_next() {
        // 4 canaux, 500 ms de son, 250 ms de silence : le canal 1 de 0 à 500 ms, silence jusqu'à
        // 750 ms, le canal 2 de 750 à 1250 ms… le canal 4 de 2250 à 2750 ms, le canal 1 de nouveau à 3 s.
        let id = Ident { tone_ms: 500, gap_ms: 250 };
        let mut s = Sound::new("1k", -18.0, 4, Some(id));
        let ms = |n: u64| (RATE * n / 1000) as usize;
        let p = peaks(&s.next(ms(500), false), 4);
        assert!(p[0] > 0.1 && p[1] == 0.0 && p[2] == 0.0 && p[3] == 0.0, "{p:?}");
        assert!(peaks(&s.next(ms(250), false), 4).iter().all(|x| *x == 0.0));
        let p = peaks(&s.next(ms(500), false), 4);
        assert!(p[1] > 0.1 && p[0] == 0.0 && p[2] == 0.0, "{p:?}");
        s.next(ms(250 + 500 + 250), false);
        let p = peaks(&s.next(ms(500), false), 4);
        assert!(p[3] > 0.1 && p[0] == 0.0, "{p:?}");
        s.next(ms(250), false);
        let p = peaks(&s.next(ms(500), false), 4);
        assert!(p[0] > 0.1 && p[3] == 0.0, "{p:?}");
        // Les fondus : le premier échantillon d'un canal part de 0, pas de clic.
        assert_eq!(id.at(0, 4), Some((0, 0.0)));
        assert_eq!(id.at(FADE, 4), Some((0, 1.0)));
        // Sans silence, le son passe d'un canal à l'autre sans trou.
        let id = Ident { tone_ms: 100, gap_ms: 0 };
        assert_eq!(id.at(RATE / 10 - 1, 2), Some((0, 1.0)));
        assert_eq!(id.at(RATE / 10, 2), Some((1, 1.0)));
    }

    #[test]
    fn the_beep_is_on_every_channel() {
        // Synchro AV : silence, puis le bip pendant l'éclair, sur tous les canaux (même identifiés).
        let mut b = Sound::new("1k", -18.0, 2, Some(Ident { tone_ms: 500, gap_ms: 0 })).beeping(true);
        assert!(b.next(960, false).iter().all(|x| *x == 0.0));
        let p = peaks(&b.next(960, true), 2);
        assert!(p[0] > 0.1 && p[1] > 0.1, "{p:?}");
    }
}
