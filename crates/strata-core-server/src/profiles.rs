//! Les profils de fichiers (Production › Profils) : des réglages nommés de fichiers vidéo, son et
//! image, faits une fois dans le Core et choisis par les plugins (un champ `profile` de leurs
//! réglages). Chaque profil est donné aux plugins avec son extension et ses arguments ffmpeg
//! (`runtime().profiles`).
use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    routing::{get, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    state::Shared,
};

pub const KINDS: [&str; 3] = ["video", "audio", "image"];
pub const VIDEO_CODECS: [&str; 8] = ["H.264", "H.265", "ProRes 422", "ProRes 422 HQ", "DNxHD", "DNxHR HQ", "XDCAM HD422", "JPEG XS"];
pub const VIDEO_BOXES: [&str; 4] = ["MXF OP1a", "MOV", "MP4", "TS"];
pub const SIZES: [&str; 4] = ["3840×2160", "1920×1080", "1280×720", "1024×576"];
pub const RATES: [&str; 6] = ["25p", "50i", "50p", "29.97p", "59.94i", "59.94p"];
pub const AUDIO_CODECS: [&str; 5] = ["PCM 24 bits", "PCM 16 bits", "AAC", "MP3", "Opus"];
pub const AUDIO_BOXES: [&str; 4] = ["WAV", "BWF", "MP4", "MXF"];
pub const HZ: [u32; 2] = [48_000, 44_100];
pub const CHANNELS: [u32; 4] = [2, 4, 8, 16];
pub const IMAGES: [&str; 3] = ["JPEG", "PNG", "WebP"];

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// `video`, `audio` ou `image`.
    pub kind: String,
    /// Vidéo et son.
    pub codec: String,
    /// Débit : Mb/s pour la vidéo, kb/s pour le son.
    pub rate: u32,
    /// `CBR` ou `VBR`.
    pub mode: String,
    pub container: String,
    /// Vidéo : « 1920×1080 », « 50i », GOP en images, le profil de son.
    pub size: String,
    pub fps: String,
    pub gop: u32,
    pub audio: String,
    /// Son : fréquence (Hz) et canaux.
    pub hz: u32,
    pub channels: u32,
    /// Image : format, qualité (10 à 100), plus grand côté (px).
    pub format: String,
    pub quality: u32,
    pub max: u32,
}

fn path_of(data_dir: &Path) -> PathBuf {
    data_dir.join("profiles.json")
}

#[allow(clippy::too_many_arguments)]
fn v(id: &str, name: &str, codec: &str, rate: u32, mode: &str, container: &str, size: &str, fps: &str, gop: u32, audio: &str) -> Profile {
    Profile {
        id: id.into(),
        name: name.into(),
        kind: "video".into(),
        codec: codec.into(),
        rate,
        mode: mode.into(),
        container: container.into(),
        size: size.into(),
        fps: fps.into(),
        gop,
        audio: audio.into(),
        ..Default::default()
    }
}

fn a(id: &str, name: &str, codec: &str, rate: u32, container: &str, hz: u32, channels: u32) -> Profile {
    Profile {
        id: id.into(),
        name: name.into(),
        kind: "audio".into(),
        codec: codec.into(),
        rate,
        mode: "CBR".into(),
        container: container.into(),
        hz,
        channels,
        ..Default::default()
    }
}

fn i(id: &str, name: &str, format: &str, quality: u32, max: u32) -> Profile {
    Profile { id: id.into(), name: name.into(), kind: "image".into(), format: format.into(), quality, max, ..Default::default() }
}

