//! Les entrées des plugins (`[inputs]` de leur fiche) : un recorder, une caméra, l'image sous un
//! habillage… chacune prend une source du Core. Le plugin garde la source de chacune (la même que
//! dans ses pages : une seule donnée, vue des deux côtés) ; le Core la lit chez lui et la lui fait
//! changer (Réglages › le plugin › Flux).
//!
//! ```text
//! GET <path>            → {"inputs": [{id, name, source, kinds, relay, busy, locked}]}
//! PUT <path>/<id>       {"source": "<clé de /api/sources>" | "", "force": false}
//! ```
//!
//! Les deux avec l'identité de l'administrateur (`X-Strata-*`, comme `settings`). `kinds` : ce
//! qu'elle prend (`video`, `audio` ; vide : tout) ; `relay` : une source encodée par le Core
//! (son relais) ; `busy` : elle s'en sert (elle enregistre, elle est à l'antenne) : la changer est
//! demandé d'abord, puis envoyé avec `force` ; `locked` : elle ne peut pas changer maintenant.
use std::time::Duration;

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    routing, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    access::Who,
    api::{bad, blocking, require, ApiResult},
    apps::Installed,
    auth::CurrentUser,
    sources::Source,
    state::{AppState, Shared},
};

/// Une entrée d'un plugin, telle qu'il la décrit.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Input {
    pub id: String,
    pub name: String,
    /// La source du Core (sa clé dans `/api/sources`) ; vide : aucune.
    pub source: String,
    /// Ce qu'elle prend : `video`, `audio` ; vide : tout.
    pub kinds: Vec<String>,
    /// Seulement une source que le Core encode (avec son relais).
    pub relay: bool,
    /// Elle s'en sert maintenant : la changer se confirme.
    pub busy: bool,
    /// Elle ne peut pas changer maintenant.
    pub locked: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Inputs {
    inputs: Vec<Input>,
}

/// Un identifiant d'entrée : court, sans caractère de contrôle.
fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 64 && !id.chars().any(char::is_control)
}

/// Une source va-t-elle à cette entrée ?
pub fn fits(i: &Input, s: &Source) -> bool {
    let video = s.video.is_some();
    let audio = !s.audio.is_empty();
    let kind = i.kinds.is_empty()
        || i.kinds.iter().any(|k| match k.trim().to_ascii_lowercase().as_str() {
            "video" => video,
            "audio" => audio,
            _ => false,
        });
    kind && (!i.relay || s.relay.is_some())
}

/// Les sources qu'un plugin peut prendre : celles reçues (pas les sorties), actives ou en veille (la
/// prendre la réveille, voir `flows::rule`), sauf les siennes et les coupées.
fn offered(s: &AppState, app: &str) -> Vec<Source> {
    let own = format!("{app}/");
    let rule = crate::flows::decisions(s);
    crate::sources::sources(s)
        .into_iter()
        .filter(|x| x.way != "out" && !x.video.as_deref().unwrap_or("").starts_with(&own))
        .filter(|x| !matches!(rule.get(&x.key), Some(crate::flows::rule::Decision::Off(_))) || x.disconnected)
        .collect()
}

fn path_of(a: &Installed) -> Result<String, (StatusCode, String)> {
    a.manifest.inputs.as_ref().map(|i| i.path.clone()).ok_or_else(|| bad("this plugin does not declare [inputs]"))
}

fn running(s: &AppState, a: &Installed) -> bool {
    a.active && (a.manifest.run.is_none() || s.supervisor.running().contains(&a.manifest.id))
}

/// Un segment d'adresse (l'identifiant d'une entrée).
fn segment(x: &str) -> String {
    x.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).http_status_as_error(false).build().into()
}

/// Les entrées lues chez le plugin ; `None` : il ne répond pas.
fn fetch(a: &Installed, path: &str, who: &Who) -> Option<Vec<Input>> {
    let mut req = agent().get(&format!("http://127.0.0.1:{}{path}", a.manifest.port));
    for (k, v) in who.headers() {
        req = req.header(k, v);
    }
    let mut res = req.call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body = res.body_mut().with_config().limit(1024 * 1024).read_to_vec().ok()?;
    let mut l = serde_json::from_slice::<Inputs>(&body).ok()?.inputs;
    l.retain(|i| valid_id(&i.id));
    let mut seen = std::collections::HashSet::new();
    l.retain(|i| seen.insert(i.id.clone()));
    l.truncate(200);
    Some(l)
}

type Last = Option<(std::time::Instant, std::path::PathBuf, Vec<(String, Input)>)>;
/// La dernière lecture de `taken`, oubliée quand une entrée change (`set`).
static LAST: std::sync::Mutex<Last> = std::sync::Mutex::new(None);

