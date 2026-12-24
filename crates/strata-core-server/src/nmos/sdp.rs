//! Les fichiers SDP des flux ST 2110 : faits pour nos émetteurs (le `transportfile` d'IS-05),
//! lus quand un contrôleur branche un de nos récepteurs (`transport_file` du PATCH).
use std::net::Ipv4Addr;

/// Une vidéo : largeur, hauteur, images par seconde (n/d), entrelacée.
pub type VideoFormat = (u32, u32, (u32, u32), bool);

/// Une patte d'un flux (une par réseau en 2022-7).
#[derive(Debug, Clone, PartialEq)]
pub struct SdpLeg {
    pub group: Ipv4Addr,
    pub port: u16,
    /// L'adresse de l'émetteur (`a=source-filter`), ou celle d'origine (`o=`).
    pub source: Option<Ipv4Addr>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Media {
    Video(VideoFormat),
    /// Canaux, bits (24 ou 16), durée d'un paquet en µs.
    Audio {
        channels: u16,
        bits: u8,
        ptime_us: u32,
    },
    /// Vidéo JPEG XS (ST 2110-22) : le format, et les bits par pixel (d'après `b=AS`, 0 sans).
    JpegXs(VideoFormat, f32),
    /// Données annexes (ST 2110-40) : la cadence vidéo, si le SDP la donne, et entrelacée.
    Data {
        rate: Option<(u32, u32)>,
        interlaced: bool,
    },
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sdp {
    pub legs: Vec<SdpLeg>,
    pub media: Media,
    pub payload_type: u8,
}

/// Ce qu'il faut pour écrire le SDP d'un émetteur.
pub struct SenderSdp<'a> {
    pub name: &'a str,
    pub session: u64,
    pub version: u64,
    /// Par patte : le groupe, le port, l'adresse du port média qui envoie.
    pub legs: Vec<(Ipv4Addr, u16, Ipv4Addr)>,
    pub media: Media,
    pub payload_type: u8,
    /// `a=ts-refclk` : `ptp=IEEE1588-2008:…` ou `localmac=…`.
    pub refclk: String,
    /// Le cadencement de la vidéo (ST 2110-21) : `2110TPN`, `2110TPNL` ou `2110TPW`.
    pub tp: &'static str,
    /// IPMX (VSF TR-10-1 § 10.1) : « IPMX » dans le `a=fmtp`.
    pub ipmx: bool,
}

/// « 25 », « 30000/1001 ».
fn rate_text((n, d): (u32, u32)) -> String {
    if d == 1 {
        n.to_string()
    } else {
        format!("{n}/{d}")
    }
}

/// L'ordre des canaux (ST 2110-30) : stéréo, mono, ou « indéfini » pour les autres.
fn channel_order(n: u16) -> String {
    match n {
        1 => "SMPTE2110.(M)".into(),
        2 => "SMPTE2110.(ST)".into(),
        n => format!("SMPTE2110.(U{n:02})"),
    }
}

/// La colorimétrie annoncée (ST 2110-20 § 7.5) : BT.601 pour la définition standard (576 et
/// 486 lignes), BT.709 au-delà (les pixels passent tels quels, rien ne les convertit).
pub fn colorimetry(height: u32) -> &'static str {
    if height <= 576 {
        "BT601"
    } else {
        "BT709"
    }
}

