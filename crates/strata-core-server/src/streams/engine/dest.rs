//! Une destination : ce que l'encodeur donne, envoyé à son adresse.
use super::*;

/// L'adresse d'une destination, la clé RTMP comprise (les autres réglages passent en options).
pub fn destination_url(d: &Destination) -> String {
    let key = d.key.trim();
    match scheme(&d.url) {
        Some("rtmp" | "rtmps") if !key.is_empty() => format!("{}/{}", d.url.trim_end_matches('/'), key),
        _ => d.url.clone(),
    }
}

/// Les options d'une destination : le TS de l'encodeur sur stdin, recopié sans réencoder.
pub fn destination_args(d: &Destination, hls_dir: &Path) -> Vec<String> {
    let mut a: Vec<String> =
        ["-f", "mpegts", "-analyzeduration", "2000000", "-probesize", "2000000", "-i", "pipe:0", "-map", "0", "-c", "copy"].map(String::from).to_vec();
    match (d.url.as_str(), scheme(&d.url)) {
        ("hls", _) => {
            a.extend(
                [
                    "-f",
                    "hls",
                    "-hls_time",
                    "{hls_time}",
                    "-hls_list_size",
                    "{hls_list}",
                    "-hls_flags",
                    "delete_segments+independent_segments+omit_endlist",
                    "-hls_segment_filename",
                ]
                .map(String::from),
            );
            let t = if d.opts.hls_segment_s == 0 { 2 } else { d.opts.hls_segment_s }.to_string();
            let l = if d.opts.hls_list_size == 0 { 6 } else { d.opts.hls_list_size }.to_string();
            for x in a.iter_mut() {
                if x == "{hls_time}" {
                    *x = t.clone();
                } else if x == "{hls_list}" {
                    *x = l.clone();
                }
            }
            a.push(hls_dir.join("seg%05d.ts").display().to_string());
            a.push(hls_dir.join("index.m3u8").display().to_string());
            return a;
        }
        ("html5", _) => {
            // L'image telle quelle ; le son refait en AAC propre au MP4 (celui du TS, même passé
            // par aac_adtstoasc, est refusé par les navigateurs).
            let n = a.len();
            a.truncate(n - 2);
            a.extend(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2"].map(String::from));
            a.extend(crate::streams::live::ffmpeg_args());
            return a;
        }
        (_, Some("rtmp" | "rtmps")) => a.extend(["-f", "flv", "-flvflags", "no_duration_filesize"].map(String::from)),
        (_, Some("rtp")) => a.extend(["-f", "rtp_mpegts"].map(String::from)),
        _ => a.extend(["-f", "mpegts"].map(String::from)),
    }
    // SRT : la clé de la destination sert d'identifiant de flux, si aucun n'est réglé.
    let mut opts = d.opts.clone();
    if scheme(&d.url) == Some("srt") && opts.srt_stream_id.is_empty() {
        opts.srt_stream_id = d.key.trim().to_string();
    }
    a.extend(proto_args(&d.url, &opts, true));
    a.push(destination_url(d));
    a
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_destination(
    d: &Destination,
    hls_dir: &Path,
    live: Option<Arc<crate::streams::live::Channel>>,
    rx: mpsc::Receiver<Arc<Vec<u8>>>,
    stop: &AtomicBool,
    status: &Mutex<Vec<DestStatus>>,
    i: usize,
) {
    let set = |f: &dyn Fn(&mut DestStatus)| {
        if let Some(s) = status.lock().unwrap_or_else(|e| e.into_inner()).get_mut(i) {
            f(s)
        }
    };
    let mut failures = 0u32;
    // En attendant de réessayer, le TS qui arrive est jeté ; faux : plus rien n'arrivera.
    let wait = |failures: u32| {
        let end = Instant::now() + backoff(failures);
        while Instant::now() < end && !stop.load(Ordering::Relaxed) {
            if let Err(mpsc::RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_millis(100)) {
                return false;
            }
        }
        true
    };
    'outer: while !stop.load(Ordering::Relaxed) {
        set(&|s| set_state(s, State::Starting, |s| (&mut s.state, &mut s.since)));
        let mut p = match ffmpeg::spawn(&destination_args(d, hls_dir), true, live.is_some(), ffmpeg::Fd3::None) {
            Ok(p) => p,
            Err(e) => {
                set(&|s| {
                    set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
                    s.error = Some(e.clone());
                });
                failures += 1;
                if !wait(failures) {
                    break;
                }
                continue;
            }
        };
        let mut stdin = p.child.stdin.take();
        // HTML5 : le MP4 fragmenté de ffmpeg, découpé et diffusé aux spectateurs.
        let feeder = match (&live, p.child.stdout.take()) {
            (Some(ch), Some(out)) => {
                let ch = ch.clone();
                std::thread::Builder::new().name(format!("live-{}", d.id)).spawn(move || ch.feed(out)).ok()
            }
            _ => None,
        };
        // Jamais bloqué sur une destination qui ne lit plus (réseau coupé, serveur muet) : l'arrêt
        // et les changements de réglages passent quand même. Ce qui n'a pas pu partir attend
        // (8 Mo au plus), le reste est jeté par paquets entiers.
        if let Some(w) = &stdin {
            set_nonblocking(w);
        }
        // `pending[head..]` reste à écrire : avancer `head` coûte rien, le début n'est retiré que de
        // temps en temps (pas 8 Mo déplacés à chaque écriture partielle de 64 Ko).
        let mut pending: Vec<u8> = Vec::new();
        let mut head = 0usize;
        let mut tick = Instant::now();
        let started = Instant::now();
        loop {
            let waiting = pending.len() - head;
            let next = if waiting == 0 { rx.recv_timeout(Duration::from_millis(500)) } else { rx.recv_timeout(Duration::from_millis(20)) };
            match next {
                Ok(chunk) => {
                    if waiting < 8 << 20 {
                        if head > 0 && head * 2 >= pending.len() {
                            pending.drain(..head);
                            head = 0;
                        }
                        pending.extend_from_slice(&chunk);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if head < pending.len() {
                let Some(w) = stdin.as_mut() else { break };
                match w.write(&pending[head..]) {
                    Ok(n) => {
                        head += n;
                        if head == pending.len() {
                            pending.clear();
                            head = 0;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
            if stop.load(Ordering::Relaxed) {
                break 'outer;
            }
            if !p.running() {
                break;
            }
            if tick.elapsed() >= Duration::from_secs(1) {
                tick = Instant::now();
                let log = p.log.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let kbps = log.num("bitrate").unwrap_or(0.0);
                // HLS n'a pas de taille (plusieurs fichiers) : le temps écrit suffit.
                let sending = log.num("total_size").unwrap_or(0.0) > 0.0 || log.num("out_time_us").unwrap_or(0.0) > 0.0;
                set(&|s| {
                    s.kbps = kbps;
                    if sending {
                        set_state(s, State::Running, |s| (&mut s.state, &mut s.since));
                        s.error = None;
                    }
                });
                if sending && started.elapsed() > Duration::from_secs(10) {
                    failures = 0;
                }
            }
        }
        drop(stdin);
        p.stop();
        if let Some(f) = feeder {
            let _ = f.join();
        }
        let why = p.log.lock().unwrap_or_else(|e| e.into_inner()).last_error().unwrap_or_else(|| "the destination closed the connection".into());
        failures += 1;
        set(&|s| {
            set_state(s, State::Error, |s| (&mut s.state, &mut s.since));
            s.error = Some(why.clone());
            s.restarts += 1;
        });
        if !wait(failures) {
            break;
        }
    }
}

/// Le tube vers ffmpeg sans attente (O_NONBLOCK).
pub(super) fn set_nonblocking(w: &impl std::os::fd::AsRawFd) {
    let fd = w.as_raw_fd();
    // SAFETY: fcntl on a descriptor we own; no memory involved.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}
