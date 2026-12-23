//! Flux › Gestion des flux › Entrées : les entrées du serveur rangées par type (2110, SDI, NDI, IP,
//! mires), leur état (signal, format) et qui s'en sert : les entrées des plugins (`[inputs]`) qui
//! les ont prises, les plugins qui les lisent autrement, les sorties qui les envoient. Les sorties,
//! elles, sont celles de `/api/destinations` (le même onglet Sorties qu'avant).
//!
//! ```text
//! GET /api/sources/inputs → {"inputs": [{key, kind, label, name, detail, enabled, state, format,
//!                            preview, feed, usage: {inputs, readers, outputs}}], "plugins": [...]}
//! ```
//!
//! `kind` : `2110` (avec le son seul et l'AES67), `sdi`, `ndi`, `ip`, `mire`. `state` : `ok`,
//! `off`, `nosignal`, `waiting`, `error`, `unplugged` (débranché par NMOS) ou `on` (active, sans
//! plus de détail). `feed` : ce qu'une sortie envoie pour l'envoyer (`/api/destinations/feed`) ;
//! absent : elle ne va pas vers une sortie. `usage.inputs` : `{plugin, id, name, busy, locked}`
//! (`busy` : le plugin s'en sert, la retirer se confirme puis s'envoie avec `force` ; `locked` :
//! elle ne peut pas changer maintenant), retirée par `PUT /api/apps/<plugin>/inputs/<id>`.
use std::collections::HashMap;

use axum::{extract::State, routing, Json, Router};
use serde::Serialize;
use serde_json::{json, Value};

use crate::{
    access::Who,
    api::{blocking, require, ApiResult},
    auth::CurrentUser,
    dests::Dest,
    hardware::{Direction, Essence, HardwareConfig},
    inputs::Input,
    sources::Source,
    state::{AppState, Shared},
};

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/sources/inputs", routing::get(list))
}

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

/// Une entrée d'un plugin qui a pris la source.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct PluginInput {
    pub plugin: String,
    pub id: String,
    pub name: String,
    /// Le plugin s'en sert : la retirer se confirme.
    pub busy: bool,
    /// Elle ne peut pas changer maintenant.
    pub locked: bool,
}

/// Qui se sert d'une entrée.
#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Usage {
    /// Les entrées de plugins qui l'ont prise.
    pub inputs: Vec<PluginInput>,
    /// Les plugins qui la lisent sans qu'une de leurs entrées la nomme.
    pub readers: Vec<String>,
    /// Les sorties qui l'envoient (leur id dans `/api/destinations`).
    pub outputs: Vec<String>,
}

/// Qui se sert de `src` : `taken`, les entrées des plugins (plugin, entrée) ; `readers`, les
/// plugins qui lisent chaque source ; `dests`, les sorties.
pub fn usage(src: &Source, dests: &[Dest], readers: &HashMap<String, Vec<String>>, taken: &[(String, Input)]) -> Usage {
    let inputs: Vec<PluginInput> = taken
        .iter()
        .filter(|(_, i)| i.source == src.key)
        .map(|(p, i)| PluginInput {
            plugin: p.clone(),
            id: i.id.clone(),
            name: if i.name.trim().is_empty() { i.id.clone() } else { i.name.clone() },
            busy: i.busy,
            locked: i.locked,
        })
        .collect();
    let readers = readers.get(&src.key).into_iter().flatten().filter(|a| !inputs.iter().any(|x| &x.plugin == *a)).cloned().collect();
    // Ce qu'une sortie envoie d'elle : son image, ou un de ses sons (un flux ST 2110 son seul).
    let flows: Vec<String> = feed_of(src).into_iter().chain(src.audio.iter().filter(|a| a.starts_with("2110/")).cloned()).collect();
    let outputs = dests.iter().filter(|d| d.plugin.is_empty() && !d.source.is_empty() && flows.contains(&d.source)).map(|d| d.id.clone()).collect();
    Usage { inputs, readers, outputs }
}

/// Les entrées : les sources reçues, et les récepteurs ST 2110 coupés (absents des sources tant
/// qu'ils le sont), dans l'ordre des sources.
pub fn entries(sources: &[Source], hw: &HardwareConfig) -> Vec<Source> {
    let mut v: Vec<Source> = sources.iter().filter(|x| kind_of(x).is_some()).cloned().collect();
    let mut seen = std::collections::HashSet::new();
    for f in hw.flows.iter().filter(|f| f.direction == Direction::Input) {
        let g = f.group_key().to_string();
        let key = format!("2110in/{g}");
        if v.iter().any(|x| x.key == key) || !seen.insert(g.clone()) {
            continue;
        }
        let members: Vec<_> = hw.flows.iter().filter(|x| x.direction == Direction::Input && x.group_key() == g).collect();
        let video = members.iter().find(|x| x.essence == Essence::Video);
        let label = video.or(members.first()).map(|x| x.name.clone()).unwrap_or_default();
        v.push(Source {
            key,
            name: label.clone(),
            label,
            logo: None,
            kind: if video.is_some() { "2110" } else { "audio" },
            way: "in",
            video: video.map(|x| format!("2110/{}", x.id)),
            audio: members.iter().filter(|x| x.essence == Essence::Audio).map(|x| format!("2110/{}", x.id)).collect(),
            data: None,
            enabled: false,
            relay: None,
            proxy: None,
            raw: None,
            settling: false,
            sender: None,
            disconnected: false,
            offline: false,
            app: None,
        });
    }
    v
}