pub fn make(s: &SenderSdp) -> String {
    let origin = s.legs.first().map(|l| l.2).unwrap_or(Ipv4Addr::UNSPECIFIED);
    let mut out = format!("v=0\r\no=- {} {} IN IP4 {origin}\r\ns={}\r\nt=0 0\r\n", s.session, s.version, s.name.replace(['\r', '\n'], " "));
    let two = s.legs.len() == 2;
    if two {
        out.push_str("a=group:DUP primary secondary\r\n");
    }
    let pt = s.payload_type;
    let (tp, ipmx) = (s.tp, if s.ipmx { " IPMX;" } else { "" });
    for (i, (group, port, source)) in s.legs.iter().enumerate() {
        match &s.media {
            Media::Video((w, h, rate, interlaced)) => {
                out.push_str(&format!("m=video {port} RTP/AVP {pt}\r\nc=IN IP4 {group}/64\r\na=source-filter: incl IN IP4 {group} {source}\r\n"));
                out.push_str(&format!("a=rtpmap:{pt} raw/90000\r\n"));
                out.push_str(&format!(
                    "a=fmtp:{pt} sampling=YCbCr-4:2:2; width={w}; height={h}; exactframerate={}; depth=10; TCS=SDR; colorimetry={}; RANGE=NARROW; PM=2110BPM; SSN=ST2110-20:2017; TP={tp};{}{ipmx}\r\n",
                    rate_text(*rate),
                    colorimetry(*h),
                    if *interlaced { " interlace;" } else { "" }
                ));
            }
            Media::JpegXs((w, h, rate, interlaced), bpp) => {
                let kbps = jxs_kbps(*w, *h, *rate, *bpp);
                out.push_str(&format!(
                    "m=video {port} RTP/AVP {pt}\r\nc=IN IP4 {group}/64\r\nb=AS:{kbps}\r\na=source-filter: incl IN IP4 {group} {source}\r\n"
                ));
                out.push_str(&format!("a=rtpmap:{pt} jxsv/90000\r\n"));
                out.push_str(&format!(
                    "a=fmtp:{pt} packetmode=0; profile=Main422.10; level={}; sublevel={}; depth=10; width={w}; height={h}; exactframerate={}; sampling=YCbCr-4:2:2; colorimetry={}; TCS=SDR; RANGE=NARROW; SSN=ST2110-22:2019; TP={tp};{}{ipmx}\r\n",
                    jxs_level(*w, *h, *rate),
                    jxs_sublevel(*bpp),
                    rate_text(*rate),
                    colorimetry(*h),
                    if *interlaced { " interlace;" } else { "" }
                ));
            }
            Media::Audio { channels, bits, ptime_us } => {
                out.push_str(&format!("m=audio {port} RTP/AVP {pt}\r\nc=IN IP4 {group}/64\r\na=source-filter: incl IN IP4 {group} {source}\r\n"));
                out.push_str(&format!("a=rtpmap:{pt} L{bits}/48000/{channels}\r\n"));
                out.push_str(&format!("a=fmtp:{pt} channel-order={};{ipmx}\r\n", channel_order(*channels)));
                let ms = *ptime_us as f64 / 1000.0;
                out.push_str(&format!("a=ptime:{ms}\r\na=maxptime:{ms}\r\n"));
            }
            Media::Data { rate, interlaced } => {
                out.push_str(&format!("m=video {port} RTP/AVP {pt}\r\nc=IN IP4 {group}/64\r\na=source-filter: incl IN IP4 {group} {source}\r\n"));
                out.push_str(&format!("a=rtpmap:{pt} smpte291/90000\r\n"));
                let mut fmtp: Vec<String> = Vec::new();
                if let Some(r) = rate {
                    fmtp.push(format!("exactframerate={}", rate_text(*r)));
                }
                if *interlaced {
                    fmtp.push("interlace".into());
                }
                if s.ipmx {
                    fmtp.push("IPMX".into());
                }
                if !fmtp.is_empty() {
                    out.push_str(&format!("a=fmtp:{pt} {}\r\n", fmtp.join("; ")));
                }
            }
            Media::Other(_) => {}
        }
        out.push_str(&format!("a=ts-refclk:{}\r\na=mediaclk:direct=0\r\n", s.refclk));
        if two {
            out.push_str(if i == 0 { "a=mid:primary\r\n" } else { "a=mid:secondary\r\n" });
        }
    }
    out
}

