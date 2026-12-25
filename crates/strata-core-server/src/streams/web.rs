//! Les directs YouTube, lus par yt-dlp (repris de Strata LiveCut).
//!
//! Avant chaque départ, yt-dlp lit la page : est-ce en direct, et où est le flux ? Un flux image
//! et son ensemble (HLS, la plupart des directs) va droit à ffmpeg avec les en-têtes HTTP de la
//! page ; image et son séparés (DASH) passent par yt-dlp, qui les joint et écrit du MPEG-TS que
//! ffmpeg lit sur son entrée.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Les réglages YouTube du serveur (Flux réseau › YouTube).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Youtube {
    /// Les cookies d'un compte connecté (cookies.txt au format Netscape) : YouTube les demande
    /// souvent aux serveurs (« confirmez que vous n'êtes pas un robot »).
    pub cookies: String,
    /// Le client dont yt-dlp se fait passer (`web`, `tv`, `mweb`…) ; vide : son choix.
    pub client: String,
    /// Un PO Token et ses visitor data, pour les serveurs que YouTube bloque.
    pub po_token: String,
    pub visitor_data: String,
    /// Un proxy (`socks5://…`, `http://…`) par lequel yt-dlp lit la page.
    pub proxy: String,
}

impl Youtube {
    pub fn mask(&mut self, mask: &str) {
        for s in [&mut self.cookies, &mut self.po_token, &mut self.proxy] {
            if !s.is_empty() {
                *s = mask.into();
            }
        }
    }

    /// Un champ redonné masqué : la valeur d'avant.
    pub fn keep(&mut self, old: &Youtube, mask: &str) {
        for (s, o) in [(&mut self.cookies, &old.cookies), (&mut self.po_token, &old.po_token), (&mut self.proxy, &old.proxy)] {
            if s == mask {
                *s = o.clone();
            }
        }
    }
}

/// Le meilleur flux jusqu'au 1080p, avec le son ; sinon image et son séparés.
const FORMAT: &str = "b[height<=1080][vcodec!=none][acodec!=none]/bv*[height<=1080]+ba/b";

/// Une adresse de direct lue par yt-dlp (une page YouTube) plutôt que par ffmpeg.
pub fn is_page(url: &str) -> bool {
    let Some(rest) = url.split_once("://").map(|(s, r)| (s.to_ascii_lowercase(), r)).filter(|(s, _)| s == "http" || s == "https").map(|(_, r)| r) else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let is = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    is("youtube.com") || is("youtu.be")
}

/// yt-dlp : celui du dossier de données (tenu à jour), sinon celui du système.
pub fn ytdlp(data_dir: &Path) -> PathBuf {
    let own = data_dir.join("bin/yt-dlp");
    if own.is_file() {
        return own;
    }
    std::env::var_os("STRATA_YTDLP").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("yt-dlp"))
}

/// yt-dlp tel qu'il sera lancé, s'il est sur ce serveur.
pub fn found(data_dir: &Path) -> Option<String> {
    let p = ytdlp(data_dir);
    let there = if p.is_absolute() { p.is_file() } else { on_path(&p.to_string_lossy()) };
    there.then(|| p.display().to_string())
}

/// Où ffmpeg lit le direct.
#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    /// Une adresse (image et son), avec les en-têtes HTTP que la plateforme veut.
    Direct { url: String, user_agent: String, headers: String },
    /// Image et son séparés : yt-dlp les joint et écrit du MPEG-TS sur sa sortie.
    Piped,
}

/// Les cookies, dans un fichier privé pour yt-dlp.
fn cookies_file(data_dir: &Path, y: &Youtube) -> Option<PathBuf> {
    if y.cookies.trim().is_empty() {
        return None;
    }
    let dir = data_dir.join("streams");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("youtube-cookies.txt");
    std::fs::write(&path, y.cookies.as_bytes()).ok()?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Some(path)
}

fn on_path(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(prog).is_file()))
}

/// Les options de chaque appel à yt-dlp.
fn common(data_dir: &Path, y: &Youtube) -> Vec<String> {
    let mut a: Vec<String> = ["--no-warnings", "--no-playlist", "--no-progress", "-f", FORMAT].map(String::from).to_vec();
    if let Some(f) = cookies_file(data_dir, y) {
        a.push("--cookies".into());
        a.push(f.to_string_lossy().into_owned());
    }
    // YouTube demande un moteur JavaScript : Deno par défaut, sinon Node.
    if !on_path("deno") && on_path("node") {
        a.extend(["--js-runtimes".into(), "node".into()]);
    }
    a.extend(youtube_args(y));
    a
}

/// Les options venues des réglages : le client, le PO Token et ses visitor data, le proxy.
fn youtube_args(y: &Youtube) -> Vec<String> {
    let mut extra: Vec<String> = Vec::new();
    if !y.client.is_empty() {
        extra.push(format!("player_client={}", y.client));
    }
    if !y.po_token.is_empty() {
        let token = if y.po_token.contains('+') { y.po_token.clone() } else { format!("web.gvs+{}", y.po_token) };
        extra.push(format!("po_token={token}"));
    }
    if !y.visitor_data.is_empty() {
        extra.push(format!("visitor_data={}", y.visitor_data));
    }
    let mut a = Vec::new();
    if !extra.is_empty() {
        a.extend(["--extractor-args".to_string(), format!("youtube:{}", extra.join(";"))]);
    }
    if !y.proxy.is_empty() {
        a.extend(["--proxy".to_string(), y.proxy.clone()]);
    }
    a
}

