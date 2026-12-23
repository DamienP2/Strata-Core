//! Ce que coûte une source active, estimé avant de l'activer (le garde-fou) : les cœurs pris pour
//! la recevoir et l'écrire en MXL, la mémoire, le débit écrit en MXL. D'après son genre, son
//! format (connu s'il tourne, sinon 1080p50) et ses plafonds.
use serde::Serialize;

use super::{meta::Limits, Source};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    /// Cœurs (1,0 = un cœur entier).
    pub cores: f32,
    /// Mo.
    pub memory_mb: u32,
    /// Mb/s écrits en MXL (l'image en v210, le son).
    pub mxl_mbps: f32,
    /// Le format d'après lequel c'est estimé (« 1080i50 »).
    pub format: String,
}

/// La hauteur et la cadence (images par seconde) d'un nom de format (« 1080i50 », « 720p59.94 »).
pub fn parse_format(f: &str) -> Option<(u32, f32)> {
    let i = f.find(['p', 'i'])?;
    let h: u32 = f[..i].parse().ok()?;
    let mut fps: f32 = f[i + 1..].split(|c: char| !(c.is_ascii_digit() || c == '.')).next()?.parse().ok()?;
    // Entrelacé : « 1080i50 » est 25 images entières par seconde.
    if &f[i..=i] == "i" {
        fps /= 2.0;
    }
    (h > 0 && fps > 0.0).then_some((h, fps))
}

/// Le coût d'une source à ce format (ou 1080p50), sous ces plafonds. `gpu` : un GPU décode.
pub fn estimate(src: &Source, format: Option<&str>, limits: &Limits, gpu: bool) -> Cost {
    let (mut h, mut fps) = format.and_then(parse_format).unwrap_or((1080, 50.0));
    if limits.max_height > 0 && h > limits.max_height {
        h = limits.max_height;
    }
    if limits.max_fps > 0 {
        while fps > limits.max_fps as f32 + 0.01 {
            fps /= 2.0;
        }
    }
    let w = (h as f32 * 16.0 / 9.0).round();
    let video = src.video.is_some();
    // Le débit de pixels, rapporté à du 1080p25.
    let r = if video { w * h as f32 * fps / (1920.0 * 1080.0 * 25.0) } else { 0.0 };
    let (mut cores, memory) = match src.kind {
        "sdi" => (0.06 * r, 48.0 * r + 16.0),
        "2110" => (0.12 * r, 64.0 * r + 16.0),
        "stream" => {
            let decode_on_gpu = gpu && limits.decode != "cpu";
            (if decode_on_gpu { 0.12 } else { 0.6 } * r + 0.05, 160.0 * r.max(0.25) + 60.0)
        }
        "ndi" if limits.bandwidth == "low" => (0.08 + 0.02 * r, 48.0),
        "ndi" => (0.5 * r, 96.0 * r + 16.0),
        "pattern" => (0.12 * r, 48.0 * r + 16.0),
        "audio" => (0.03, 8.0),
        _ => (0.0, 0.0),
    };
    if limits.threads > 0 {
        cores = cores.min(limits.threads as f32);
    }
    let mxl = if video { w * h as f32 * fps * 64.0 / 3.0 / 1e6 } else { 0.0 } + if src.audio.is_empty() { 0.0 } else { 3.1 };
    let format = if video { format!("{h}p{}", (fps * 100.0).round() / 100.0) } else { String::new() };
    Cost { cores: (cores * 100.0).round() / 100.0, memory_mb: memory.round() as u32, mxl_mbps: (mxl * 10.0).round() / 10.0, format }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(kind: &'static str) -> Source {
        Source {
            key: "k".into(),
            label: String::new(),
            name: String::new(),
            logo: None,
            kind,
            way: "in",
            video: Some("v".into()),
            audio: vec!["a".into()],
            data: None,
            enabled: true,
            relay: None,
            raw: None,
            proxy: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        }
    }

    #[test]
    fn formats_are_read_as_whole_pictures_per_second() {
        assert_eq!(parse_format("1080i50"), Some((1080, 25.0)));
        assert_eq!(parse_format("720p59.94"), Some((720, 59.94)));
        assert_eq!(parse_format("2160p25"), Some((2160, 25.0)));
        assert_eq!(parse_format("audio"), None);
    }

    #[test]
    fn limits_and_the_gpu_lower_the_cost() {
        let full = estimate(&src("stream"), Some("2160p50"), &Limits::default(), false);
        let capped = estimate(&src("stream"), Some("2160p50"), &Limits { max_height: 1080, max_fps: 25, ..Default::default() }, false);
        let gpu = estimate(&src("stream"), Some("2160p50"), &Limits::default(), true);
        assert!(capped.cores < full.cores / 4.0 && gpu.cores < full.cores / 3.0);
        let ndi = estimate(&src("ndi"), Some("1080p50"), &Limits::default(), false);
        let low = estimate(&src("ndi"), Some("1080p50"), &Limits { bandwidth: "low".into(), ..Default::default() }, false);
        assert!(low.cores < ndi.cores / 4.0);
        assert!((estimate(&src("sdi"), Some("1080p25"), &Limits::default(), false).mxl_mbps - 1109.0).abs() < 5.0);
    }
}