/// Un texte de plusieurs essences (plusieurs SDP à la suite, ou un SDP à plusieurs médias) en un
/// SDP par essence. Les deux pattes d'une essence (`a=group:DUP`, RFC 7104) restent ensemble ;
/// sans ce groupe, deux vidéos le sont aussi (un flux n'en a qu'une).
pub fn split(text: &str) -> Vec<String> {
    let mut sessions: Vec<Vec<&str>> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.starts_with("v=") || sessions.is_empty() {
            sessions.push(Vec::new());
        }
        if let Some(s) = sessions.last_mut() {
            s.push(line);
        }
    }
    let mut out = Vec::new();
    for lines in sessions {
        let at = lines.iter().position(|l| l.starts_with("m=")).unwrap_or(lines.len());
        let (head, rest) = lines.split_at(at);
        let mut medias: Vec<Vec<&str>> = Vec::new();
        for l in rest {
            if l.starts_with("m=") {
                medias.push(Vec::new());
            }
            if let Some(m) = medias.last_mut() {
                m.push(l);
            }
        }
        let dup: Vec<Vec<&str>> = head.iter().filter_map(|l| l.strip_prefix("a=group:DUP ")).map(|g| g.split_whitespace().collect()).collect();
        let mid = |m: &[&str]| m.iter().find_map(|l| l.strip_prefix("a=mid:")).map(|x| x.trim().to_string());
        let encoding =
            |m: &[&str]| m.iter().find_map(|l| l.strip_prefix("a=rtpmap:")).and_then(|x| x.split_whitespace().nth(1)).unwrap_or("").to_ascii_lowercase();
        // La clé d'une essence : son groupe DUP, sa vidéo, ou elle seule.
        let key = |i: usize, m: &[&str]| {
            if let Some(g) = mid(m).and_then(|x| dup.iter().position(|g| g.contains(&x.as_str()))) {
                return format!("dup{g}");
            }
            let e = encoding(m);
            if dup.is_empty() && (e.starts_with("raw/") || e.starts_with("jxsv/")) {
                "video".into()
            } else {
                format!("m{i}")
            }
        };
        let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
        for (i, m) in medias.iter().enumerate() {
            let k = key(i, m);
            match groups.iter_mut().find(|g| g.0 == k) {
                Some(g) => g.1.extend(m),
                None => groups.push((k, m.clone())),
            }
        }
        out.extend(groups.into_iter().map(|(_, m)| [head, &m[..]].concat().join("\n")));
    }
    out
}