/// Lit la page : en direct ou pas, et où est son flux. Err : une raison pour l'interface.
pub fn resolve(data_dir: &Path, url: &str, y: &Youtube, stop: &std::sync::atomic::AtomicBool) -> Result<Source, String> {
    let prog = ytdlp(data_dir);
    let mut cmd = Command::new(&prog);
    super::ffmpeg::confine(&mut cmd);
    let mut child =
        cmd.args(common(data_dir, y)).arg("-J").arg("--").arg(url).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "yt-dlp is not installed on this server".to_string()
            } else {
                format!("cannot start yt-dlp: {e}")
            }
        })?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let read_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_end(&mut b);
        }
        b
    });
    let read_err = std::thread::spawn(move || {
        let mut b = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut b);
        }
        b
    });
    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline && !stop.load(std::sync::atomic::Ordering::Relaxed) => std::thread::sleep(Duration::from_millis(200)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the YouTube page does not answer".into());
            }
        }
    };
    let stdout = read_out.join().unwrap_or_default();
    let stderr = read_err.join().unwrap_or_default();
    if !status.success() {
        let r = reason(&stderr);
        return Err(if r == BOT && !y.cookies.trim().is_empty() { BOT_COOKIES.into() } else { r });
    }
    let v: Value = serde_json::from_slice(&stdout).map_err(|_| "unexpected answer from yt-dlp".to_string())?;
    source(&v)
}

/// Le flux à lire d'après la description de la page par yt-dlp.
pub fn source(v: &Value) -> Result<Source, String> {
    match v["live_status"].as_str() {
        Some("is_live") => {}
        Some("is_upcoming") => return Err("the live has not started".into()),
        Some("was_live") | Some("post_live") => return Err("the live is over".into()),
        None if v["is_live"].as_bool() == Some(true) => {}
        _ => return Err("this page is not a live".into()),
    }
    if v["requested_formats"].as_array().is_some_and(|f| f.len() > 1) {
        return Ok(Source::Piped);
    }
    let Some(url) = v["url"].as_str().filter(|u| u.starts_with("http")) else { return Ok(Source::Piped) };
    let mut user_agent = String::new();
    let mut headers = String::new();
    if let Some(h) = v["http_headers"].as_object() {
        for (k, val) in h {
            let Some(val) = val.as_str() else { continue };
            if k.eq_ignore_ascii_case("user-agent") {
                user_agent = val.to_string();
            } else if !val.contains(['\r', '\n']) {
                headers.push_str(&format!("{k}: {val}\r\n"));
            }
        }
    }
    Ok(Source::Direct { url: url.to_string(), user_agent, headers })
}

/// Les options de ffmpeg à mettre avant `-i`, et l'adresse qu'il lit.
pub fn input(s: &Source) -> (Vec<String>, String) {
    match s {
        Source::Direct { url, user_agent, headers } => {
            let mut a: Vec<String> = Vec::new();
            if !user_agent.is_empty() {
                a.extend(["-user_agent".into(), user_agent.clone()]);
            }
            if !headers.is_empty() {
                a.extend(["-headers".into(), headers.clone()]);
            }
            (a, url.clone())
        }
        Source::Piped => (vec!["-f".into(), "mpegts".into()], "pipe:0".into()),
    }
}

/// yt-dlp qui écrit le direct (image et son joints) en MPEG-TS sur sa sortie.
pub fn pipe_command(data_dir: &Path, url: &str, y: &Youtube) -> Command {
    let mut cmd = Command::new(ytdlp(data_dir));
    cmd.args(common(data_dir, y)).args(["--quiet", "--no-part", "--hls-use-mpegts", "-o", "-", "--"]).arg(url);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    super::ffmpeg::confine(&mut cmd);
    cmd
}

/// YouTube veut vérifier que ce serveur n'est pas un robot : il faut les cookies d'un compte.
pub const BOT: &str = "YouTube asks to check this server is not a bot (give it a YouTube account's cookies: Network streams › YouTube)";
/// Pareil avec des cookies donnés : YouTube ne les prend plus.
pub const BOT_COOKIES: &str = "YouTube refuses these cookies (export them again, from a private window)";

