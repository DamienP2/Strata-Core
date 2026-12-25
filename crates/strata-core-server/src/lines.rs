//! Les lignes que disent les programmes lancés par le Core (applis, ffmpeg, yt-dlp) : lues jusqu'à
//! la fin quoi qu'ils écrivent. Un octet qui n'est pas de l'UTF-8 est remplacé, une ligne sans fin
//! est coupée : la lecture qui s'arrêterait laisserait le tube se remplir, et le programme se bloquer.
use std::io::Read;

use tokio::io::{AsyncRead, AsyncReadExt};

/// Une ligne au plus ; la suite est jetée jusqu'au retour à la ligne.
const MAX: usize = 16 * 1024;

#[derive(Default)]
struct Splitter {
    line: Vec<u8>,
}

impl Splitter {
    fn push(&mut self, mut bytes: &[u8], f: &mut impl FnMut(&str)) {
        while let Some(i) = bytes.iter().position(|b| *b == b'\n') {
            self.keep(&bytes[..i]);
            self.end(f);
            bytes = &bytes[i + 1..];
        }
        self.keep(bytes);
    }

    fn keep(&mut self, b: &[u8]) {
        let room = MAX - self.line.len();
        self.line.extend_from_slice(&b[..b.len().min(room)]);
    }

    fn end(&mut self, f: &mut impl FnMut(&str)) {
        let l = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
        f(&String::from_utf8_lossy(l));
        self.line.clear();
    }

    fn finish(mut self, f: &mut impl FnMut(&str)) {
        if !self.line.is_empty() {
            self.end(f);
        }
    }
}

/// Chaque ligne de `from`, jusqu'à sa fin.
pub fn each(mut from: impl Read, mut f: impl FnMut(&str)) {
    let (mut s, mut buf) = (Splitter::default(), [0u8; 8192]);
    loop {
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => s.push(&buf[..n], &mut f),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    s.finish(&mut f);
}

/// Pareil, sans bloquer.
pub async fn each_async(mut from: impl AsyncRead + Unpin, mut f: impl FnMut(&str)) {
    let (mut s, mut buf) = (Splitter::default(), [0u8; 8192]);
    loop {
        match from.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => s.push(&buf[..n], &mut f),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    s.finish(&mut f);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_stops_the_reading() {
        let mut said = b"un\r\n\xe9t\xe9\n\n".to_vec();
        said.extend(vec![b'x'; MAX * 3]);
        said.extend(b"\nfin");
        let mut got = Vec::new();
        each(&said[..], |l| got.push(l.to_string()));
        assert_eq!(got.len(), 5);
        assert_eq!((got[0].as_str(), got[1].as_str(), got[2].as_str()), ("un", "\u{fffd}t\u{fffd}", ""));
        assert_eq!(got[3].len(), MAX);
        assert_eq!(got[4], "fin");
    }
}