/// Lit le SDP d'un émetteur : ses pattes, et ce qu'il envoie.
pub fn parse(text: &str) -> Result<Sdp, String> {
    let mut origin: Option<Ipv4Addr> = None;
    let mut session_c: Option<Ipv4Addr> = None;
    // Par section m= : (genre, port, pt, c=, source-filter, rtpmap, fmtp, ptime)
    struct M {
        kind: String,
        port: u16,
        pt: u8,
        c: Option<Ipv4Addr>,
        source: Option<Ipv4Addr>,
        rtpmap: Option<String>,
        fmtp: Option<String>,
        ptime: Option<f64>,
        /// `b=AS` : le débit, en kb/s.
        kbps: Option<u64>,
    }
    let mut ms: Vec<M> = Vec::new();
    let ip = |s: &str| s.split('/').next().and_then(|a| a.trim().parse::<Ipv4Addr>().ok());
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "o" => origin = v.split_whitespace().nth(5).and_then(ip),
            "m" => {
                let p: Vec<&str> = v.split_whitespace().collect();
                if p.len() < 4 {
                    return Err(format!("bad SDP line m={v}"));
                }
                ms.push(M {
                    kind: p[0].to_string(),
                    port: p[1].split('/').next().and_then(|x| x.parse().ok()).ok_or(format!("bad SDP port in m={v}"))?,
                    pt: p[3].parse().map_err(|_| format!("bad SDP payload type in m={v}"))?,
                    c: None,
                    source: None,
                    rtpmap: None,
                    fmtp: None,
                    ptime: None,
                    kbps: None,
                })
            }
            "c" => {
                let a = v.split_whitespace().nth(2).and_then(ip);
                match ms.last_mut() {
                    Some(m) => m.c = a,
                    None => session_c = a,
                }
            }
            "b" => {
                if let (Some(m), Some(k)) = (ms.last_mut(), v.strip_prefix("AS:")) {
                    m.kbps = k.trim().parse().ok();
                }
            }
            "a" => {
                let Some(m) = ms.last_mut() else { continue };
                let (name, value) = v.split_once(':').unwrap_or((v, ""));
                match name {
                    // a=source-filter: incl IN IP4 <groupe> <source>
                    "source-filter" => m.source = value.split_whitespace().nth(4).and_then(ip),
                    "rtpmap" => m.rtpmap = value.split_once(' ').map(|(_, r)| r.trim().to_string()),
                    "fmtp" => m.fmtp = value.split_once(' ').map(|(_, r)| r.trim().to_string()),
                    "ptime" => m.ptime = value.trim().parse().ok(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let first = ms.first().ok_or("the SDP has no media (m=)")?;
    let fmtp = |m: &M, key: &str| -> Option<String> {
        m.fmtp.as_ref()?.split(';').map(str::trim).find_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
        })
    };
    let rtpmap = first.rtpmap.clone().unwrap_or_default();
    let encoding = rtpmap.split('/').next().unwrap_or("").to_ascii_lowercase();
    let video = || -> Result<VideoFormat, String> {
        let num = |k: &str| fmtp(first, k).and_then(|v| v.parse::<u32>().ok()).ok_or(format!("the SDP has no {k}"));
        let rate = fmtp(first, "exactframerate").ok_or("the SDP has no exactframerate")?;
        let rate = match rate.split_once('/') {
            Some((n, d)) => (n.parse().map_err(|_| "bad exactframerate")?, d.parse().map_err(|_| "bad exactframerate")?),
            None => (rate.parse().map_err(|_| "bad exactframerate")?, 1),
        };
        Ok((num("width")?, num("height")?, rate, fmtp(first, "interlace").is_some()))
    };
    let media = match (first.kind.as_str(), encoding.as_str()) {
        ("video", "raw") => Media::Video(video()?),
        ("video", "jxsv") => {
            let v = video()?;
            let (w, h, (n, d), _) = v;
            let px = w as f64 * h as f64 * n as f64 / d.max(1) as f64;
            let bpp = first.kbps.map_or(0.0, |k| ((k as f64 * 1000.0 / px) * 100.0).round() / 100.0) as f32;
            Media::JpegXs(v, bpp)
        }
        ("audio", "l24" | "l16") => {
            let channels = rtpmap.split('/').nth(2).and_then(|c| c.parse().ok()).unwrap_or(1);
            let bits = if encoding == "l24" { 24 } else { 16 };
            Media::Audio { channels, bits, ptime_us: (first.ptime.unwrap_or(1.0) * 1000.0).round() as u32 }
        }
        ("video", "smpte291") => {
            let rate = fmtp(first, "exactframerate").and_then(|r| match r.split_once('/') {
                Some((n, d)) => Some((n.parse().ok()?, d.parse().ok()?)),
                None => Some((r.parse().ok()?, 1)),
            });
            let interlaced = fmtp(first, "interlace").is_some();
            // Certains émetteurs annoncent une cadence qui n'est pas celle d'une image (1, reçu d'un
            // Kairos) : ignorée, le flux garde son format.
            let rate = rate.filter(|r| r.1 > 0 && strata_mtl::has_rate(&strata_mtl::Video { width: 1920, height: 1080, rate: *r, interlaced }));
            Media::Data { rate, interlaced }
        }
        (kind, enc) => Media::Other(format!("{kind}/{enc}")),
    };
    let legs = ms
        .iter()
        .map(|m| {
            let group = m.c.or(session_c).ok_or("the SDP has no address (c=)")?;
            Ok(SdpLeg { group, port: m.port, source: m.source.or(origin) })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Sdp { legs, media, payload_type: first.pt })
}

/// Le débit d'un flux JPEG XS (kb/s, `b=AS`).
pub fn jxs_kbps(w: u32, h: u32, (n, d): (u32, u32), bpp: f32) -> u64 {
    (w as f64 * h as f64 * n as f64 / d.max(1) as f64 * bpp as f64 / 1000.0).ceil() as u64
}

/// Le niveau JPEG XS (ISO/IEC 21122-2) d'après le débit de pixels : approché, le codeur choisit
/// le sien (« auto »), le plus petit qui convient.
fn jxs_level(w: u32, h: u32, (n, d): (u32, u32)) -> &'static str {
    let px = w as f64 * h as f64 * n as f64 / d.max(1) as f64;
    match px {
        x if x <= 140e6 => "2k-1",
        x if x <= 560e6 => "4k-1",
        x if x <= 1120e6 => "4k-2",
        x if x <= 2240e6 => "8k-1",
        _ => "8k-2",
    }
}

/// Le sous-niveau : le plus petit débit par pixel qui contient le nôtre.
fn jxs_sublevel(bpp: f32) -> &'static str {
    match bpp {
        b if b <= 2.0 => "Sublev2bpp",
        b if b <= 3.0 => "Sublev3bpp",
        b if b <= 4.0 => "Sublev4bpp",
        b if b <= 6.0 => "Sublev6bpp",
        b if b <= 9.0 => "Sublev9bpp",
        b if b <= 12.0 => "Sublev12bpp",
        _ => "Full",
    }
}

