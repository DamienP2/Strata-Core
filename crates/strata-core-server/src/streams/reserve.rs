//! La réserve d'une source en segments (HLS, direct YouTube).
//!
//! Un direct en segments est lu quelques segments derrière son bord : cette avance existe chez
//! le diffuseur, mais un lecteur qui télécharge au rythme de la lecture n'en garde rien, et le
//! moindre segment livré en retard fige l'image. Ici un premier ffmpeg télécharge les segments
//! dès qu'ils paraissent (`fetch_args`), leur MPEG-TS attend en mémoire, et le décodeur le lit à
//! son rythme (`-re`) : l'avance est chez nous, un segment en retard se rattrape sans que rien
//! ne se voie tant qu'il reste de la réserve.
use std::{
    collections::VecDeque,
    io::{Read, Write},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

/// Au plus en mémoire : une minute d'un flux à 16 Mb/s. Au-delà, le téléchargement attend.
const MAX_BYTES: usize = 128 << 20;

#[derive(Default)]
struct State {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
    /// Le téléchargement est fini (la source s'est arrêtée, ou a été arrêtée).
    eof: bool,
    /// Le décodeur ne lit plus.
    closed: bool,
    /// Ce que le décodeur lit par seconde (il lit au rythme de la source : son débit).
    rate: f64,
    /// Les fois où la réserve s'est vidée alors que la source n'était pas finie.
    dry: u32,
}

#[derive(Default)]
pub struct Reserve {
    state: Mutex<State>,
    cv: Condvar,
}

impl Reserve {
    /// Ce que la réserve tient, en temps de lecture (ms) ; None tant que le débit n'est pas connu.
    pub fn held_ms(&self) -> Option<u32> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (s.rate > 0.0).then(|| (s.bytes as f64 * 1000.0 / s.rate).min(u32::MAX as f64) as u32)
    }

    /// Les fois où elle s'est vidée (les segments sont arrivés plus en retard qu'elle ne tient).
    pub fn dry(&self) -> u32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).dry
    }

    fn push(&self, chunk: Vec<u8>) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while s.bytes >= MAX_BYTES && !s.closed {
            s = self.cv.wait(s).unwrap();
        }
        if s.closed {
            return false;
        }
        s.bytes += chunk.len();
        s.chunks.push_back(chunk);
        self.cv.notify_all();
        true
    }

    /// Le prochain morceau ; None : fini. `fed` : il y a déjà eu de quoi lire (une réserve vide
    /// plus d'une seconde après cela est une disette, comptée une fois).
    fn pop(&self, fed: bool, starving: &mut bool) -> Option<Vec<u8>> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(c) = s.chunks.pop_front() {
                s.bytes -= c.len();
                *starving = false;
                self.cv.notify_all();
                return Some(c);
            }
            if s.eof {
                return None;
            }
            let (next, timeout) = self.cv.wait_timeout(s, Duration::from_secs(1)).unwrap();
            s = next;
            if timeout.timed_out() && fed && !*starving && s.chunks.is_empty() && !s.eof {
                *starving = true;
                s.dry += 1;
            }
        }
    }
}

