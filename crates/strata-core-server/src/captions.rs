//! Les sous-titres CEA-608 portés dans les données ANC (SDI, ST 2110-40) : les paquets CDP de
//! SMPTE ST 334-1 (DID 0x61, SDID 0x01) et les paires 608 seules (SDID 0x02).
//!
//! - `Decoder` : lit les paires du champ 1 (CC1) et tient le texte affiché (roll-up, pop-on,
//!   paint-on), comme un téléviseur.
//! - `Encoder` : fabrique des sous-titres de test en roll-up (le générateur de mires), une paire
//!   par image dans un CDP.

use std::collections::BTreeMap;

/// Les caractères 608 qui diffèrent de l'ASCII (jeu de base).
fn base_char(b: u8) -> char {
    match b {
        0x2A => 'á',
        0x5C => 'é',
        0x5E => 'í',
        0x5F => 'ó',
        0x60 => 'ú',
        0x7B => 'ç',
        0x7C => '÷',
        0x7D => 'Ñ',
        0x7E => 'ñ',
        0x7F => '█',
        c => c as char,
    }
}

/// Les caractères spéciaux (0x11/0x19, 0x30-0x3F).
fn special_char(b: u8) -> char {
    const T: [char; 16] = ['®', '°', '½', '¿', '™', '¢', '£', '♪', 'à', ' ', 'è', 'â', 'ê', 'î', 'ô', 'û'];
    T[(b & 0x0f) as usize]
}

