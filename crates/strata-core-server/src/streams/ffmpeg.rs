//! Les ffmpeg des flux réseau : lancés avec un tube de plus (fd 3, le son), tués avec le Core,
//! sans les descripteurs du Core ; leur journal lu ligne à ligne (niveau et avancement).
use std::{
    os::fd::{FromRawFd, OwnedFd, RawFd},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

/// Le programme : `STRATA_FFMPEG`, sinon `ffmpeg` du système.
pub fn program() -> PathBuf {
    std::env::var_os("STRATA_FFMPEG").filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

/// ffmpeg est-il là ? Sa version (« 6.1.1-3ubuntu5 »).
pub fn version() -> Result<String, String> {
    let out = Command::new(program()).arg("-version").stdin(Stdio::null()).output().map_err(|e| format!("ffmpeg: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next().unwrap_or_default();
    first.split_whitespace().nth(2).map(str::to_string).ok_or_else(|| "ffmpeg did not answer".to_string())
}

/// Le côté du Core du tube fd 3 : lu (sortie de ffmpeg) ou écrit (entrée de ffmpeg).
pub enum Fd3 {
    None,
    /// ffmpeg écrit sur son fd 3, le Core lit.
    Read,
    /// Le Core écrit, ffmpeg lit son fd 3.
    Write,
}

/// Un ffmpeg lancé.
pub struct Proc {
    pub child: Child,
    /// Le tube fd 3, côté Core.
    pub fd3: Option<std::fs::File>,
    /// Ce que ffmpeg dit : avancement, erreurs.
    pub log: Arc<Mutex<Log>>,
}

/// Ce qu'on retient du journal de ffmpeg.
#[derive(Default, Clone, Debug)]
pub struct Log {
    /// L'avancement (`-progress`) : `frame`, `fps`, `bitrate`, `speed`, `drop_frames`…
    pub progress: std::collections::HashMap<String, String>,
    /// Les flux de l'entrée (« Video: h264 (High), yuv420p, 1920x1080, 25 fps »).
    pub streams: Vec<String>,
    /// Les dernières erreurs.
    pub errors: Vec<String>,
    /// Le nom du service et du fournisseur (flux TS), et la présence d'un EPG (tables EIT).
    pub service: Option<String>,
    pub provider: Option<String>,
    pub epg: bool,
    /// Les sauts d'horodatage de la source que ffmpeg a recousus (« timestamp discontinuity » :
    /// une source coupée puis reprise, un encodeur relancé, une pub insérée). Il les recoud
    /// autrement pour l'image et pour le son : passé un saut, les deux ne sont plus calés.
    pub discontinuities: u32,
    /// Les pistes image et son de l'entrée, dans l'ordre, avec leur programme (flux TS à plusieurs
    /// programmes : l'image et le son doivent venir du même).
    pub tracks: Vec<Track>,
    /// Ce que les filtres de surveillance disent de l'image et du son (`blackdetect`,
    /// `freezedetect`, `silencedetect`) : noire, figée, muet, en ce moment.
    pub black: bool,
    pub frozen: bool,
    pub silent: bool,
    /// Dans la description des sorties (leurs flux ne sont pas ceux de la source).
    in_output: bool,
    /// Le programme dont ffmpeg décrit les flux.
    program: Option<u32>,
}

/// Une piste image ou son de l'entrée.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub program: Option<u32>,
    pub video: bool,
    pub desc: String,
}

impl Log {
    /// Les programmes de l'entrée qui ont une image.
    pub fn programs(&self) -> Vec<u32> {
        let mut p: Vec<u32> = self.tracks.iter().filter(|t| t.video).filter_map(|t| t.program).collect();
        p.dedup();
        p
    }

    /// La première image du programme (ou de l'entrée).
    pub fn video_of(&self, program: Option<u32>) -> Option<&str> {
        self.tracks.iter().find(|t| t.video && (program.is_none() || t.program == program)).map(|t| t.desc.as_str())
    }

    /// Le programme a du son.
    pub fn has_audio(&self, program: Option<u32>) -> bool {
        self.tracks.iter().any(|t| !t.video && (program.is_none() || t.program == program))
    }
}

impl Log {
    pub fn last_error(&self) -> Option<String> {
        self.errors.last().cloned()
    }

    /// La cause d'un arrêt : la première erreur qui en dit une, pas la conclusion générale de
    /// ffmpeg (« rien n'a été écrit… »), qui vient après elle.
    pub fn cause(&self) -> Option<String> {
        let general = |e: &str| {
            e.starts_with("Nothing was written")
                || e.starts_with("Conversion failed")
                || e.contains("Error while opening encoder")
                || e.starts_with("Could not open encoder")
        };
        self.errors.iter().find(|e| !general(e)).or(self.errors.last()).cloned()
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.progress.get(key).and_then(|v| v.trim().trim_end_matches("kbits/s").trim_end_matches('x').parse().ok())
    }

    fn take(&mut self, line: &str) {
        let line = line.trim_end();
        if let Some((k, v)) = line.split_once('=') {
            if !k.contains(' ') && !k.is_empty() {
                self.progress.insert(k.to_string(), v.to_string());
                return;
            }
        }
        if line.contains("timestamp discontinuity") {
            self.discontinuities += 1;
        }
        // Les filtres de surveillance : un début, une fin.
        for (mark, flag, on) in [
            ("lavfi.black_start=", 0, true),
            ("lavfi.black_end=", 0, false),
            ("freeze_start:", 1, true),
            ("freeze_end:", 1, false),
            ("silence_start:", 2, true),
            ("silence_end:", 2, false),
        ] {
            if line.contains(mark) {
                *[&mut self.black, &mut self.frozen, &mut self.silent][flag] = on;
                return;
            }
        }
        // `-loglevel level+info` : « [info] … », « [error] … ».
        // Le niveau vient parfois après le contexte : « [out#1/f32le @ 0x…] [error] … ».
        let levels = ["info", "error", "fatal", "warning", "panic"];
        let (level, text) = match line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
            Some((lvl, rest)) if levels.contains(&lvl) => (lvl, rest),
            Some((_, rest)) => match rest.strip_prefix('[').and_then(|l| l.split_once("] ")) {
                Some((lvl, t)) if levels.contains(&lvl) => (lvl, t),
                _ => ("info", line),
            },
            _ => ("info", line),
        };
        if text.starts_with("Input #") {
            self.in_output = false;
        } else if text.starts_with("Output #") {
            self.in_output = true;
        }
        if !self.in_output {
            let t = text.trim_start();
            if let Some(id) = t.strip_prefix("Program ").and_then(|r| r.trim().parse().ok()) {
                self.program = Some(id);
            } else if t.starts_with("No Program") {
                self.program = None;
            }
        }
        if !self.in_output {
            let t = text.trim_start();
            if let Some(v) = t.strip_prefix("service_name").and_then(|r| r.split_once(':')).map(|(_, v)| v.trim()) {
                self.service.get_or_insert_with(|| v.to_string());
            } else if let Some(v) = t.strip_prefix("service_provider").and_then(|r| r.split_once(':')).map(|(_, v)| v.trim()) {
                self.provider.get_or_insert_with(|| v.to_string());
            }
        }
        // Les flux de l'entrée, une fois.
        if let Some(st) = text.trim_start().strip_prefix("Stream #0:") {
            if let Some((_, desc)) = st.split_once(": ") {
                if !self.in_output && desc.starts_with("Data: epg") {
                    self.epg = true;
                }
                let media = desc.starts_with("Video:") || desc.starts_with("Audio:");
                if !self.in_output && self.streams.len() < 8 && media {
                    self.streams.push(desc.to_string());
                }
                if !self.in_output && media && self.tracks.len() < 64 {
                    self.tracks.push(Track { program: self.program, video: desc.starts_with("Video:"), desc: desc.to_string() });
                }
            }
            return;
        }
        if matches!(level, "error" | "fatal" | "panic") && !text.trim().is_empty() {
            // Sans le préfixe « [tcp @ 0x…] ».
            let clean = match text.strip_prefix('[').and_then(|t| t.split_once("] ")) {
                Some((_, rest)) => rest,
                None => text,
            };
            self.errors.push(clean.trim().to_string());
            if self.errors.len() > 5 {
                self.errors.remove(0);
            }
        }
    }
}

fn pipe() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: two descriptors written by the kernel, owned once returned.
    let r = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if r != 0 {
        return Err(format!("pipe: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: fresh descriptors from pipe2.
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Un ffmpeg qui télécharge une source et la recopie sur sa sortie (voir `reserve`) : sa sortie et
/// ses erreurs en tubes, tué avec le Core, sans aucun droit du Core.
pub fn fetcher(args: &[String]) -> Result<std::process::Child, String> {
    let mut cmd = Command::new(program());
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    confine(&mut cmd);
    cmd.spawn().map_err(|e| format!("cannot start ffmpeg ({}): {e}", program().display()))
}

/// Un programme qui lit le réseau : tué avec le Core, sans aucun de ses droits ni de ses fichiers.
pub fn confine(cmd: &mut Command) {
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(cmd, || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            libc::prctl(crate::supervisor::PR_CAP_AMBIENT, crate::supervisor::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
            const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
            let _ = libc::syscall(libc::SYS_close_range, 3 as libc::c_uint, libc::c_uint::MAX, CLOSE_RANGE_CLOEXEC);
            Ok(())
        });
    }
}

/// Lance ffmpeg : stdin et stdout en tubes si demandé, fd 3 selon `fd3`, stderr lu.
pub fn spawn(args: &[String], stdin: bool, stdout: bool, fd3: Fd3) -> Result<Proc, String> {
    spawn_niced(args, stdin, stdout, fd3, 0)
}

/// Comme `spawn`, avec une priorité plus basse (`nice` > 0) : un travail qui doit laisser passer
/// la réception des flux quand le processeur manque.
pub fn spawn_niced(args: &[String], stdin: bool, stdout: bool, fd3: Fd3, nice: i32) -> Result<Proc, String> {
    let mut cmd = Command::new(program());
    cmd.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "level+info", "-progress", "pipe:2", "-stats_period", "1"]);
    cmd.args(args);
    // Les numéros des GPU NVIDIA (`-gpu`, `-hwaccel_device`) dans l'ordre PCI, celui de nvidia-smi.
    cmd.env("CUDA_DEVICE_ORDER", "PCI_BUS_ID");
    cmd.stdin(if stdin { Stdio::piped() } else { Stdio::null() });
    cmd.stdout(if stdout { Stdio::piped() } else { Stdio::null() });
    cmd.stderr(Stdio::piped());
    // Le tube fd 3 : l'extrémité de ffmpeg passe en 3, celle du Core reste ici.
    let (mine, theirs): (Option<OwnedFd>, Option<OwnedFd>) = match fd3 {
        Fd3::None => (None, None),
        Fd3::Read => {
            let (r, w) = pipe()?;
            (Some(r), Some(w))
        }
        Fd3::Write => {
            let (r, w) = pipe()?;
            (Some(w), Some(r))
        }
    };
    let theirs_raw = theirs.as_ref().map(std::os::fd::AsRawFd::as_raw_fd);
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut cmd, move || {
            // Tué avec le Core.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            // Avant l'exec : tous les fils de ffmpeg en héritent.
            if nice > 0 {
                libc::setpriority(libc::PRIO_PROCESS, 0, nice);
            }
            if let Some(fd) = theirs_raw {
                // Déjà le 3 : dup2 ne fait rien, mais il faut retirer O_CLOEXEC.
                let r = if fd == 3 { libc::fcntl(3, libc::F_SETFD, 0) } else { libc::dup2(fd, 3) };
                if r < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            // Aucun droit du Core pour ffmpeg (il lit des flux venus du réseau).
            libc::prctl(crate::supervisor::PR_CAP_AMBIENT, crate::supervisor::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
            // Rien d'autre du Core.
            const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
            let _ = libc::syscall(libc::SYS_close_range, 4 as libc::c_uint, libc::c_uint::MAX, CLOSE_RANGE_CLOEXEC);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start ffmpeg ({}): {e}", program().display()))?;
    drop(theirs);
    let log = Arc::new(Mutex::new(Log::default()));
    if let Some(err) = child.stderr.take() {
        let log = log.clone();
        let _ = std::thread::Builder::new().name("ffmpeg-log".into()).spawn(move || {
            crate::lines::each(err, |line| log.lock().unwrap_or_else(|e| e.into_inner()).take(line));
        });
    }
    Ok(Proc { child, fd3: mine.map(std::fs::File::from), log })
}

impl Proc {
    /// Encore en marche ?
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_ffmpeg_says() {
        let mut l = Log::default();
        for line in [
            "[info] Input #0, mpegts, from 'srt://10.0.0.1:9000':",
            "[info]   Stream #0:0[0x100]: Video: h264 (High) ([27][0][0][0] / 0x001B), yuv420p(tv, bt709, progressive), 1920x1080, 25 fps, 25 tbr, 90k tbn",
            "[info]   Stream #0:1[0x101](fra): Audio: aac (LC) ([15][0][0][0] / 0x000F), 48000 Hz, stereo, fltp, 192 kb/s",
            "[info] Output #0, rawvideo, to 'pipe:1':",
            "[info]   Stream #0:0: Video: v210, yuv422p10le, 1920x1080, q=2-31, 829440 kb/s, 25 fps",
            "frame=125",
            "fps=25.0",
            "bitrate=6012.3kbits/s",
            "speed=1.00x",
            "[error] [srt @ 0x55d] Connection to srt://10.0.0.1:9000 failed: Connection refused",
        ] {
            l.take(line);
        }
        assert_eq!(l.streams.len(), 2);
        assert!(l.streams[0].starts_with("Video: h264 (High)"));
        assert_eq!(l.num("fps"), Some(25.0));
        assert_eq!(l.num("bitrate"), Some(6012.3));
        assert_eq!(l.num("speed"), Some(1.0));
        assert_eq!(l.last_error().unwrap(), "Connection to srt://10.0.0.1:9000 failed: Connection refused");
        assert_eq!(l.tracks.len(), 2);
        assert!(l.has_audio(None) && l.programs().is_empty());
    }

    #[test]
    fn programs_of_a_multi_programme_stream() {
        let mut l = Log::default();
        for line in [
            "[info] Input #0, mpegts, from 'udp://239.1.1.1:1234':",
            "[info]   Program 101",
            "[info]     Metadata:",
            "[info]       service_name    : A",
            "[info]   Stream #0:0[0x100]: Video: h264 (High), yuv420p, 1280x720, 25 fps",
            "[info]   Stream #0:2[0x102]: Audio: aac (LC), 48000 Hz, stereo, fltp",
            "[info]   Program 102",
            "[info]   Stream #0:1[0x101]: Audio: aac (LC), 48000 Hz, stereo, fltp",
            "[info]   Stream #0:3[0x103]: Video: h264 (High), yuv420p, 1920x1080, 25 fps",
            "[info]   Program 103",
            "[info]   Stream #0:4[0x104]: Audio: mp2, 48000 Hz, stereo, fltp",
            "[info] Output #0, rawvideo, to 'pipe:1':",
            "[info]   Stream #0:0: Video: v210, yuv422p10le, 1280x720, 25 fps",
        ] {
            l.take(line);
        }
        assert_eq!(l.programs(), vec![101, 102]);
        assert!(l.video_of(Some(102)).unwrap().contains("1920x1080"));
        assert!(l.has_audio(Some(101)) && l.has_audio(Some(103)) && !l.has_audio(Some(104)));
        assert_eq!(l.tracks.len(), 5);
    }

    #[test]
    fn the_cause_before_the_conclusion() {
        let l = Log {
            errors: vec![
                "[h264_nvenc @ 0x1] Interlaced encoding is not supported".into(),
                "Nothing was written into output file, because at least one of its streams received no packets.".into(),
            ],
            ..Log::default()
        };
        assert_eq!(l.cause().as_deref(), Some("[h264_nvenc @ 0x1] Interlaced encoding is not supported"));
        let g = Log { errors: vec!["Nothing was written into output file".into()], ..Log::default() };
        assert_eq!(g.cause().as_deref(), Some("Nothing was written into output file"));
    }

    #[test]
    fn errors_after_their_context() {
        let mut l = Log::default();
        l.take("[out#1/f32le @ 0x5572a4648440] [error] Output file does not contain any stream");
        l.take("[h264 @ 0x1] [error] no frame!");
        assert!(l.errors.iter().any(|e| e.contains("does not contain any stream")), "{:?}", l.errors);
    }
}