/// Lance les deux fils de la réserve : ce que `from` (le téléchargement) écrit attend, puis part
/// vers `to` (le décodeur) quand il le lit. Les fils finissent avec leurs bouts : `from` fermé et
/// la réserve vidée, ou `to` fermé.
pub fn run(from: impl Read + Send + 'static, to: impl Write + Send + 'static) -> (Arc<Reserve>, [std::thread::JoinHandle<()>; 2]) {
    let r = Arc::new(Reserve::default());
    let (a, b) = (r.clone(), r.clone());
    let fill = std::thread::spawn(move || {
        let mut from = from;
        loop {
            let mut buf = vec![0u8; 64 << 10];
            match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.truncate(n);
                    if !a.push(buf) {
                        break;
                    }
                }
            }
        }
        a.state.lock().unwrap_or_else(|e| e.into_inner()).eof = true;
        a.cv.notify_all();
    });
    let drain = std::thread::spawn(move || {
        let mut to = to;
        let (mut fed, mut starving) = (false, false);
        let (mut window, mut since, mut warm) = (0usize, Instant::now(), false);
        while let Some(c) = b.pop(fed, &mut starving) {
            fed = true;
            if to.write_all(&c).is_err() {
                break;
            }
            window += c.len();
            let t = since.elapsed().as_secs_f64();
            if t >= 2.0 {
                // La première fenêtre ne compte pas : le décodeur y lit d'un coup de quoi
                // reconnaître la source.
                if warm {
                    let now = window as f64 / t;
                    let mut s = b.state.lock().unwrap_or_else(|e| e.into_inner());
                    s.rate = if s.rate > 0.0 { s.rate * 0.7 + now * 0.3 } else { now };
                }
                warm = true;
                (window, since) = (0, Instant::now());
            }
        }
        b.state.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        b.cv.notify_all();
    });
    (r, [fill, drain])
}

/// Le ffmpeg qui télécharge : la variante choisie (`program`, sinon le premier flux), recopiée en
/// MPEG-TS sur sa sortie avec ses horodatages (un saut dans la source reste visible du décodeur,
/// qui sait le recoudre). `pre` : ce que la source veut avant `-i` (en-têtes HTTP d'une page).
pub fn fetch_args(pre: &[String], url: &str, timeout_s: u32, program: Option<usize>) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-nostats", "-loglevel", "error"].map(String::from).to_vec();
    a.extend(pre.iter().cloned());
    a.extend(["-rw_timeout".to_string(), (if timeout_s == 0 { 10 } else { timeout_s } as u64 * 1_000_000).to_string(), "-i".to_string(), url.to_string()]);
    let pick = |kind: &str| match program {
        Some(p) => format!("0:p:{p}:{kind}?"),
        None => format!("0:{kind}?"),
    };
    a.extend(["-map".to_string(), pick("v:0"), "-map".to_string(), pick("a")]);
    a.extend(["-c", "copy", "-copyts", "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", "pipe:1"].map(String::from));
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_in_bursts_goes_out_whole() {
        // Le téléchargement livre tout d'un coup ; le décodeur lit lentement : rien n'est perdu,
        // et la réserve finit avec la source.
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        struct Slow(std::sync::mpsc::Sender<Vec<u8>>);
        impl Write for Slow {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_millis(2));
                self.0.send(b.to_vec()).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (r, threads) = run(std::io::Cursor::new(data.clone()), Slow(tx));
        for t in threads {
            t.join().unwrap();
        }
        let out: Vec<u8> = rx.try_iter().flatten().collect();
        assert_eq!(out, data);
        assert_eq!(r.dry(), 0, "a source that ends is not a starving one");
    }

    #[test]
    fn a_decoder_that_stops_frees_the_download() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // Une source sans fin : le fil du téléchargement s'arrête quand le décodeur ne lit plus.
        let (_, threads) = run(std::io::repeat(7), Closed);
        for t in threads {
            t.join().unwrap();
        }
    }

    #[test]
    fn the_download_command() {
        let a = fetch_args(&["-user_agent".into(), "UA".into()], "https://x/live.m3u8", 0, Some(2)).join(" ");
        assert_eq!(
            a,
            "-hide_banner -nostdin -nostats -loglevel error -user_agent UA -rw_timeout 10000000 -i https://x/live.m3u8 -map 0:p:2:v:0? -map 0:p:2:a? -c copy -copyts -muxdelay 0 -muxpreload 0 -f mpegts pipe:1"
        );
        let one = fetch_args(&[], "http://x/a.m3u8", 4, None).join(" ");
        assert!(one.contains("-rw_timeout 4000000 -i http://x/a.m3u8 -map 0:v:0? -map 0:a? -c copy"), "{one}");
    }
}