/// Les profils d'un serveur neuf.
pub fn defaults() -> Vec<Profile> {
    vec![
        v("antenne-hd", "Antenne HD", "XDCAM HD422", 50, "CBR", "MXF OP1a", "1920×1080", "50i", 12, "antenne-8"),
        v("montage", "Montage", "ProRes 422 HQ", 220, "VBR", "MOV", "1920×1080", "50i", 1, "antenne-8"),
        v("web", "Web", "H.264", 8, "VBR", "MP4", "1920×1080", "25p", 50, "web-stereo"),
        a("antenne-8", "Antenne 8 pistes", "PCM 24 bits", 9216, "MXF", 48_000, 8),
        a("web-stereo", "Web stéréo", "AAC", 192, "MP4", 48_000, 2),
        i("vignette", "Vignette", "JPEG", 80, 640),
        i("capture", "Capture pleine", "PNG", 100, 1920),
    ]
}

pub fn load(data_dir: &Path) -> Vec<Profile> {
    strata_core::files::read_json(&path_of(data_dir)).unwrap_or_else(defaults)
}

fn save(data_dir: &Path, all: &[Profile]) -> Result<(), String> {
    strata_core::files::write_json(&path_of(data_dir), &all, true).map_err(|e| format!("cannot save the profiles: {e}"))
}

impl Profile {
    /// Les valeurs hors des listes ramenées aux premières ; le nom gardé.
    pub fn validate(&mut self) -> Result<(), String> {
        self.name = self.name.trim().chars().take(80).collect();
        if self.name.is_empty() {
            return Err("a name is needed".into());
        }
        let pick = |v: &str, l: &[&str]| if l.contains(&v) { v.to_string() } else { l[0].to_string() };
        match self.kind.as_str() {
            "video" => {
                self.codec = pick(&self.codec, &VIDEO_CODECS);
                self.container = pick(&self.container, &VIDEO_BOXES);
                self.size = pick(&self.size, &SIZES);
                self.fps = pick(&self.fps, &RATES);
                self.mode = pick(&self.mode, &["CBR", "VBR"]);
                self.rate = self.rate.clamp(1, 2000);
                self.gop = self.gop.clamp(1, 600);
            }
            "audio" => {
                self.codec = pick(&self.codec, &AUDIO_CODECS);
                self.container = pick(&self.container, &AUDIO_BOXES);
                self.mode = pick(&self.mode, &["CBR", "VBR"]);
                self.rate = self.rate.clamp(32, 50_000);
                if !HZ.contains(&self.hz) {
                    self.hz = HZ[0];
                }
                if !CHANNELS.contains(&self.channels) {
                    self.channels = CHANNELS[0];
                }
            }
            "image" => {
                self.format = pick(&self.format, &IMAGES);
                self.quality = self.quality.clamp(10, 100);
                self.max = self.max.clamp(16, 8192);
            }
            _ => return Err("the kind is video, audio or image".into()),
        }
        Ok(())
    }

    /// « XDCAM HD422 · 50 Mb/s · CBR · MXF OP1a »
    pub fn summary(&self) -> String {
        match self.kind.as_str() {
            "video" => format!("{} · {} Mb/s · {} · {}", self.codec, self.rate, self.mode, self.container),
            "audio" => format!("{} · {} · {} can. · {}", self.codec, kbps(self.rate), self.channels, self.container),
            _ if self.format == "PNG" => format!("PNG · {} px", self.max),
            _ => format!("{} · {} % · {} px", self.format, self.quality, self.max),
        }
    }