/// Le nom de la session d'un SDP (`s=`) : le nom de l'émetteur ; None s'il est vide ou « - ».
pub fn session_name(text: &str) -> Option<String> {
    let s = text.lines().map(str::trim).find_map(|l| l.strip_prefix("s="))?.trim();
    (!s.is_empty() && s != "-").then(|| s.chars().take(120).collect())
}

/// Ce que le Core ne sait pas recevoir dans un SDP : en vidéo non compressée (ST 2110-20), il ne
/// reçoit que du YCbCr 4:2:2 sur 10 bits (v210 dans MXL) ; en son (ST 2110-30), que du PCM à
/// 48 kHz (les 44,1 et 96 kHz de la norme ne sont pas pris). None : pris en charge.
pub fn unsupported(text: &str) -> Option<String> {
    let (mut raw, mut fmtp, mut media) = (false, None, 0);
    let mut audio_rate: Option<String> = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with("m=") {
            // Seul le premier média compte (les autres sont les pattes 2022-7 du même flux).
            media += 1;
            if media > 1 {
                break;
            }
        } else if let Some(r) = line.strip_prefix("a=rtpmap:") {
            let enc = r.split_whitespace().nth(1).unwrap_or("").to_ascii_lowercase();
            raw = enc.starts_with("raw/");
            if enc.starts_with("l16/") || enc.starts_with("l24/") {
                audio_rate = enc.split('/').nth(1).map(str::to_string);
            }
        } else if let Some(f) = line.strip_prefix("a=fmtp:") {
            fmtp.get_or_insert_with(|| f.split_once(' ').map_or("", |(_, r)| r).to_string());
        }
    }
    if let Some(rate) = audio_rate.filter(|r| r != "48000") {
        return Some(format!("the sender sends audio at {rate} Hz: only 48 kHz is received"));
    }
    if !raw {
        return None;
    }
    let fmtp = fmtp.unwrap_or_default();
    let get = |key: &str| {
        fmtp.split(';').map(str::trim).find_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
        })
    };
    let sampling = get("sampling").unwrap_or_default();
    let depth = get("depth").unwrap_or_default();
    let ok_sampling = sampling.eq_ignore_ascii_case("YCbCr-4:2:2");
    if ok_sampling && depth == "10" {
        return None;
    }
    Some(format!(
        "the sender sends {} {} bits: only YCbCr-4:2:2 10 bits is received (set the sender to 4:2:2 10 bits)",
        if sampling.is_empty() { "an unknown sampling" } else { sampling.as_str() },
        if depth.is_empty() { "?" } else { depth.as_str() }
    ))
}