/// Les entrées de tous les plugins qui en déclarent (`[inputs]`), tournent et répondent :
/// (plugin, entrée). Pour Flux › Gestion des flux (qui s'en sert) : lues chez eux tous en même
/// temps, au plus une fois toutes les 5 s (aussitôt après un changement fait ici).
pub fn taken(s: &AppState, who: &Who) -> Vec<(String, Input)> {
    if let Some((at, dir, v)) = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < Duration::from_secs(5) && *dir == s.data_dir {
            return v.clone();
        }
    }
    let apps: Vec<(Installed, String)> =
        s.apps.all().iter().filter(|a| running(s, a)).filter_map(|a| a.manifest.inputs.as_ref().map(|i| (a.clone(), i.path.clone()))).collect();
    let v: Vec<(String, Input)> = std::thread::scope(|sc| {
        let jobs: Vec<_> = apps.iter().map(|(a, path)| (a.manifest.id.clone(), sc.spawn(move || fetch(a, path, who)))).collect();
        jobs.into_iter()
            .filter_map(|(id, j)| j.join().ok().flatten().map(|l| (id, l)))
            .flat_map(|(id, l)| l.into_iter().map(move |i| (id.clone(), i)))
            .collect()
    });
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), s.data_dir.clone(), v.clone()));
    // La règle d'activation : une source prise par une entrée est active.
    crate::flows::note_inputs(&v);
    v
}

/// Réglages › le plugin › Flux : ses entrées, et les sources qu'il peut prendre.
async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(app): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let s2 = s.clone();
    blocking(move || {
        let a = s2.apps.get(&app).ok_or((StatusCode::NOT_FOUND, "no such plugin".to_string()))?;
        let path = path_of(&a)?;
        let got = running(&s2, &a).then(|| fetch(&a, &path, &who)).flatten();
        let sources: Vec<Value> = offered(&s2, &app)
            .iter()
            .map(|x| {
                json!({
                    "key": x.key, "label": x.label, "kind": x.kind, "video": x.video.is_some(),
                    "audio": !x.audio.is_empty(), "relay": x.relay.is_some(),
                })
            })
            .collect();
        Ok(Json(json!({ "answers": got.is_some(), "inputs": got.unwrap_or_default(), "sources": sources })))
    })
    .await?
}

#[derive(Deserialize, Serialize)]
struct Put {
    #[serde(default)]
    source: String,
    #[serde(default)]
    force: bool,
}

/// Donne à l'entrée `input` du plugin la source `source` (vide : aucune), chez le plugin ; `force` :
/// même quand elle s'en sert. Rend la source qu'elle avait. La source prise est réveillée (règle
/// d'activation).
pub(crate) fn set_input(s: &crate::state::Shared, app: &str, input: &str, who: &Who, source: &str, force: bool) -> Result<String, (StatusCode, String)> {
    let before = taken(s, who).into_iter().find(|(p, i)| p == app && i.id == input).map(|(_, i)| i.source).unwrap_or_default();
    set(s, app, input, who, Put { source: source.to_string(), force })?;
    crate::flows::note_input(app, input, source.trim());
    crate::hardware::reconcile_soon(s);
    Ok(before)
}

/// Donne à l'entrée `input` du plugin la source `b.source` (vide : aucune), chez le plugin.
fn set(s: &AppState, app: &str, input: &str, who: &Who, b: Put) -> Result<(), (StatusCode, String)> {
    let a = s.apps.get(app).ok_or((StatusCode::NOT_FOUND, "no such plugin".to_string()))?;
    let path = path_of(&a)?;
    if !running(s, &a) {
        return Err((StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)));
    }
    let list = fetch(&a, &path, who).ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)))?;
    let i = list.iter().find(|x| x.id == input).ok_or((StatusCode::NOT_FOUND, format!("no such input: {input}")))?;
    let source = b.source.trim().to_string();
    if !source.is_empty() && source != i.source {
        let src = offered(s, app)
            .into_iter()
            .find(|x| x.key == source)
            .ok_or((StatusCode::NOT_FOUND, "no such source, or it is off (Core › Sources)".to_string()))?;
        if !fits(i, &src) {
            return Err(bad(format!("{} cannot take {}", i.name, src.label)));
        }
    }
    let mut req = agent().put(&format!("http://127.0.0.1:{}{path}/{}", a.manifest.port, segment(input))).header("content-type", "application/json");
    for (k, v) in who.headers() {
        req = req.header(k, v);
    }
    let body = serde_json::to_vec(&json!({ "source": source, "force": b.force })).unwrap_or_default();
    let mut res = req.send(body.as_slice()).map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)))?;
    let status = res.status().as_u16();
    if status >= 400 {
        return Err((
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            refusal(&res.body_mut().with_config().limit(64 * 1024).read_to_vec().unwrap_or_default()),
        ));
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(())
}

/// Ce que le plugin a répondu en refusant : `{"error": "…"}`, ou son texte.
fn refusal(body: &[u8]) -> String {
    let json = serde_json::from_slice::<Value>(body).ok().and_then(|v| v["error"].as_str().map(str::to_string));
    let text = json.unwrap_or_else(|| String::from_utf8_lossy(body).trim().chars().take(300).collect());
    if text.is_empty() {
        "the plugin refused".into()
    } else {
        text
    }
}