    /// L'extension du fichier.
    pub fn ext(&self) -> &'static str {
        match (self.kind.as_str(), self.container.as_str(), self.format.as_str()) {
            ("video", "MXF OP1a", _) | ("audio", "MXF", _) => "mxf",
            ("video", "MOV", _) => "mov",
            ("video", "TS", _) => "ts",
            ("video", _, _) | ("audio", "MP4", _) => "mp4",
            ("audio", _, _) => "wav",
            (_, _, "PNG") => "png",
            (_, _, "WebP") => "webp",
            _ => "jpg",
        }
    }

    /// Les arguments ffmpeg de sortie (codecs, format), sans le fichier ; une vidéo prend le son de
    /// son profil de son (`audio`), sinon de la stéréo AAC.
    pub fn ffmpeg(&self, all: &[Profile]) -> Vec<String> {
        let mut o: Vec<String> = Vec::new();
        let mut push = |a: &[&str]| o.extend(a.iter().map(|s| s.to_string()));
        match self.kind.as_str() {
            "video" => {
                let (w, h) = self.size.split_once('×').unwrap_or(("1920", "1080"));
                let interlaced = self.fps.ends_with('i');
                let rate = match self.fps.trim_end_matches(['i', 'p']) {
                    "50" if interlaced => "25",
                    "59.94" if interlaced => "30000/1001",
                    "29.97" => "30000/1001",
                    "59.94" => "60000/1001",
                    r => r,
                }
                .to_string();
                let b = format!("{}M", self.rate);
                let gop = self.gop.to_string();
                let mut vf = format!("scale={w}:{h}");
                if interlaced {
                    vf.push_str(":interl=1");
                }
                push(&["-vf", &vf, "-r", &rate]);
                match self.codec.as_str() {
                    "H.264" | "H.265" => {
                        let lib = if self.codec == "H.264" { "libx264" } else { "libx265" };
                        push(&["-c:v", lib, "-preset", "fast", "-pix_fmt", "yuv420p", "-g", &gop, "-b:v", &b]);
                        if self.mode == "CBR" {
                            push(&["-minrate", &b, "-maxrate", &b, "-bufsize", &format!("{}M", self.rate * 2)]);
                        } else {
                            push(&["-maxrate", &format!("{}M", self.rate * 3 / 2), "-bufsize", &format!("{}M", self.rate * 2)]);
                        }
                        if interlaced {
                            push(&["-flags", "+ildct+ilme", "-top", "1"]);
                        }
                    }
                    "ProRes 422" | "ProRes 422 HQ" => {
                        push(&["-c:v", "prores_ks", "-profile:v", if self.codec == "ProRes 422" { "2" } else { "3" }, "-pix_fmt", "yuv422p10le"]);
                        if interlaced {
                            push(&["-flags", "+ildct+ilme", "-top", "1"]);
                        }
                    }
                    "DNxHD" => push(&["-c:v", "dnxhd", "-b:v", &b, "-pix_fmt", "yuv422p"]),
                    "DNxHR HQ" => push(&["-c:v", "dnxhd", "-profile:v", "dnxhr_hq", "-pix_fmt", "yuv422p"]),
                    "XDCAM HD422" => {
                        push(&[
                            "-c:v",
                            "mpeg2video",
                            "-pix_fmt",
                            "yuv422p",
                            "-g",
                            &gop,
                            "-b:v",
                            &b,
                            "-minrate",
                            &b,
                            "-maxrate",
                            &b,
                            "-bufsize",
                            "17825792",
                            "-rc_init_occupancy",
                            "17825792",
                            "-sc_threshold",
                            "1000000000",
                            "-bf",
                            "2",
                        ]);
                        if interlaced {
                            push(&["-flags", "+ildct+ilme", "-top", "1"]);
                        }
                    }
                    _ => push(&["-c:v", "libsvtjpegxs", "-b:v", &b]),
                }
                match all.iter().find(|p| p.kind == "audio" && p.id == self.audio) {
                    Some(a) => o.extend(a.audio_args()),
                    None => o.extend(["-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2"].map(String::from)),
                }
                match self.container.as_str() {
                    "MXF OP1a" => o.extend(["-f", "mxf"].map(String::from)),
                    "MOV" => o.extend(["-f", "mov"].map(String::from)),
                    "TS" => o.extend(["-f", "mpegts"].map(String::from)),
                    _ => o.extend(["-movflags", "+faststart", "-f", "mp4"].map(String::from)),
                }
            }
            "audio" => {
                o.push("-vn".into());
                o.extend(self.audio_args());
                o.extend(
                    match self.container.as_str() {
                        "MXF" => ["-f", "mxf"],
                        "MP4" => ["-f", "mp4"],
                        _ => ["-f", "wav"],
                    }
                    .map(String::from),
                );
            }
            _ => {
                let m = self.max.to_string();
                let vf = format!("scale='if(gte(iw,ih),min({m},iw),-2)':'if(gte(iw,ih),-2,min({m},ih))'");
                push(&["-frames:v", "1", "-vf", &vf]);
                match self.format.as_str() {
                    "PNG" => push(&["-c:v", "png", "-f", "image2"]),
                    "WebP" => push(&["-c:v", "libwebp", "-quality", &self.quality.to_string(), "-f", "webp"]),
                    _ => {
                        // 100 % → 2, 10 % → 31 (l'échelle de mjpeg).
                        let q = 31 - (self.quality.clamp(10, 100) - 10) * 29 / 90;
                        push(&["-c:v", "mjpeg", "-q:v", &q.to_string(), "-pix_fmt", "yuvj420p", "-f", "image2"]);
                    }
                }
            }
        }
        o
    }

    fn audio_args(&self) -> Vec<String> {
        let mut o: Vec<String> = match self.codec.as_str() {
            "PCM 24 bits" => vec!["-c:a".into(), "pcm_s24le".into()],
            "PCM 16 bits" => vec!["-c:a".into(), "pcm_s16le".into()],
            c => {
                let lib = match c {
                    "MP3" => "libmp3lame",
                    "Opus" => "libopus",
                    _ => "aac",
                };
                vec!["-c:a".into(), lib.into(), "-b:a".into(), format!("{}k", self.rate)]
            }
        };
        o.extend(["-ar".into(), self.hz.max(8000).to_string(), "-ac".into(), self.channels.max(1).to_string()]);
        o
    }

    /// Ce que reçoivent les plugins : le profil, son extension et ses arguments ffmpeg.
    pub fn for_apps(&self, all: &[Profile]) -> Value {
        let mut v = json!(self);
        v["summary"] = json!(self.summary());
        v["ext"] = json!(self.ext());
        v["ffmpeg"] = json!(self.ffmpeg(all));
        v
    }
}

