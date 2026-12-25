//! Les entrées du serveur rangées par type (2110, SDI, NDI, IP, mires), ce qu'une sortie envoie
//! pour les envoyer, leur aperçu et ce que dit leur réception.
use crate::{sources::Source, state::AppState};

/// Le type d'une entrée, comme les onglets du bas : `2110`, `sdi`, `ndi`, `ip`, `mire`. Aucun :
/// ce n'est pas une entrée (une sortie, un flux écrit par un plugin).
pub fn kind_of(src: &Source) -> Option<&'static str> {
    if src.way != "in" {
        return None;
    }
    match src.kind {
        "2110" | "audio" => Some("2110"),
        "sdi" => Some("sdi"),
        "ndi" => Some("ndi"),
        "stream" => Some("ip"),
        "pattern" => Some("mire"),
        _ => None,
    }
}

/// Ce qu'une sortie envoie pour envoyer cette entrée (les mêmes que le menu de Flux › Gestion des flux › Sorties) :
/// le flux MXL que le Core écrit pour elle (une source NDI ou AES67 est reçue par le Core, écrite
/// en MXL comme les autres, dès qu'elle est reliée). Aucun : un flux ST 2110 son seul (voir
/// `flows::graph`).
pub fn feed_of(src: &Source) -> Option<String> {
    match src.kind {
        "sdi" | "stream" | "pattern" | "ndi" => Some(src.key.clone()),
        "audio" if crate::sources::discovered(&src.key) => Some(src.key.clone()),
        "2110" => src.video.clone(),
        _ => None,
    }
}

/// L'aperçu d'une entrée active, celui de la page de son type (vide : aucun, une entrée coupée ou
/// sans image ; la regarder ne doit pas la faire recevoir).
pub fn preview_of(src: &Source) -> String {
    let enc = |x: &str| {
        x.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>()
    };
    if !src.enabled || src.video.is_none() {
        return String::new();
    }
    let (kind, rest) = src.key.split_once('/').unwrap_or_default();
    match kind {
        "sdi" => rest.rsplit_once('/').map_or(String::new(), |(card, n)| format!("/api/hardware/inputs/{}/{n}/preview.jpg", enc(card))),
        "2110in" => src.video.as_deref().and_then(|v| v.strip_prefix("2110/")).map_or(String::new(), |v| format!("/api/hardware/flows/{}/preview.jpg", enc(v))),
        "stream-in" => format!("/api/streams/inputs/{}/preview.jpg", enc(rest)),
        "ndi-in" => format!("/api/hardware/ndi/{}/preview.jpg", enc(rest)),
        _ => format!("/api/sources/preview.jpg?source={}", enc(&src.key)),
    }
}