/// Les caractères étendus (0x12/0x1A et 0x13/0x1B, 0x20-0x3F) : ils remplacent le caractère
/// précédent.
fn extended_char(first: u8, b: u8) -> char {
    const A: [char; 32] = [
        'Á', 'É', 'Ó', 'Ú', 'Ü', 'ü', '‘', '¡', '*', '\'', '—', '©', '℠', '•', '“', '”', 'À', 'Â', 'Ç', 'È', 'Ê', 'Ë', 'ë', 'Î', 'Ï', 'ï', 'Ô', 'Ù', 'ù', 'Û',
        '«', '»',
    ];
    const B: [char; 32] = [
        'Ã', 'ã', 'Í', 'Ì', 'ì', 'Ò', 'ò', 'Õ', 'õ', '{', '}', '\\', '^', '_', '|', '~', 'Ä', 'ä', 'Ö', 'ö', 'ß', '¥', '¤', '¦', 'Å', 'å', 'Ø', 'ø', '┌', '┐',
        '└', '┘',
    ];
    let i = (b & 0x1f) as usize;
    if first & 0x01 == 0 {
        A[i]
    } else {
        B[i]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Mode {
    #[default]
    PopOn,
    RollUp(u8),
    PaintOn,
}

/// Le décodeur d'un canal 608 (CC1, champ 1).
#[derive(Default)]
pub struct Decoder {
    mode: Mode,
    /// Le texte à l'écran, par rangée (1 à 15).
    shown: BTreeMap<u8, String>,
    /// Le texte en préparation (pop-on), affiché à la fin du sous-titre (EOC).
    hidden: BTreeMap<u8, String>,
    row: u8,
    /// La dernière commande (les commandes sont envoyées deux fois : la seconde est ignorée).
    last: Option<(u8, u8)>,
}

impl Decoder {
    fn target(&mut self) -> &mut BTreeMap<u8, String> {
        if self.mode == Mode::PopOn {
            &mut self.hidden
        } else {
            &mut self.shown
        }
    }

    fn put(&mut self, c: char) {
        let row = self.row.max(1);
        let line = self.target().entry(row).or_default();
        if line.chars().count() < 32 {
            line.push(c);
        }
    }

    /// Une paire d'octets du champ 1 (avec leur parité).
    pub fn push(&mut self, b1: u8, b2: u8) {
        let (a, b) = (b1 & 0x7f, b2 & 0x7f);
        if a == 0 && b == 0 {
            return;
        }
        if (0x10..=0x1f).contains(&a) {
            // Une commande : la seconde copie est ignorée.
            if self.last == Some((a, b)) {
                self.last = None;
                return;
            }
            self.last = Some((a, b));
            // CC2 (0x18-0x1F) : ignoré, on ne suit que CC1.
            if a >= 0x18 {
                return;
            }
            match (a, b) {
                (0x14 | 0x15, 0x20) => self.mode = Mode::PopOn,
                (0x14 | 0x15, 0x25..=0x27) => {
                    let n = b - 0x23;
                    if !matches!(self.mode, Mode::RollUp(_)) {
                        self.shown.clear();
                        self.row = 15;
                    }
                    self.mode = Mode::RollUp(n);
                }
                (0x14 | 0x15, 0x29) => self.mode = Mode::PaintOn,
                (0x14 | 0x15, 0x21) => {
                    let row = self.row.max(1);
                    if let Some(l) = self.target().get_mut(&row) {
                        l.pop();
                    }
                }
                (0x14 | 0x15, 0x2C) => self.shown.clear(),
                (0x14 | 0x15, 0x2E) => self.hidden.clear(),
                (0x14 | 0x15, 0x2F) => {
                    std::mem::swap(&mut self.shown, &mut self.hidden);
                    self.hidden.clear();
                }
                (0x14 | 0x15, 0x2D) => {
                    // Retour à la ligne (roll-up) : les rangées montent, la dernière est vide.
                    if let Mode::RollUp(n) = self.mode {
                        let base = self.row.max(1);
                        let old = std::mem::take(&mut self.shown);
                        for (r, t) in old {
                            if r <= base && r > base.saturating_sub(n) + 1 && r > 1 {
                                self.shown.insert(r - 1, t);
                            }
                        }
                    }
                }
                (0x11, 0x30..=0x3f) => self.put(special_char(b)),
                (0x12 | 0x13, 0x20..=0x3f) => {
                    let row = self.row.max(1);
                    if let Some(l) = self.target().get_mut(&row) {
                        l.pop();
                    }
                    self.put(extended_char(a, b));
                }
                // Code de milieu de rangée (style) : une espace.
                (0x11, 0x20..=0x2f) => self.put(' '),
                // Préambule (PAC) : la rangée.
                (0x10..=0x17, 0x40..=0x7f) => {
                    const ROWS: [u8; 16] = [11, 0, 1, 2, 3, 4, 12, 13, 14, 15, 5, 6, 7, 8, 9, 10];
                    let r = ROWS[((a & 0x07) << 1 | (b >> 5) & 0x01) as usize];
                    let row = if r == 0 { 1 } else { r };
                    if !matches!(self.mode, Mode::RollUp(_)) {
                        self.row = row;
                    }
                }
                _ => {}
            }
            return;
        }
        self.last = None;
        if a >= 0x20 {
            self.put(base_char(a));
        }
        if b >= 0x20 {
            self.put(base_char(b));
        }
    }

    /// Le texte à l'écran, de haut en bas.
    pub fn text(&self) -> Vec<String> {
        self.shown.values().map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect()
    }
}

/// Les paires 608 du champ 1 d'un paquet ANC de sous-titres (CDP ou 608 seul).
pub fn field1_pairs(sdid: u8, udw: &[u8]) -> Vec<(u8, u8)> {
    match sdid {
        // 608 seul (SMPTE 334-1, annexe) : ligne/champ, puis la paire.
        0x02 if udw.len() >= 3 => {
            if udw[0] & 0x80 != 0 {
                vec![(udw[1], udw[2])]
            } else {
                Vec::new()
            }
        }
        // CDP : identifiant 0x9669, longueur, cadence, drapeaux, compteur ; puis les sections.
        0x01 if udw.len() >= 7 && udw[0] == 0x96 && udw[1] == 0x69 => {
            let mut out = Vec::new();
            let mut i = 7;
            if udw[4] & 0x80 != 0 && udw.get(i) == Some(&0x71) {
                i += 5; // la section timecode
            }
            if udw.get(i) == Some(&0x72) {
                let n = (udw.get(i + 1).copied().unwrap_or(0) & 0x1f) as usize;
                i += 2;
                for k in 0..n {
                    let Some(t) = udw.get(i + k * 3..i + k * 3 + 3) else { break };
                    let (valid, kind) = (t[0] & 0x04 != 0, t[0] & 0x03);
                    if valid && kind == 0 {
                        out.push((t[1], t[2]));
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

// ---------- Des sous-titres de test (le générateur) ----------

/// Un octet avec sa parité impaire (608).
fn odd(b: u8) -> u8 {
    let b = b & 0x7f;
    if b.count_ones().is_multiple_of(2) {
        b | 0x80
    } else {
        b
    }
}

/// L'octet 608 d'un caractère (les accents français du jeu de base ; les autres en ASCII).
fn code_of(c: char) -> Vec<(u8, u8)> {
    match c {
        'é' => vec![(0x5C, 0)],
        'á' => vec![(0x2A, 0)],
        'ç' => vec![(0x7B, 0)],
        'à' => vec![(0x11, 0x38)],
        'è' => vec![(0x11, 0x3A)],
        'â' => vec![(0x11, 0x3B)],
        'ê' => vec![(0x11, 0x3C)],
        'î' => vec![(0x11, 0x3D)],
        'ô' => vec![(0x11, 0x3E)],
        'û' => vec![(0x11, 0x3F)],
        c if (' '..='z').contains(&c) && !matches!(c, '*' | '\\' | '^' | '_' | '`') => vec![(c as u8, 0)],
        _ => vec![(b'?', 0)],
    }
}

/// Des sous-titres en roll-up (2 rangées) : une ligne à afficher, puis une paire à chaque image.
#[derive(Default)]
pub struct Encoder {
    queue: std::collections::VecDeque<(u8, u8)>,
    started: bool,
}

impl Encoder {
    /// Ajoute une ligne (affichée sous la précédente, qui monte).
    pub fn line(&mut self, text: &str) {
        let cmd = |q: &mut std::collections::VecDeque<(u8, u8)>, a: u8, b: u8| {
            q.push_back((a, b));
            q.push_back((a, b));
        };
        // Le mode roll-up rappelé à chaque ligne (comme en diffusion) : un décodeur ouvert en cours
        // de route le prend à la ligne suivante.
        if !self.started {
            cmd(&mut self.queue, 0x14, 0x2C); // effacer
            self.started = true;
        }
        cmd(&mut self.queue, 0x14, 0x25); // RU2
        cmd(&mut self.queue, 0x14, 0x2D); // retour à la ligne
        cmd(&mut self.queue, 0x14, 0x70); // rangée 15, colonne 0 (PAC)
        let mut plain: Vec<u8> = Vec::new();
        for c in text.chars().take(32) {
            for (a, b) in code_of(c) {
                if b == 0 {
                    plain.push(a);
                } else {
                    if !plain.is_empty() {
                        for p in plain.chunks(2) {
                            self.queue.push_back((p[0], *p.get(1).unwrap_or(&0)));
                        }
                        plain.clear();
                    }
                    cmd(&mut self.queue, a, b);
                }
            }
        }
        for p in plain.chunks(2) {
            self.queue.push_back((p[0], *p.get(1).unwrap_or(&0)));
        }
    }

    /// La paire de cette image (rien à dire : deux nuls).
    pub fn next_pair(&mut self) -> (u8, u8) {
        let (a, b) = self.queue.pop_front().unwrap_or((0, 0));
        (odd(a), odd(b))
    }

    /// Le paquet CDP de cette image (cadence CDP : 3 = 25, 4 = 29,97, 6 = 50, 7 = 59,94…).
    pub fn cdp(&mut self, rate_code: u8, counter: u16) -> strata_mxl::anc::Packet {
        let (a, b) = self.next_pair();
        let n = 2u8;
        let mut udw = vec![0x96, 0x69, 0, (rate_code << 4) | 0x0f, 0x43, (counter >> 8) as u8, counter as u8, 0x72, 0xe0 | n];
        udw.extend_from_slice(&[0xfc, a, b, 0xf9, 0x80, 0x80]);
        udw.extend_from_slice(&[0x74, (counter >> 8) as u8, counter as u8]);
        udw[2] = (udw.len() + 1) as u8;
        let sum = udw.iter().fold(0u8, |s, x| s.wrapping_add(*x));
        udw.push(0u8.wrapping_sub(sum));
        strata_mxl::anc::Packet { c: false, line: 9, offset: 0xFFF, did: 0x61, sdid: 0x01, udw, ..Default::default() }
    }
}

/// Le code de cadence d'un CDP pour une cadence d'images.
pub fn cdp_rate(rate: (u32, u32)) -> u8 {
    let f = rate.0 as f64 / rate.1.max(1) as f64;
    [(23.976, 1), (24.0, 2), (25.0, 3), (29.97, 4), (30.0, 5), (50.0, 6), (59.94, 7), (60.0, 8)]
        .iter()
        .min_by(|a, b| (a.0 - f).abs().total_cmp(&(b.0 - f).abs()))
        .map_or(3, |x| x.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roll_up_round_trip() {
        let mut e = Encoder::default();
        e.line("STRATA à l'antenne");
        e.line("Deuxième ligne");
        let mut d = Decoder::default();
        for k in 0..200 {
            let p = e.cdp(3, k);
            for (a, b) in field1_pairs(p.sdid, &p.udw) {
                d.push(a, b);
            }
        }
        assert_eq!(d.text(), vec!["STRATA à l'antenne".to_string(), "Deuxième ligne".to_string()]);
        // Une troisième ligne : la première sort (deux rangées).
        e.line("Trois");
        for k in 0..100 {
            let (a, b) = e.next_pair();
            d.push(a, b);
            let _ = k;
        }
        assert_eq!(d.text(), vec!["Deuxième ligne".to_string(), "Trois".to_string()]);
    }

    #[test]
    fn pop_on() {
        let mut d = Decoder::default();
        let pairs: [(u8, u8); 8] = [(0x14, 0x20), (0x14, 0x20), (0x14, 0x70), (0x14, 0x70), (b'H', b'I'), (0x14, 0x2F), (0x14, 0x2F), (0, 0)];
        for (i, (a, b)) in pairs.iter().enumerate() {
            d.push(odd(*a), odd(*b));
            if i == 4 {
                assert!(d.text().is_empty());
            }
        }
        assert_eq!(d.text(), vec!["HI".to_string()]);
    }
}