/// Le nom d'une vidéo pour les réglages (« 1080i50 », « 720p59.94 ») : en entrelacé, les trames
/// par seconde.
pub fn format_name((_, h, (n, d), interlaced): VideoFormat) -> String {
    let r = n as f64 / d.max(1) as f64 * if interlaced { 2.0 } else { 1.0 };
    let r = (r * 100.0).round() / 100.0;
    format!("{h}{}{}", if interlaced { 'i' } else { 'p' }, if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_session_name_is_the_sender() {
        assert_eq!(session_name("v=0\r\no=- 1 1 IN IP4 10.0.0.1\r\ns=CAM 1 Video\r\nt=0 0\r\n").as_deref(), Some("CAM 1 Video"));
        assert_eq!(session_name("v=0\ns=-\n"), None);
        assert_eq!(session_name("v=0\ns= \n"), None);
    }

    #[test]
    fn only_422_10_bits_is_received() {
        let sdp = |f: &str| format!("v=0\r\nm=video 5004 RTP/AVP 96\r\na=rtpmap:96 raw/90000\r\na=fmtp:96 {f}\r\n");
        assert_eq!(super::unsupported(&sdp("sampling=YCbCr-4:2:2; width=1920; height=1080; exactframerate=25; depth=10")), None);
        assert!(super::unsupported(&sdp("sampling=YCbCr-4:2:2; depth=8")).is_some_and(|e| e.contains("YCbCr-4:2:2 8 bits")));
        assert!(super::unsupported(&sdp("sampling=YCbCr-4:2:0; depth=10")).is_some());
        assert_eq!(super::unsupported("v=0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\n"), None);
        assert!(super::unsupported("v=0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/96000/2\r\n").is_some_and(|e| e.contains("96000")));
    }

    #[test]
    fn standard_definition_is_announced_as_bt601() {
        let sdp = |h: u32| {
            make(&SenderSdp {
                name: "x",
                session: 1,
                version: 1,
                legs: vec![("239.1.1.1".parse().unwrap(), 5004, "10.0.0.1".parse().unwrap())],
                media: Media::Video((if h == 576 { 720 } else { 1920 }, h, (25, 1), true)),
                payload_type: 96,
                refclk: "localmac=00-11-22-33-44-55".into(),
                tp: "2110TPN",
                ipmx: false,
            })
        };
        assert!(sdp(576).contains("colorimetry=BT601;") && sdp(576).contains(" interlace;"));
        assert!(sdp(1080).contains("colorimetry=BT709;"));
        // Ce que MTL envoie vraiment : mode bloc (BPM), plage étroite (10 bits : 64-940), une
        // cadence d'images (25 pour du 1080i50, ses 50 trames dites par « interlace »).
        let v = sdp(1080);
        assert!(v.contains("; RANGE=NARROW;") && v.contains("; PM=2110BPM;") && !v.contains("GPM"), "{v}");
        assert!(
            v.contains("exactframerate=25;")
                && v.contains("; depth=10;")
                && v.contains("; TCS=SDR;")
                && v.contains("; SSN=ST2110-20:2017;")
                && v.contains("; TP=2110TPN;")
        );
        assert_eq!(parse(&v).unwrap().media, Media::Video((1920, 1080, (25, 1), true)));
    }

    use super::*;

    #[test]
    fn jpeg_xs_round_trip() {
        let text = make(&SenderSdp {
            name: "Cam",
            session: 1,
            version: 1,
            legs: vec![("239.1.1.2".parse().unwrap(), 5004, "10.0.0.1".parse().unwrap())],
            media: Media::JpegXs((1920, 1080, (50, 1), false), 4.0),
            payload_type: 112,
            refclk: "localmac=00-11-22-33-44-55".into(),
            tp: "2110TPN",
            ipmx: false,
        });
        assert!(text.contains("a=rtpmap:112 jxsv/90000"));
        assert!(text.contains("b=AS:414720"));
        assert!(text.contains("sublevel=Sublev4bpp") && text.contains("level=2k-1"));
        let p = parse(&text).unwrap();
        assert_eq!(p.media, Media::JpegXs((1920, 1080, (50, 1), false), 4.0));
    }

    #[test]
    fn video_round_trip() {
        let text = make(&SenderSdp {
            name: "Programme",
            session: 1,
            version: 2,
            legs: vec![("239.1.1.1".parse().unwrap(), 5004, "10.0.0.1".parse().unwrap()), ("239.2.1.1".parse().unwrap(), 5004, "10.0.1.1".parse().unwrap())],
            media: Media::Video((1920, 1080, (25, 1), true)),
            payload_type: 96,
            refclk: "ptp=IEEE1588-2008:AC-1F-6B-FF-FE-0A-0B-0C:127".into(),
            tp: "2110TPN",
            ipmx: false,
        });
        assert!(text.contains("a=group:DUP primary secondary"));
        let p = parse(&text).unwrap();
        assert_eq!(p.legs.len(), 2);
        assert_eq!(p.legs[1], SdpLeg { group: "239.2.1.1".parse().unwrap(), port: 5004, source: Some("10.0.1.1".parse().unwrap()) });
        assert_eq!(p.media, Media::Video((1920, 1080, (25, 1), true)));
        assert_eq!(format_name((1920, 1080, (25, 1), true)), "1080i50");
        assert_eq!(format_name((1280, 720, (60000, 1001), false)), "720p59.94");
    }

    #[test]
    fn audio_from_another_maker() {
        let text = "v=0\no=- 123 1 IN IP4 192.168.10.5\ns=Mic 1\nt=0 0\nm=audio 5004 RTP/AVP 98\nc=IN IP4 239.69.0.12/32\n\
                    a=rtpmap:98 L24/48000/8\na=ptime:0.125\na=ts-refclk:ptp=IEEE1588-2008:00-1D-C1-FF-FE-12-34-56:0\na=mediaclk:direct=0\n";
        let p = parse(text).unwrap();
        assert_eq!(p.media, Media::Audio { channels: 8, bits: 24, ptime_us: 125 });
        assert_eq!(p.legs, vec![SdpLeg { group: "239.69.0.12".parse().unwrap(), port: 5004, source: Some("192.168.10.5".parse().unwrap()) }]);
        assert_eq!(p.payload_type, 98);
    }

    #[test]
    fn ancillary_data() {
        let s = SenderSdp {
            name: "ANC",
            session: 1,
            version: 1,
            legs: vec![(Ipv4Addr::new(239, 10, 40, 1), 5004, Ipv4Addr::new(10, 0, 0, 2))],
            media: Media::Data { rate: Some((25, 1)), interlaced: true },
            payload_type: 100,
            refclk: "ptp=IEEE1588-2008:traceable".into(),
            tp: "2110TPN",
            ipmx: true,
        };
        let text = make(&s);
        assert!(text.contains("a=rtpmap:100 smpte291/90000") && text.contains("exactframerate=25; interlace; IPMX"), "{text}");
        let p = parse(&text).unwrap();
        assert_eq!(p.media, Media::Data { rate: Some((25, 1)), interlaced: true });
        assert_eq!((p.legs[0].group, p.legs[0].port, p.payload_type), (Ipv4Addr::new(239, 10, 40, 1), 5004, 100));
    }

    #[test]
    fn an_ancillary_rate_that_is_no_picture_rate_is_ignored() {
        let rate = |r: &str| match super::parse(&format!(
            "v=0\r\nm=video 40000 RTP/AVP 100\r\nc=IN IP4 239.130.1.1/64\r\na=rtpmap:100 smpte291/90000\r\na=fmtp:100 exactframerate={r}\r\n"
        ))
        .unwrap()
        .media
        {
            super::Media::Data { rate, .. } => rate,
            _ => panic!("not ancillary data"),
        };
        assert_eq!((rate("1"), rate("0"), rate("25/0")), (None, None, None));
        assert_eq!((rate("25"), rate("30000/1001")), (Some((25, 1)), Some((30000, 1001))));
    }

    #[test]
    fn a_text_of_several_essences_is_read_one_by_one() {
        let head = "v=0\no=- 1 1 IN IP4 10.1.1.4\ns=KAIROS\nt=0 0\n";
        let audio = |ip: &str, mid: &str| format!("m=audio 30000 RTP/AVP 97\nc=IN IP4 {ip}/32\na=rtpmap:97 L24/48000/2\na=ptime:1\na=mid:{mid}\n");
        let anc = "m=video 40000 RTP/AVP 100\nc=IN IP4 239.140.1.1/32\na=rtpmap:100 smpte291/90000\n";
        // Deux pattes (DUP), puis un son seul et une ANC dans le même SDP.
        let one = format!("{head}a=group:DUP p s\n{}{}{}{anc}", audio("239.130.1.1", "p"), audio("239.230.1.1", "s"), audio("239.130.1.2", "x"));
        // Puis un second SDP collé à la suite, sans groupe : deux sons, deux essences.
        let two = format!("{head}{}{}", audio("239.130.1.3", "a"), audio("239.130.1.4", "b"));
        let got: Vec<Vec<String>> =
            split(&format!("{one}\n\n{two}")).iter().map(|t| parse(t).unwrap().legs.iter().map(|l| l.group.to_string()).collect()).collect();
        assert_eq!(got, vec![vec!["239.130.1.1", "239.230.1.1"], vec!["239.130.1.2"], vec!["239.140.1.1"], vec!["239.130.1.3"], vec!["239.130.1.4"]]);
    }
}