fn kbps(v: u32) -> String {
    if v >= 1000 {
        let m = f64::from(v) / 1000.0;
        format!("{} Mb/s", (m * 100.0).round() / 100.0)
    } else {
        format!("{v} kb/s")
    }
}

/// Les profils pour les plugins (`runtime().profiles`).
pub fn for_apps(data_dir: &Path) -> Value {
    let all = load(data_dir);
    Value::Array(all.iter().map(|p| p.for_apps(&all)).collect())
}

// ---------- Le champ `profile` des réglages des plugins ----------

/// Les champs `profile` (`kind` : video, audio ou image) d'une réponse de réglages deviennent des
/// listes des profils de ce type ; de même les colonnes `profile` des champs `list`.
pub fn expand_fields(v: &mut Value, all: &[Profile]) {
    let options = |kind: &str| -> Value {
        Value::Array(all.iter().filter(|p| p.kind == kind).map(|p| json!({ "value": p.id, "label": p.name, "hint": p.summary() })).collect())
    };
    let fix = |f: &mut Value| {
        if f["type"] == "profile" {
            let kind = f["kind"].as_str().unwrap_or("video").to_string();
            f["type"] = json!("select");
            f["profile"] = json!(kind);
            f["options"] = options(&kind);
        }
    };
    let Some(sections) = v["sections"].as_array_mut() else { return };
    for s in sections {
        for c in s["cards"].as_array_mut().into_iter().flatten() {
            for f in c["fields"].as_array_mut().into_iter().flatten() {
                fix(f);
                for col in f["columns"].as_array_mut().into_iter().flatten() {
                    fix(col);
                }
            }
        }
    }
}

