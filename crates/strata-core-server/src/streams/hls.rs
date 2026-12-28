//! Les variantes d'un flux HLS reçu : un master playlist en propose plusieurs (débits,
//! définitions). ffmpeg en fait un programme par variante, dans l'ordre du playlist ; on lit le
//! playlist pour les montrer et choisir (par défaut : celle au plus haut débit).

use serde::Serialize;
use std::time::Duration;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    /// Son rang dans le playlist (le programme ffmpeg).
    pub index: usize,
    /// Débit annoncé (bit/s).
    pub bandwidth: u64,
    pub resolution: Option<String>,
    pub frame_rate: Option<f64>,
    pub codecs: Option<String>,
    pub name: Option<String>,
}

/// Une valeur d'attribut de `#EXT-X-STREAM-INF:` (`BANDWIDTH=…`, `RESOLUTION=…`, `CODECS="…"`).
fn attr(line: &str, key: &str) -> Option<String> {
    let mut rest = line;
    while let Some(i) = rest.find(key) {
        let before = rest[..i].chars().last();
        let after = &rest[i + key.len()..];
        if (before.is_none() || before == Some(',') || before == Some(':')) && after.starts_with('=') {
            let v = &after[1..];
            return Some(if let Some(q) = v.strip_prefix('"') {
                q.split('"').next().unwrap_or("").to_string()
            } else {
                v.split(',').next().unwrap_or("").to_string()
            });
        }
        rest = after;
    }
    None
}

/// Les variantes d'un master playlist (vide : un playlist simple, sans variantes).
pub fn parse(text: &str) -> Vec<Variant> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(inf) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            out.push(Variant {
                index: out.len(),
                bandwidth: attr(inf, "BANDWIDTH").and_then(|v| v.parse().ok()).unwrap_or(0),
                resolution: attr(inf, "RESOLUTION"),
                frame_rate: attr(inf, "FRAME-RATE").and_then(|v| v.parse().ok()),
                codecs: attr(inf, "CODECS"),
                name: attr(inf, "NAME"),
            });
        }
    }
    out
}

/// Lit le playlist à `url` (5 s au plus), par le relais `via` s'il y en a un (Strata Gate).
pub fn variants(url: &str, via: &str) -> Result<Vec<Variant>, String> {
    let proxy = if via.is_empty() { ureq::Proxy::try_from_env() } else { Some(ureq::Proxy::new(via).map_err(|e| e.to_string())?) };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(proxy)
        .timeout_global(Some(Duration::from_secs(5)))
        .user_agent(format!("strata-core/{}", strata_core::VERSION))
        .build()
        .into();
    let res = agent.get(url).call().map_err(|e| e.to_string())?;
    let body = res.into_body().with_config().limit(2 << 20).read_to_string().map_err(|e| e.to_string())?;
    if !body.trim_start().starts_with("#EXTM3U") {
        return Err("not an HLS playlist".into());
    }
    Ok(parse(&body))
}

/// La variante à prendre : celle choisie (son rang) si elle existe, sinon celle au plus haut débit.
pub fn pick(list: &[Variant], wanted: &str) -> Option<usize> {
    if list.is_empty() {
        return None;
    }
    if let Ok(i) = wanted.trim().parse::<usize>() {
        if i < list.len() {
            return Some(i);
        }
    }
    list.iter().max_by_key(|v| v.bandwidth).map(|v| v.index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_master_playlist() {
        let m = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"avc1.4d401e,mp4a.40.2\"\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,AVERAGE-BANDWIDTH=4500000,RESOLUTION=1920x1080,FRAME-RATE=25.000,NAME=\"HD\"\nhd/index.m3u8\n";
        let v = parse(m);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].bandwidth, v[0].resolution.as_deref(), v[0].codecs.as_deref()), (800_000, Some("640x360"), Some("avc1.4d401e,mp4a.40.2")));
        // AVERAGE-BANDWIDTH ne se prend pas pour BANDWIDTH.
        assert_eq!((v[1].bandwidth, v[1].frame_rate, v[1].name.as_deref()), (5_000_000, Some(25.0), Some("HD")));
        assert_eq!(pick(&v, ""), Some(1));
        assert_eq!(pick(&v, "0"), Some(0));
        assert_eq!(pick(&v, "7"), Some(1));
        assert!(parse("#EXTM3U\n#EXTINF:2,\nseg0.ts\n").is_empty());
    }
}
