//! L'EPG d'un flux TS reçu : les tables EIT « présent / suivant » (ETSI EN 300 468), que ffmpeg
//! sort en flux de données (« Data: epg ») vers une file nommée. On en garde le programme en cours
//! et le suivant : leur nom, leur résumé, leur début et leur durée.

use serde::Serialize;
use std::{
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub name: String,
    pub text: String,
    /// Début (s depuis 1970, UTC).
    pub start: i64,
    /// Durée (s).
    pub duration: u32,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Epg {
    pub now: Option<Event>,
    pub next: Option<Event>,
}

fn bcd(b: u8) -> u32 {
    (b >> 4) as u32 * 10 + (b & 0x0f) as u32
}

/// Date MJD + heure BCD → s depuis 1970 (UTC).
fn mjd_time(mjd: u16, h: u8, m: u8, s: u8) -> i64 {
    (mjd as i64 - 40_587) * 86_400 + (bcd(h) * 3600 + bcd(m) * 60 + bcd(s)) as i64
}

/// Un texte DVB (annexe A) : la table de caractères en tête (UTF-8, ISO 8859-x), sinon le jeu
/// par défaut (pris comme du Latin-1) ; les codes de mise en forme sont retirés.
pub fn dvb_text(b: &[u8]) -> String {
    let (body, utf8) = match b.first() {
        Some(0x15) => (&b[1..], true),
        Some(0x10) if b.len() >= 3 => (&b[3..], false),
        Some(&c) if c < 0x20 => (&b[1..], false),
        _ => (b, false),
    };
    let s: String = if utf8 { String::from_utf8_lossy(body).into_owned() } else { body.iter().map(|&c| c as char).collect() };
    s.chars().filter(|c| !matches!(*c as u32, 0x80..=0x9f) && !c.is_control()).collect::<String>().trim().to_string()
}

/// Les événements d'une section EIT présent / suivant du flux lui-même (table 0x4E) :
/// (numéro de section : 0 en cours, 1 suivant ; l'événement).
pub fn parse_section(s: &[u8]) -> Option<(u8, Option<Event>)> {
    if s.len() < 18 || s[0] != 0x4E {
        return None;
    }
    let len = (((s[1] & 0x0f) as usize) << 8) | s[2] as usize;
    let end = (3 + len).min(s.len()).checked_sub(4)?; // sans le CRC
    let section = s[6];
    let mut i = 14;
    if i + 12 > end {
        return Some((section, None));
    }
    let mjd = u16::from_be_bytes([s[i + 2], s[i + 3]]);
    let start = mjd_time(mjd, s[i + 4], s[i + 5], s[i + 6]);
    let duration = bcd(s[i + 7]) * 3600 + bcd(s[i + 8]) * 60 + bcd(s[i + 9]);
    let dlen = (((s[i + 10] & 0x0f) as usize) << 8) | s[i + 11] as usize;
    i += 12;
    let dend = (i + dlen).min(end);
    let mut ev = Event { start, duration, ..Event::default() };
    while i + 2 <= dend {
        let (tag, l) = (s[i], s[i + 1] as usize);
        let d = &s[(i + 2).min(dend)..(i + 2 + l).min(dend)];
        // Le descripteur d'événement court : langue, nom, résumé.
        if tag == 0x4D && d.len() >= 4 {
            let nl = d[3] as usize;
            ev.name = dvb_text(d.get(4..4 + nl).unwrap_or(&[]));
            if let Some(&tl) = d.get(4 + nl) {
                ev.text = dvb_text(d.get(5 + nl..5 + nl + tl as usize).unwrap_or(&[]));
            }
        }
        i += 2 + l;
    }
    Some((section, Some(ev)))
}

/// Lit les sections que ffmpeg écrit dans `fifo`, tant que `stop` est faux.
pub fn follow(fifo: &Path, epg: Arc<Mutex<Option<Epg>>>, stop: Arc<AtomicBool>) {
    // Ouverte sans attendre (ffmpeg n'a peut-être pas encore ouvert son côté).
    let Ok(mut f) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(fifo) else { return };
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        match f.read(&mut chunk) {
            Ok(0) => std::thread::sleep(Duration::from_millis(200)),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => break,
        }
        // Les sections à la suite : table, longueur (12 bits), contenu.
        while buf.len() >= 3 {
            let len = 3 + ((((buf[1] & 0x0f) as usize) << 8) | buf[2] as usize);
            if buf.len() < len {
                break;
            }
            if let Some((sec, ev)) = parse_section(&buf[..len]) {
                let mut e = epg.lock().unwrap_or_else(|e| e.into_inner());
                let cur = e.get_or_insert_with(Epg::default);
                match sec {
                    0 => cur.now = ev,
                    1 => cur.next = ev,
                    _ => {}
                }
            }
            buf.drain(..len);
        }
        if buf.len() > 1 << 20 {
            buf.clear();
        }
    }
}

/// La file nommée de l'EPG d'une entrée (créée au besoin).
pub fn fifo(dir: &Path, id: &str) -> Option<PathBuf> {
    let p = dir.join(format!("epg-{id}.fifo"));
    if !p.exists() {
        let _ = std::fs::create_dir_all(dir);
        let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: un chemin terminé par un nul, un mode ; mkfifo ne garde rien.
        if unsafe { libc::mkfifo(c.as_ptr(), 0o600) } != 0 {
            return None;
        }
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_present_and_following() {
        // Une section EIT p/f réelle (« Journal de 13h », 2026-11-29 08:46:35, 30 min).
        let mut s: Vec<u8> = vec![
            0x4e, 0xf0, 0x35, 0x00, 0x01, 0xc1, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x01, 0x4e, 0x00, 0x64, 0xef, 0xbd, 0x08, 0x46, 0x35, 0x00, 0x30, 0x00,
            0x80, 0x1a, 0x4d, 0x18, b'f', b'r', b'e', 0x0e, b'J', b'o', b'u', b'r', b'n', b'a', b'l', b' ', b'd', b'e', b' ', b'1', b'3', b'h', 0x05, b'T',
            b'i', b't', b'r', b'e', 0, 0, 0, 0,
        ];
        let len = s.len() - 3;
        s[1] = 0xf0 | (len >> 8) as u8;
        s[2] = len as u8;
        // Le descripteur : la longueur de la boucle (octets 24-25) et celle du descripteur.
        let dl = s.len() - 4 - 26;
        s[24] = 0x80 | (dl >> 8) as u8;
        s[25] = dl as u8;
        s[27] = (dl - 2) as u8;
        let (sec, ev) = parse_section(&s).unwrap();
        let ev = ev.unwrap();
        assert_eq!(sec, 0);
        assert_eq!((ev.name.as_str(), ev.text.as_str(), ev.duration), ("Journal de 13h", "Titre", 1800));
        // 2026-11-29 = MJD 61373 (0xefbd).
        assert_eq!(ev.start, (61_373 - 40_587) * 86_400 + 8 * 3600 + 46 * 60 + 35);
        assert_eq!(dvb_text(&[0x15, 0xc3, 0xa9, b't', b'e']), "éte");
        assert_eq!(dvb_text(&[b'M', 0xe9, b't', 0xe9, b'o']), "Météo");
        assert!(parse_section(&[0x42, 0, 0]).is_none());
    }
}
