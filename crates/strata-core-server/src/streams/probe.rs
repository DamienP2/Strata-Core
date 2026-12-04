//! L'image d'une source réseau avant de la créer : une seule image lue à l'adresse saisie, pour
//! l'aperçu de la fenêtre de création (le flux n'existe pas encore, et une source se crée coupée).
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::ProtoOpts;

/// Le plus long qu'on attende une image (un direct qui démarre, un appelant SRT).
const WAIT: Duration = Duration::from_secs(15);

fn kill(c: &mut Child) {
    let _ = c.kill();
    let _ = c.wait();
}

/// Les arguments de ffmpeg pour une image JPEG (540 lignes au plus) sur sa sortie.
pub fn args(pre: Vec<String>, input: &str) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-loglevel", "error"].map(String::from).to_vec();
    a.extend(pre);
    a.extend(["-i".into(), input.to_string()]);
    a.extend(["-frames:v", "1", "-vf", "scale=-2:'min(540,ih)'", "-f", "image2", "-c:v", "mjpeg", "-q:v", "4", "pipe:1"].map(String::from));
    a
}

/// Une image de `url` (avec ses options), ou pourquoi il n'y en a pas.
pub fn still(data_dir: &Path, url: &str, opts: &ProtoOpts) -> Result<Vec<u8>, String> {
    let stop = AtomicBool::new(false);
    let mut fetcher: Option<Child> = None;
    let (pre, input) = if super::web::is_page(url) {
        let y = super::StreamsConfig::load(data_dir).youtube;
        let src = super::web::resolve(data_dir, url, &y, &stop)?;
        if src == super::web::Source::Piped {
            fetcher = Some(super::web::pipe_command(data_dir, url, &y).spawn().map_err(|e| format!("cannot start yt-dlp: {e}"))?);
        }
        super::web::input(&src)
    } else {
        let input = if url.starts_with("rtmp://@") { url.replacen("rtmp://@", "rtmp://0.0.0.0", 1) } else { url.to_string() };
        (super::engine::proto_args(url, opts, false), input)
    };
    let mut cmd = Command::new(super::ffmpeg::program());
    cmd.args(args(pre, &input)).stdout(Stdio::piped()).stderr(Stdio::piped());
    match fetcher.as_mut().and_then(|f| f.stdout.take()) {
        Some(out) => cmd.stdin(out),
        None => cmd.stdin(Stdio::null()),
    };
    let mut child = cmd.spawn().map_err(|e| format!("cannot start ffmpeg: {e}"))?;
    // Lues à part : une image plus grosse que le tube bloquerait ffmpeg avant sa fin.
    let mut out = child.stdout.take().ok_or("no output")?;
    let mut err = child.stderr.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let errs = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let done = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if start.elapsed() < WAIT => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                kill(&mut child);
                break false;
            }
        }
    };
    if let Some(f) = fetcher.as_mut() {
        kill(f);
    }
    let jpeg = reader.join().unwrap_or_default();
    let why = errs.join().unwrap_or_default();
    if !jpeg.is_empty() && jpeg.starts_with(&[0xff, 0xd8]) {
        return Ok(jpeg);
    }
    if !done {
        return Err(format!("nothing received in {} s", WAIT.as_secs()));
    }
    Err(why.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_else(|| "no picture".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_small_jpeg_on_the_output() {
        let a = args(vec!["-timeout".into(), "1".into()], "udp://127.0.0.1:5000");
        let i = a.iter().position(|x| x == "-i").unwrap();
        assert_eq!(a[i - 2..i], ["-timeout".to_string(), "1".to_string()]);
        assert_eq!(a[i + 1], "udp://127.0.0.1:5000");
        assert!(a.windows(2).any(|w| w[0] == "-frames:v" && w[1] == "1"));
        assert_eq!(a.last().unwrap(), "pipe:1");
    }
}