/// L'erreur de yt-dlp en quelques mots pour l'interface.
pub fn reason(stderr: &str) -> String {
    let line = stderr.lines().rev().find(|l| l.contains("ERROR")).or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or("").trim();
    let low = line.to_ascii_lowercase();
    let r = if low.contains("not a bot") {
        BOT
    } else if low.contains("will begin") || low.contains("premieres") || low.contains("upcoming") || low.contains("scheduled") {
        "the live has not started"
    } else if low.contains("not currently live") || low.contains("is not live") || low.contains("no live") || low.contains("not live") {
        "this page is not a live"
    } else if low.contains("sign in") || low.contains("log in") || low.contains("login") || low.contains("cookies") || low.contains("age-restricted") {
        "this page needs a signed-in account (cookies)"
    } else if low.contains("private") || low.contains("unavailable") || low.contains("removed") || low.contains("does not exist") || low.contains("404") {
        "this live is unavailable or private"
    } else if low.contains("unsupported url") {
        "this address is not supported"
    } else if low.contains("429") || low.contains("rate-limit") || low.contains("rate limit") || low.contains("too many requests") {
        "YouTube limits this server (too many requests)"
    } else if low.contains("javascript") || low.contains("js runtime") || low.contains("challenge") {
        "yt-dlp needs a JavaScript runtime (Deno or Node)"
    } else {
        let msg = line.trim_start_matches("ERROR:").trim();
        let msg = msg.split_once(']').map(|(_, m)| m.trim()).unwrap_or(msg);
        let msg = msg.split_once(": ").map(|(_, m)| m).unwrap_or(msg);
        return if msg.is_empty() { "the live cannot be read".into() } else { msg.chars().take(160).collect() };
    };
    r.into()
}

/// Garde à jour le yt-dlp du dossier de données (les plateformes changent souvent) : au
/// démarrage, puis chaque jour.
pub fn keep_updated(data_dir: PathBuf) {
    std::thread::spawn(move || loop {
        let own = data_dir.join("bin/yt-dlp");
        if own.is_file() {
            let mut cmd = Command::new(&own);
            super::ffmpeg::confine(&mut cmd);
            match cmd.args(["-U", "--no-warnings"]).stdin(Stdio::null()).stderr(Stdio::null()).output() {
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout);
                    if let Some(l) = text.lines().rev().find(|l| l.contains("Updated") || l.contains("up to date") || l.contains("ERROR")) {
                        tracing::info!("yt-dlp : {}", l.trim());
                    }
                }
                Err(e) => tracing::warn!("yt-dlp : mise à jour impossible ({e})"),
            }
        }
        std::thread::sleep(Duration::from_secs(24 * 3600));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pages() {
        assert!(is_page("https://www.youtube.com/watch?v=abc"));
        assert!(is_page("https://youtu.be/abc"));
        assert!(is_page("https://www.youtube.com/@chaine/live"));
        assert!(!is_page("https://notyoutube.com/x"));
        assert!(!is_page("https://cdn.example/live/index.m3u8"));
        assert!(!is_page("srt://youtube.com:9000"));
    }

    #[test]
    fn settings() {
        assert!(youtube_args(&Youtube::default()).is_empty());
        let y =
            Youtube { client: "tv".into(), po_token: "ABC".into(), visitor_data: "V1".into(), proxy: "socks5://10.0.0.1:1080".into(), ..Default::default() };
        assert_eq!(
            youtube_args(&y),
            ["--extractor-args", "youtube:player_client=tv;po_token=web.gvs+ABC;visitor_data=V1", "--proxy", "socks5://10.0.0.1:1080"]
        );
        let mut shown = y.clone();
        shown.mask("**");
        assert_eq!((shown.po_token.as_str(), shown.proxy.as_str(), shown.cookies.as_str()), ("**", "**", ""));
        shown.keep(&y, "**");
        assert_eq!(shown, y);
    }

    #[test]
    fn sources() {
        let live = json!({"live_status": "is_live", "url": "https://h/master.m3u8", "http_headers": {"User-Agent": "UA", "Referer": "https://r/"}});
        assert_eq!(
            source(&live),
            Ok(Source::Direct { url: "https://h/master.m3u8".into(), user_agent: "UA".into(), headers: "Referer: https://r/\r\n".into() })
        );
        let (pre, url) = input(&source(&live).unwrap());
        assert_eq!((pre.join(" "), url.as_str()), ("-user_agent UA -headers Referer: https://r/\r\n".into(), "https://h/master.m3u8"));
        let apart = json!({"live_status": "is_live", "requested_formats": [{"url": "a"}, {"url": "b"}]});
        assert_eq!(source(&apart), Ok(Source::Piped));
        assert_eq!(input(&Source::Piped).1, "pipe:0");
        assert_eq!(source(&json!({"live_status": "is_upcoming"})).unwrap_err(), "the live has not started");
        assert_eq!(source(&json!({"live_status": "was_live"})).unwrap_err(), "the live is over");
        assert_eq!(source(&json!({"live_status": "not_live"})).unwrap_err(), "this page is not a live");
    }

    #[test]
    fn reasons() {
        assert_eq!(reason("ERROR: [youtube] abc: This live event will begin in 2 hours."), "the live has not started");
        assert_eq!(reason("ERROR: [youtube:tab] @chan: The channel is not currently live"), "this page is not a live");
        assert_eq!(reason("ERROR: Unsupported URL: https://example.com/"), "this address is not supported");
        assert_eq!(reason("ERROR: [youtube] abc: Sign in to confirm you’re not a bot. Use --cookies"), BOT);
        assert_eq!(reason("ERROR: [x] 1: Something odd happened"), "Something odd happened");
    }
}