/// L'état d'une entrée et le format qu'elle reçoit.
fn state_of(s: &AppState, src: &Source) -> (&'static str, Option<String>) {
    if !src.enabled && !src.disconnected {
        return ("off", None);
    }
    run_state(s, src)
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

/// Flux › Gestion des flux › Entrées.
async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let s2 = s.clone();
    let v = blocking(move || {
        let hw = HardwareConfig::load(&s2.data_dir);
        let all = entries(&crate::sources::recent(&s2), &hw);
        let dests = crate::dests::all(&s2);
        let readers = crate::sources::quota::readers();
        let taken = crate::inputs::taken(&s2, &who);
        let inputs: Vec<Value> = all
            .iter()
            .map(|src| {
                let (state, format) = state_of(&s2, src);
                let detail = src.sender.clone().unwrap_or_else(|| if src.name != src.label { src.name.clone() } else { String::new() });
                json!({
                    "key": src.key, "kind": kind_of(src), "label": src.label, "name": src.name, "detail": detail,
                    "enabled": src.enabled, "state": state, "format": format, "preview": preview_of(src),
                    "feed": feed_of(src), "usage": usage(src, &dests, &readers, &taken),
                })
            })
            .collect();
        let plugins: Vec<Value> = s2.apps.all().iter().map(|a| json!({ "id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon })).collect();
        json!({ "inputs": inputs, "plugins": plugins })
    })
    .await?;
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Flow;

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

    fn dest(id: &str, plugin: &str, source: &str) -> Dest {
        Dest {
            id: id.into(),
            kind: "sdi",
            name: id.into(),
            plugin: plugin.into(),
            channel: String::new(),
            source: source.into(),
            enabled: true,
            audio_only: false,
            own: String::new(),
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

    #[test]
    fn who_uses_an_input() {
        let cam = src("2110in/cam", "2110", "in", Some("2110/cam-v"), &["2110/cam-a"]);
        let dests = vec![
            dest("sdi:c0/2", "", "2110/cam-v"),
            dest("2110:sound", "", "2110/cam-a"),
            dest("sdi:c0/3", "air", "2110/cam-v"),
            dest("ndi:x", "", "sdi/c0/1"),
        ];
        let readers = HashMap::from([("2110in/cam".to_string(), vec!["air".to_string(), "livecut".to_string()])]);
        let taken = vec![
            ("air".to_string(), Input { id: "in1".into(), name: "Entrée 1".into(), source: "2110in/cam".into(), ..Default::default() }),
            ("air".to_string(), Input { id: "in2".into(), source: "2110in/cam".into(), busy: true, ..Default::default() }),
            ("rec".to_string(), Input { id: "r".into(), source: "2110in/cam".into(), locked: true, ..Default::default() }),
            ("rec".to_string(), Input { id: "a".into(), source: "sdi/c0/1".into(), ..Default::default() }),
        ];
        let u = usage(&cam, &dests, &readers, &taken);
        assert_eq!(
            u.inputs,
            vec![
                PluginInput { plugin: "air".into(), id: "in1".into(), name: "Entrée 1".into(), busy: false, locked: false },
                PluginInput { plugin: "air".into(), id: "in2".into(), name: "in2".into(), busy: true, locked: false },
                PluginInput { plugin: "rec".into(), id: "r".into(), name: "r".into(), busy: false, locked: true },
            ]
        );
        let v = serde_json::to_value(&u.inputs[1]).unwrap();
        assert_eq!((&v["busy"], &v["locked"]), (&json!(true), &json!(false)), "what removing it asks");
        assert_eq!(u.readers, vec!["livecut".to_string()], "Air is already shown by its inputs");
        assert_eq!(u.outputs, vec!["sdi:c0/2".to_string(), "2110:sound".to_string()], "not the output a plugin holds");
        let nobody = usage(&src("pattern/bars", "pattern", "in", Some("v"), &[]), &dests, &readers, &taken);
        assert_eq!(nobody, Usage::default());
    }

    #[test]
    fn a_cut_2110_receiver_is_still_an_input() {
        let flow = |id: &str, group: &str, essence: Essence| Flow {
            id: id.into(),
            name: "CAM 2".into(),
            direction: Direction::Input,
            essence,
            group: group.into(),
            ..Default::default()
        };
        let hw = HardwareConfig {
            flows: vec![flow("c2v", "cam2", Essence::Video), flow("c2a", "cam2", Essence::Audio), flow("cam1", "", Essence::Video)],
            ..Default::default()
        };
        let known = vec![src("2110in/cam1", "2110", "in", Some("2110/cam1"), &[]), src("2110out/pgm", "2110", "out", Some("2110/pgm"), &[])];
        let v = entries(&known, &hw);
        assert_eq!(v.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), vec!["2110in/cam1", "2110in/cam2"]);
        let cam2 = &v[1];
        assert_eq!((cam2.enabled, cam2.label.as_str(), cam2.video.as_deref()), (false, "CAM 2", Some("2110/c2v")));
        assert_eq!(cam2.audio, vec!["2110/c2a".to_string()]);
    }
}