/// Les profils choisis dans une réponse de réglages (déjà étendue ou non).
pub fn used_in(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let is_profile = |f: &Value| f["type"] == "profile" || f.get("profile").is_some_and(|p| p.is_string());
    for s in v["sections"].as_array().into_iter().flatten() {
        for c in s["cards"].as_array().into_iter().flatten() {
            for f in c["fields"].as_array().into_iter().flatten() {
                if is_profile(f) {
                    if let Some(x) = f["value"].as_str().filter(|x| !x.is_empty()) {
                        out.push(x.to_string());
                    }
                }
                for col in f["columns"].as_array().into_iter().flatten().filter(|c| is_profile(c)) {
                    let key = col["key"].as_str().unwrap_or_default();
                    for row in f["value"].as_array().into_iter().flatten() {
                        if let Some(x) = row[key].as_str().filter(|x| !x.is_empty()) {
                            out.push(x.to_string());
                        }
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// ---------- API (administrateurs) ----------

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/profiles", get(list).post(create)).route("/api/profiles/{id}", put(update).delete(remove))
}

static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Qui se sert de chaque profil : les réglages des plugins lancés, lus chez eux.
fn usage(s: &Shared, who: &crate::access::Who) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let running = s.supervisor.running();
    for a in s.apps.list() {
        if a.manifest.settings.is_none() || (a.manifest.run.is_some() && !running.contains(&a.manifest.id)) {
            continue;
        }
        if let Ok((st, v)) = crate::appconf::ask_settings(&a, who) {
            if st < 400 {
                for id in used_in(&v) {
                    out.push((id, a.manifest.id.clone(), a.manifest.name.clone()));
                }
            }
        }
    }
    out
}

async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = crate::access::Who::of(&s, &me);
    let s2 = s.clone();
    let used = blocking(move || usage(&s2, &who)).await?;
    let all = load(&s.data_dir);
    let profiles: Vec<Value> = all
        .iter()
        .map(|p| {
            let mut v = json!(p);
            v["summary"] = json!(p.summary());
            v["usedBy"] = Value::Array(used.iter().filter(|u| u.0 == p.id).map(|u| json!({ "id": u.1, "name": u.2 })).collect());
            // Un profil de son pris par un profil vidéo.
            if p.kind == "audio" {
                for x in all.iter().filter(|x| x.kind == "video" && x.audio == p.id) {
                    v["usedBy"].as_array_mut().unwrap().push(json!({ "id": format!("profile:{}", x.id), "name": x.name, "profile": true }));
                }
            }
            v
        })
        .collect();
    Ok(Json(json!({
        "profiles": profiles,
        "options": {
            "videoCodecs": VIDEO_CODECS, "videoBoxes": VIDEO_BOXES, "sizes": SIZES, "rates": RATES,
            "audioCodecs": AUDIO_CODECS, "audioBoxes": AUDIO_BOXES, "hz": HZ, "channels": CHANNELS, "images": IMAGES,
        },
    })))
}

/// Un identifiant lisible tiré du nom, unique.
fn new_id(name: &str, all: &[Profile]) -> String {
    let base: String = name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if base.is_empty() { "profil".to_string() } else { base.chars().take(40).collect() };
    let mut id = base.clone();
    let mut n = 2;
    while all.iter().any(|p| p.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

fn changed(s: &Shared) {
    // Les plugins relisent leur runtime (les profils en font partie).
    for a in s.apps.list() {
        crate::appconf::notify(s, &a.manifest.id);
    }
}

async fn create(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut p): Json<Profile>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    p.validate().map_err(bad)?;
    let _w = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(&s.data_dir);
    p.id = new_id(&p.name, &all);
    all.push(p.clone());
    save(&s.data_dir, &all).map_err(bad)?;
    tracing::info!("{} ajoute le profil {} {}", me.username, if p.kind == "video" { "vidéo" } else { p.kind.as_str() }, p.name);
    changed(&s);
    Ok(Json(json!(p)))
}

async fn update(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(mut p): Json<Profile>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let _w = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(&s.data_dir);
    let i = all.iter().position(|x| x.id == id).ok_or((StatusCode::NOT_FOUND, "no such profile".to_string()))?;
    p.id = id;
    p.kind = all[i].kind.clone();
    p.validate().map_err(bad)?;
    all[i] = p.clone();
    save(&s.data_dir, &all).map_err(bad)?;
    tracing::info!("{} change le profil {}", me.username, p.name);
    changed(&s);
    Ok(Json(json!(p)))
}

async fn remove(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = crate::access::Who::of(&s, &me);
    let s2 = s.clone();
    let used = blocking(move || usage(&s2, &who)).await?;
    let _w = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(&s.data_dir);
    if used.iter().any(|u| u.0 == id) || all.iter().any(|x| x.kind == "video" && x.audio == id) {
        return Err(bad("this profile is in use"));
    }
    let before = all.len();
    all.retain(|x| x.id != id);
    if all.len() == before {
        return Err((StatusCode::NOT_FOUND, "no such profile".into()));
    }
    save(&s.data_dir, &all).map_err(bad)?;
    tracing::info!("{} supprime le profil {id}", me.username);
    changed(&s);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_give_ffmpeg_args() {
        let all = defaults();
        for p in &all {
            let mut q = p.clone();
            q.validate().unwrap();
            assert_eq!(&q, p, "{}", p.name);
            assert!(!p.ffmpeg(&all).is_empty());
        }
        let hd = &all[0];
        let a = hd.ffmpeg(&all).join(" ");
        assert!(a.contains("-c:v mpeg2video") && a.contains("-b:v 50M") && a.contains("-r 25") && a.contains("+ildct+ilme"), "{a}");
        assert!(a.contains("-c:a pcm_s24le -ar 48000 -ac 8") && a.ends_with("-f mxf"), "{a}");
        assert_eq!(hd.ext(), "mxf");
        assert_eq!(hd.summary(), "XDCAM HD422 · 50 Mb/s · CBR · MXF OP1a");
        let web = all.iter().find(|p| p.id == "web").unwrap().ffmpeg(&all).join(" ");
        assert!(web.contains("libx264") && web.contains("-c:a aac -b:a 192k") && web.contains("+faststart"), "{web}");
        let jpg = all.iter().find(|p| p.id == "vignette").unwrap().ffmpeg(&all).join(" ");
        assert!(jpg.contains("-c:v mjpeg -q:v 9"), "{jpg}");
    }

    #[test]
    fn bad_values_are_brought_back() {
        let mut p = Profile { name: "  x ".into(), kind: "video".into(), codec: "zz".into(), rate: 0, ..Default::default() };
        p.validate().unwrap();
        assert_eq!((p.name.as_str(), p.codec.as_str(), p.rate, p.container.as_str()), ("x", "H.264", 1, "MXF OP1a"));
        assert!(Profile { name: "y".into(), kind: "other".into(), ..Default::default() }.validate().is_err());
        assert!(Profile { kind: "image".into(), ..Default::default() }.validate().is_err());
    }

    #[test]
    fn profile_fields_become_selects_and_tell_their_use() {
        let all = defaults();
        let mut v = json!({"sections": [{"cards": [{"fields": [
            {"key": "rec", "type": "profile", "kind": "video", "value": "montage"},
            {"key": "rows", "type": "list", "columns": [{"key": "p", "type": "profile", "kind": "image"}], "value": [{"p": "vignette"}, {"p": ""}]}
        ]}]}]});
        assert_eq!(used_in(&v), vec!["montage", "vignette"]);
        expand_fields(&mut v, &all);
        let f = &v["sections"][0]["cards"][0]["fields"];
        assert_eq!(f[0]["type"], "select");
        assert_eq!(f[0]["options"].as_array().unwrap().len(), 3);
        assert_eq!(f[1]["columns"][0]["options"].as_array().unwrap().len(), 2);
        assert_eq!(used_in(&v), vec!["montage", "vignette"], "still found once expanded");
    }

    #[test]
    fn ids_from_names() {
        let all = defaults();
        assert_eq!(new_id("Antenne HD", &all), "antenne-hd-2");
        assert_eq!(new_id("Été 4K", &all), "ete-4k");
        assert_eq!(new_id("***", &all), "profil");
    }
}