/// Ce que dit la réception d'une source, son interrupteur mis à part (une source coupée mais
/// active d'après la règle d'activation tourne) : `ok`, `on` (sans plus de détail), `waiting`,
/// `error`, `nosignal`, `unplugged`, `off` (une entrée SDI coupée).
pub(crate) fn run_state(s: &AppState, src: &Source) -> (&'static str, Option<String>) {
    use crate::hardware::{capture::CaptureState, st2110io::IoState};
    if src.disconnected {
        return ("unplugged", None);
    }
    if let Some(rest) = src.key.strip_prefix("sdi/") {
        let Some(c) = s.captures.list().into_iter().find(|c| format!("{}/{}", c.card, c.connector) == rest) else { return ("waiting", None) };
        return match (c.state, c.signal) {
            (CaptureState::Off, _) => ("off", None),
            (CaptureState::Error, _) => ("error", c.format),
            (_, Some(false)) => ("nosignal", None),
            (CaptureState::Capturing, _) if c.frames > 0 => ("ok", c.format),
            _ => ("waiting", c.format),
        };
    }
    if src.key.starts_with("2110in/") {
        if !s.st2110.active() {
            // ST 2110 hors du Core (les applis reçoivent elles-mêmes) ; MTL voulu mais pas ouvert :
            // en défaut s'il ne le peut pas (sa cause dans le Routage), sinon il démarre.
            return match (s.st2110.wanted(), s.st2110.problem()) {
                (false, _) => ("on", None),
                (true, Some(_)) => ("nomtl", None),
                (true, None) => ("waiting", None),
            };
        }
        let main = src.video.as_ref().or(src.audio.first()).map(|x| x.trim_start_matches("2110/").to_string()).unwrap_or_default();
        return match s.st2110.status_of(&main) {
            Some(io) if io.state == IoState::Running => ("ok", io.format),
            Some(io) if io.state == IoState::Error => ("error", None),
            _ => ("waiting", None),
        };
    }
    if let Some(id) = src.key.strip_prefix("stream-in/") {
        use crate::streams::engine::State;
        return match s.streams.input_status(id) {
            Some(st) if st.state == State::Running => ("ok", st.format),
            Some(st) if st.state == State::Error => ("error", None),
            _ => ("waiting", None),
        };
    }
    if let Some(id) = src.key.strip_prefix("pattern/") {
        use crate::patterns::GenState;
        return match s.patterns.status_of(id) {
            Some(st) if st.state == GenState::Running => ("ok", st.format),
            Some(st) if st.state == GenState::Error => ("error", None),
            _ => ("waiting", None),
        };
    }
    // NDI, AES67 : reçues par le Core quand elles sont actives.
    match s.ondemand.status(&src.key) {
        Some(r) if r.state == "running" => ("ok", r.format),
        Some(r) if r.state == "error" => ("error", None),
        Some(_) => ("waiting", None),
        None => ("on", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(key: &str, kind: &'static str, way: &'static str, video: Option<&str>, audio: &[&str]) -> Source {
        Source {
            key: key.into(),
            label: key.into(),
            name: key.into(),
            logo: None,
            kind,
            way,
            video: video.map(str::to_string),
            audio: audio.iter().map(|x| x.to_string()).collect(),
            data: None,
            enabled: true,
            relay: None,
            proxy: None,
            raw: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        }
    }

    #[test]
    fn the_kinds_and_what_an_output_sends() {
        let cam = src("2110in/cam", "2110", "in", Some("2110/cam-v"), &["2110/cam-a"]);
        assert_eq!((kind_of(&cam), feed_of(&cam).as_deref()), (Some("2110"), Some("2110/cam-v")));
        let aes = src("aes67/239.69.1.1:5004", "audio", "in", None, &["x"]);
        assert_eq!((kind_of(&aes), feed_of(&aes).as_deref()), (Some("2110"), Some("aes67/239.69.1.1:5004")), "AES67: its sound, written by the Core");
        let sound = src("2110in/a", "audio", "in", None, &["2110/a1"]);
        assert_eq!(feed_of(&sound), None, "a 2110 sound: see flows::graph");
        assert_eq!(kind_of(&src("sdi/c0/1", "sdi", "in", Some("v"), &[])), Some("sdi"));
        assert_eq!(feed_of(&src("sdi/c0/1", "sdi", "in", Some("v"), &[])).as_deref(), Some("sdi/c0/1"));
        assert_eq!(kind_of(&src("stream-in/lyon", "stream", "in", Some("v"), &[])), Some("ip"));
        assert_eq!(kind_of(&src("pattern/bars", "pattern", "in", Some("v"), &[])), Some("mire"));
        let ndi = src("ndi-in/GFX (1)", "ndi", "in", Some("v"), &[]);
        assert_eq!((kind_of(&ndi), feed_of(&ndi).as_deref()), (Some("ndi"), Some("ndi-in/GFX (1)")), "NDI: received by the Core");
        assert_eq!(kind_of(&src("sdi-out/c0/2", "sdi", "out", Some("v"), &[])), None, "an output is not an input");
        assert_eq!(kind_of(&src("mxl/x", "mxl", "app", Some("v"), &[])), None);
    }

    #[test]
    fn the_preview_of_each_kind() {
        assert_eq!(preview_of(&src("sdi/c 0/1", "sdi", "in", Some("v"), &[])), "/api/hardware/inputs/c%200/1/preview.jpg");
        assert_eq!(preview_of(&src("2110in/cam", "2110", "in", Some("2110/cam-v"), &[])), "/api/hardware/flows/cam-v/preview.jpg");
        assert_eq!(preview_of(&src("stream-in/lyon", "stream", "in", Some("v"), &[])), "/api/streams/inputs/lyon/preview.jpg");
        assert_eq!(preview_of(&src("ndi-in/GFX (1)", "ndi", "in", Some("v"), &[])), "/api/hardware/ndi/GFX%20%281%29/preview.jpg");
        assert_eq!(preview_of(&src("pattern/bars", "pattern", "in", Some("v"), &[])), "/api/sources/preview.jpg?source=pattern%2Fbars");
        assert_eq!(preview_of(&src("aes67/239.69.1.1:5004", "audio", "in", None, &["a"])), "", "no picture");
        let off = Source { enabled: false, ..src("ndi-in/X", "ndi", "in", Some("v"), &[]) };
        assert_eq!(preview_of(&off), "", "a cut input is not received to be shown");
    }
}