async fn put(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((app, input)): UrlPath<(String, String)>,
    Json(b): Json<Put>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let what = format!("{input:?} → {:?}", b.source);
    let (s2, a2) = (s.clone(), app.clone());
    blocking(move || set_input(&s2, &a2, &input, &who, &b.source, b.force)).await??;
    tracing::info!("{app}: source of its input {what} (set by {})", me.username);
    Ok(Json(json!({ "ok": true })))
}

/// Les entrées de tous les plugins et les sources actives reçues, pour Flux › Gestion des flux ›
/// Sorties (onglet Plugins) : `flow`, l'image d'une source (une source écrite par un plugin commence
/// par `<plugin>/` : elle ne va pas à ses propres entrées).
fn view_of(taken: &[(String, Input)], sources: &[Source]) -> Value {
    let inputs: Vec<Value> = taken
        .iter()
        .map(|(p, i)| {
            json!({
                "plugin": p, "id": i.id, "name": if i.name.trim().is_empty() { &i.id } else { &i.name }, "source": i.source,
                "kinds": i.kinds, "relay": i.relay, "busy": i.busy, "locked": i.locked,
            })
        })
        .collect();
    let sources: Vec<Value> = sources
        .iter()
        .filter(|x| x.way != "out")
        .map(|x| {
            json!({
                "key": x.key, "label": x.label, "kind": x.kind, "video": x.video.is_some(),
                "audio": !x.audio.is_empty(), "relay": x.relay.is_some(), "flow": x.video,
            })
        })
        .collect();
    json!({ "inputs": inputs, "sources": sources })
}

async fn all_inputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let s2 = s.clone();
    blocking(move || {
        let rule = crate::flows::decisions(&s2);
        let sources: Vec<Source> =
            crate::sources::sources(&s2).into_iter().filter(|x| !matches!(rule.get(&x.key), Some(crate::flows::rule::Decision::Off(_)))).collect();
        Json(view_of(&taken(&s2, &who), &sources))
    })
    .await
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/apps/{id}/inputs", routing::get(list))
        .route("/api/apps/{id}/inputs/{input}", routing::put(put))
        .route("/api/destinations/inputs", routing::get(all_inputs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(video: bool, audio: bool, relay: bool) -> Source {
        Source {
            key: "k".into(),
            label: "K".into(),
            name: "K".into(),
            logo: None,
            kind: "sdi",
            way: "in",
            video: video.then(|| "v".to_string()),
            audio: if audio { vec!["a".into()] } else { vec![] },
            data: None,
            enabled: true,
            relay: relay.then(|| "tcp://127.0.0.1:1".to_string()),
            proxy: None,
            raw: None,
            settling: false,
            sender: None,
            disconnected: false,
            app: None,
        }
    }

    #[test]
    fn what_an_input_takes() {
        let any = Input::default();
        assert!(fits(&any, &src(true, true, false)) && fits(&any, &src(false, true, false)));
        let video = Input { kinds: vec!["video".into()], ..Default::default() };
        assert!(fits(&video, &src(true, false, false)) && !fits(&video, &src(false, true, false)));
        let sound = Input { kinds: vec!["Audio".into()], ..Default::default() };
        assert!(fits(&sound, &src(true, true, false)) && !fits(&sound, &src(true, false, false)));
        let rec = Input { relay: true, ..Default::default() };
        assert!(!fits(&rec, &src(true, true, false)) && fits(&rec, &src(true, true, true)));
        assert_eq!(segment("rec 1/é"), "rec%201%2F%C3%A9");
        assert!(valid_id("E") && !valid_id(" ") && !valid_id(&"x".repeat(65)));
        assert_eq!(refusal(br#"{"error": "busy"}"#), "busy");
        assert_eq!(refusal(b"stop the channel first\n"), "stop the channel first");
        assert_eq!(refusal(b""), "the plugin refused");
    }

    #[test]
    fn the_inputs_of_all_plugins() {
        let taken = vec![
            ("air".to_string(), Input { id: "r1".into(), name: "Rec 1".into(), source: "sdi/c0/1".into(), busy: true, ..Default::default() }),
            ("livecut".to_string(), Input { id: "c1".into(), kinds: vec!["video".into()], ..Default::default() }),
        ];
        let out = Source { way: "out", key: "sdi-out/c0/2".into(), ..src(true, false, false) };
        let v = view_of(&taken, &[src(true, true, true), out]);
        assert_eq!(
            v["inputs"][0],
            json!({"plugin": "air", "id": "r1", "name": "Rec 1", "source": "sdi/c0/1", "kinds": [], "relay": false, "busy": true, "locked": false})
        );
        assert_eq!(v["inputs"][1]["name"], "c1", "no name: its id");
        assert_eq!(v["sources"].as_array().unwrap().len(), 1, "not an output");
        assert_eq!(v["sources"][0], json!({"key": "k", "label": "K", "kind": "sdi", "video": true, "audio": true, "relay": true, "flow": "v"}));
    }
}
