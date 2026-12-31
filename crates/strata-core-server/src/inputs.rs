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
//! Avec `multiple = true`, autant d'entrées qu'on relie de sources : relier en crée une, délier la
//! retire.
//!
//! ```text
//! POST   <path>         {"source": "<clé>"} → {"id": "<id>"}
//! DELETE <path>/<id>
//! ```
//!
//! Les deux avec l'identité de l'administrateur (`X-Strata-*`, comme `settings`). `kinds` : ce
//! qu'elle prend (`video`, `audio` ; vide : tout), et par où (`2110`, `sdi`, `ndi`, `stream` ;
//! aucun : tous) ; `relay` : une source encodée par le Core
//! (son relais) ; `busy` : elle s'en sert (elle enregistre, elle est à l'antenne) : la changer est
//! demandé d'abord, puis envoyé avec `force` ; `locked` : elle ne peut pas changer maintenant ;
//! `monitor` : elle ne fait que la mesurer, rien n'en repart (pas de boucle par elle).
//!
//! Le plugin lui-même, depuis la machine (`X-Strata-App`), lit et change aussi les siennes : une de
//! ses pages peut proposer le choix, c'est le même lien que dans le Routage, avec les mêmes refus.
use std::{net::SocketAddr, time::Duration};

use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    access::Who,
    api::{bad, blocking, require, ApiResult},
    apps::Installed,
    auth::{CurrentUser, MaybeUser, User},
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
    /// Elle ne fait que mesurer sa source : rien n'en repart dans les sorties du plugin, elle peut
    /// donc prendre ce que le plugin alimente lui-même (le retour d'un essai).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub monitor: bool,
    /// Ce qui va ensemble (un canal d'appel) : ses entrées et ses canaux (`dests::Channel`) face à
    /// face dans le Routage, séparés des autres.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Son bloc dans le Routage (un studio, `studios::blocks_of`) ; vide : le premier.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub block: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Inputs {
    inputs: Vec<Input>,
}

/// Le port « + » d'un plugin à entrées multiples (`i:<plugin>/+`) : y relier une source lui crée
/// une entrée ; `+<bloc>` : dans ce bloc. Jamais l'identifiant d'une entrée.
pub const ADD: &str = "+";

/// Le bloc d'un port « + » (vide : le plugin n'en a pas) ; `None` : une entrée.
pub fn add_to(id: &str) -> Option<&str> {
    id.strip_prefix(ADD)
}

/// Le bloc des entrées retirées : annuler les y remet.
static GONE: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn gone_block(id: &str) -> String {
    GONE.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|x| x.0 == id).map(|x| x.1.clone()).unwrap_or_default()
}

/// Le bloc où créer l'entrée qu'on relie : celui du « + », celui de l'entrée retirée entre-temps.
pub fn block_for(id: &str) -> String {
    add_to(id).map_or_else(|| gone_block(id), str::to_string)
}

/// Un identifiant d'entrée : court, sans caractère de contrôle.
fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.starts_with(ADD) && id.len() <= 64 && !id.chars().any(char::is_control)
}

/// Un plugin qui prend autant d'entrées qu'on relie de sources (`[inputs] multiple = true`).
pub fn multiple(a: &Installed) -> bool {
    a.manifest.inputs.as_ref().is_some_and(|i| i.multiple)
}

/// Une source va-t-elle à cette entrée ?
pub fn fits(i: &Input, s: &Source) -> bool {
    let video = s.video.is_some();
    let audio = !s.audio.is_empty();
    let kinds: Vec<String> = i.kinds.iter().map(|k| k.trim().to_ascii_lowercase()).collect();
    let (way, what): (Vec<&str>, Vec<&str>) = kinds.iter().map(String::as_str).partition(|k| TRANSPORTS.contains(k));
    let kind = what.is_empty()
        || what.iter().any(|k| match *k {
            "video" => video,
            "audio" => audio,
            _ => false,
        });
    kind && (way.is_empty() || way.contains(&transport(s))) && (!i.relay || s.relay.is_some())
}

/// Par où une source arrive, dans les `kinds` d'une entrée.
const TRANSPORTS: [&str; 4] = ["2110", "sdi", "ndi", "stream"];

/// Une entrée ST 2110 sans image est du type `audio` : c'est sa clé qui dit d'où elle vient.
fn transport(s: &Source) -> &str {
    if s.key.starts_with("2110in/") {
        "2110"
    } else {
        s.kind
    }
}

/// Le plugin (son id) qui écrit cette source : la sortie d'un plugin (`plugin/<plugin>/<canal>`),
/// un flux MXL écrit par une appli installée (son nom, `Source::app`). `apps` : (id, nom).
pub fn writer(src: &Source, apps: &[(String, String)]) -> Option<String> {
    if let Some((p, _)) = crate::sources::output_of_key(&src.key) {
        return Some(p.to_string());
    }
    let name = src.app.as_deref().filter(|_| src.way == "app")?;
    apps.iter().find(|a| a.1 == name).map(|a| a.0.clone())
}

/// Ce que les plugins se passent : (celui qui écrit, celui qui lit) pour chaque entrée reliée à la
/// sortie d'un plugin. `inputs` : (plugin, entrée, clé de source).
pub fn edges(inputs: &[(String, String, String)], sources: &[Source], apps: &[(String, String)]) -> Vec<(String, String)> {
    inputs
        .iter()
        .filter_map(|(q, _, key)| sources.iter().find(|x| !key.is_empty() && &x.key == key).and_then(|x| writer(x, apps)).map(|p| (p, q.clone())))
        .collect()
}

/// Donner à `reader` ce qu'écrit `writer` ferait-il une boucle ? Lui-même, ou un plugin qu'il
/// alimente déjà (directement ou en chaîne).
pub fn loops(edges: &[(String, String)], writer: &str, reader: &str) -> bool {
    let mut seen = std::collections::HashSet::from([reader]);
    let mut todo = vec![reader];
    while let Some(n) = todo.pop() {
        if n == writer {
            return true;
        }
        for (a, b) in edges {
            if a == n && seen.insert(b.as_str()) {
                todo.push(b.as_str());
            }
        }
    }
    false
}

/// Les plugins installés : (id, nom).
fn apps_of(s: &AppState) -> Vec<(String, String)> {
    s.apps.all().iter().map(|a| (a.manifest.id.clone(), a.manifest.name.clone())).collect()
}

/// Ce que `app` ne peut pas prendre parmi `sources` : ce qu'il écrit, ce qui vient de lui (sauf une
/// entrée qui ne fait que mesurer, `monitor`).
fn looping(s: &AppState, app: &str, monitor: bool, sources: &[Source]) -> impl Fn(&Source) -> bool {
    let apps = apps_of(s);
    let e = if monitor { Vec::new() } else { edges(&crate::flows::inputs_sent_on(), sources, &apps) };
    let app = app.to_string();
    move |x: &Source| writer(x, &apps).is_some_and(|w| loops(&e, &w, &app))
}

/// Une source qui ferait une boucle : refusée, avec ce qu'elle est.
fn refuse_loop(s: &AppState, app: &str, monitor: bool, key: &str) -> Result<(), (StatusCode, String)> {
    let all = crate::sources::recent(s);
    match all.iter().find(|x| x.key == key) {
        Some(x) if looping(s, app, monitor, &all)(x) => {
            let name = s.apps.get(app).map_or(app.to_string(), |a| a.manifest.name);
            Err(bad(format!("{} comes from {name}: a plugin does not feed itself", x.label)))
        }
        _ => Ok(()),
    }
}

/// Les sources qu'un plugin peut prendre : celles reçues et les sorties des autres plugins (pas les
/// destinations), actives ou en veille (la prendre la réveille, voir `flows::rule`), sauf les
/// siennes, celles qui viennent de lui (une boucle) et les coupées.
fn offered(s: &AppState, app: &str, monitor: bool) -> Vec<Source> {
    let own = format!("{app}/");
    let rule = crate::flows::decisions(s);
    let all = crate::sources::recent(s);
    let looping = looping(s, app, monitor, &all);
    all.iter()
        .filter(|x| x.way != "out" && !x.video.as_deref().unwrap_or("").starts_with(&own) && !looping(x))
        .filter(|x| !matches!(rule.get(&x.key), Some(crate::flows::rule::Decision::Off(_))) || x.disconnected)
        .cloned()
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
    if a.manifest.id == "air" {
        // Les entrées de Strata Air sont ses recorders : ils écrivent des fichiers, rien n'en repart. Un studio peut lire
        // une voie d'Air et en faire enregistrer une autre.
        l.iter_mut().for_each(|i| i.monitor = true);
    }
    Some(l)
}

/// Les entrées d'un plugin, demandées maintenant ; `None` : il n'en déclare pas, ou ne répond pas.
pub fn read(s: &AppState, a: &Installed) -> Option<Vec<Input>> {
    let path = path_of(a).ok().filter(|_| running(s, a))?;
    fetch(a, &path, &Who::core())
}

type Last = Option<(std::time::Instant, std::path::PathBuf, Vec<(String, Input)>)>;
/// La dernière lecture de `taken`, oubliée quand une entrée change (`set`).
static LAST: std::sync::Mutex<Last> = std::sync::Mutex::new(None);

/// Les entrées ont changé : la prochaine lecture les redemande aux plugins.
pub fn forget() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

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

/// Un administrateur, ou le plugin `app` lui-même (`dests::owner`) : l'identité donnée au plugin, et
/// qui c'est, pour le journal.
fn caller(s: &Shared, peer: SocketAddr, headers: &HeaderMap, me: Option<User>, app: &str) -> ApiResult<(Who, String)> {
    let who = me.as_ref().filter(|u| u.admin).map_or_else(Who::core, |u| Who::of(s, u));
    Ok((who, crate::dests::owner(s, peer, headers, me, app)?))
}

/// Réglages › le plugin › Flux (ou une page du plugin) : ses entrées, et les sources qu'il peut
/// prendre.
async fn list(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(me): MaybeUser,
    UrlPath(app): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    let (who, _) = caller(&s, peer, &headers, me, &app)?;
    let s2 = s.clone();
    blocking(move || {
        let a = s2.apps.get(&app).ok_or((StatusCode::NOT_FOUND, "no such plugin".to_string()))?;
        let path = path_of(&a)?;
        let got = running(&s2, &a).then(|| fetch(&a, &path, &who)).flatten();
        let monitor = got.iter().flatten().any(|i| i.monitor);
        let sources: Vec<Value> = offered(&s2, &app, monitor)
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
/// d'activation). Un plugin à entrées multiples : sans source, l'entrée est retirée.
pub(crate) fn set_input(s: &crate::state::Shared, app: &str, input: &str, who: &Who, source: &str, force: bool) -> Result<String, (StatusCode, String)> {
    if source.trim().is_empty() && s.apps.get(app).is_some_and(|a| multiple(&a)) {
        return remove_input(s, app, input, who);
    }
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
        refuse_loop(s, app, i.monitor, &source)?;
        let src = offered(s, app, i.monitor)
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
    answer(&mut res)?;
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(())
}

/// La réponse d'un plugin : en erreur, son refus.
fn answer(res: &mut ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, (StatusCode, String)> {
    let status = res.status().as_u16();
    let body = res.body_mut().with_config().limit(64 * 1024).read_to_vec().unwrap_or_default();
    if status >= 400 {
        return Err((StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY), refusal(&body)));
    }
    Ok(body)
}

/// Un plugin à entrées multiples, qui tourne : lui et l'adresse de ses entrées.
fn many(s: &AppState, app: &str) -> Result<(Installed, String), (StatusCode, String)> {
    let a = s.apps.get(app).ok_or((StatusCode::NOT_FOUND, "no such plugin".to_string()))?;
    let path = path_of(&a)?;
    if !multiple(&a) {
        return Err(bad(format!("{} has a fixed list of inputs", a.manifest.name)));
    }
    if !running(s, &a) {
        return Err((StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)));
    }
    Ok((a, path))
}

/// Relie la source `source` à un plugin à entrées multiples : il lui crée une entrée (`POST`), rendue
/// avec `true` (déjà reliée : son entrée et `false`, rien de créé). La source est réveillée (règle
/// d'activation).
pub(crate) fn add_input(s: &crate::state::Shared, app: &str, who: &Who, source: &str, block: &str) -> Result<(String, bool), (StatusCode, String)> {
    let (a, path) = many(s, app)?;
    let source = source.trim();
    let list = fetch(&a, &path, who).ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)))?;
    if let Some(i) = list.iter().find(|i| i.source == source && (block.is_empty() || i.block == block)) {
        return Ok((i.id.clone(), false));
    }
    refuse_loop(s, app, false, source)?;
    let src = offered(s, app, false)
        .into_iter()
        .find(|x| x.key == source)
        .ok_or((StatusCode::NOT_FOUND, "no such source, or it is off (Core › Sources)".to_string()))?;
    let mut req = agent().post(&format!("http://127.0.0.1:{}{path}", a.manifest.port)).header("content-type", "application/json");
    for (k, v) in who.headers() {
        req = req.header(k, v);
    }
    let body =
        serde_json::to_vec(&if block.is_empty() { json!({ "source": src.key }) } else { json!({ "source": src.key, "block": block }) }).unwrap_or_default();
    let mut res = req.send(body.as_slice()).map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)))?;
    let body = answer(&mut res)?;
    let id = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["id"].as_str().map(str::to_string)).filter(|x| valid_id(x));
    let id = id.ok_or_else(|| (StatusCode::BAD_GATEWAY, format!("the plugin {} did not name its new input", a.manifest.name)))?;
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    crate::flows::note_input(app, &id, &src.key);
    crate::hardware::reconcile_soon(s);
    Ok((id, true))
}

/// Retire l'entrée `input` d'un plugin à entrées multiples (`DELETE`) ; rend la source qu'elle avait.
pub(crate) fn remove_input(s: &crate::state::Shared, app: &str, input: &str, who: &Who) -> Result<String, (StatusCode, String)> {
    let (a, path) = many(s, app)?;
    let was = taken(s, who).into_iter().find(|(p, i)| p == app && i.id == input).map(|(_, i)| i).unwrap_or_default();
    if !was.block.is_empty() {
        let mut g = GONE.lock().unwrap_or_else(|e| e.into_inner());
        g.push((was.id, was.block));
        let n = g.len().saturating_sub(100);
        g.drain(..n);
    }
    let before = was.source;
    let mut req = agent().delete(&format!("http://127.0.0.1:{}{path}/{}", a.manifest.port, segment(input)));
    for (k, v) in who.headers() {
        req = req.header(k, v);
    }
    let mut res = req.call().map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, format!("the plugin {} does not answer", a.manifest.name)))?;
    match answer(&mut res) {
        Ok(_) => {}
        Err((StatusCode::NOT_FOUND, _)) => {}
        Err(e) => return Err(e),
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    crate::flows::note_input(app, input, "");
    crate::hardware::reconcile_soon(s);
    Ok(before)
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(me): MaybeUser,
    UrlPath((app, input)): UrlPath<(String, String)>,
    Json(b): Json<Put>,
) -> ApiResult<Json<Value>> {
    let (who, by) = caller(&s, peer, &headers, me, &app)?;
    let what = format!("{input:?} → {:?}", b.source);
    let (s2, a2) = (s.clone(), app.clone());
    blocking(move || set_input(&s2, &a2, &input, &who, &b.source, b.force)).await??;
    tracing::info!("{app} : source de son entrée {what} (par {by})");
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
            crate::sources::recent(&s2).iter().filter(|x| !matches!(rule.get(&x.key), Some(crate::flows::rule::Decision::Off(_)))).cloned().collect();
        Json(view_of(&taken(&s2, &who), &sources))
    })
    .await
}

#[derive(Deserialize)]
struct Add {
    source: String,
    /// Son bloc dans le Routage (un studio) ; vide : le premier.
    #[serde(default)]
    block: String,
}

/// Un plugin à entrées multiples : une entrée de plus, sur cette source.
async fn post(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(app): UrlPath<String>, Json(b): Json<Add>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let (s2, a2, src, block) = (s.clone(), app.clone(), b.source.clone(), b.block.clone());
    let (id, _) = blocking(move || add_input(&s2, &a2, &who, &src, &block)).await??;
    crate::access::changed(&s);
    tracing::info!("{app} : entrée {id:?} ← {:?} (par {})", b.source, me.username);
    Ok(Json(json!({ "ok": true, "id": id })))
}

/// Un plugin à entrées multiples : une entrée de moins.
async fn delete(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath((app, input)): UrlPath<(String, String)>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let (s2, a2, i2) = (s.clone(), app.clone(), input.clone());
    blocking(move || remove_input(&s2, &a2, &i2, &who)).await??;
    crate::access::changed(&s);
    tracing::info!("{app} : entrée {input:?} retirée (par {})", me.username);
    Ok(Json(json!({ "ok": true })))
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/apps/{id}/inputs", routing::get(list).post(post))
        .route("/api/apps/{id}/inputs/{input}", routing::put(put).delete(delete))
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
            offline: false,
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
        let port = Input { kinds: vec!["audio".into(), "2110".into()], ..Default::default() };
        let odin = Source { key: "2110in/odin".into(), kind: "audio", ..src(false, true, false) };
        let aes67 = Source { key: "aes67/239.1.1.1:5004".into(), kind: "audio", ..src(false, true, false) };
        assert!(fits(&port, &odin) && fits(&port, &Source { kind: "2110", ..src(true, true, false) }), "ST 2110, with or without a picture");
        assert!(!fits(&port, &aes67) && !fits(&port, &src(true, true, false)), "nothing else");
        assert!(!fits(&port, &Source { kind: "2110", ..src(true, false, false) }), "and with sound");
        let rec = Input { relay: true, ..Default::default() };
        assert!(!fits(&rec, &src(true, true, false)) && fits(&rec, &src(true, true, true)));
        assert_eq!(segment("rec 1/é"), "rec%201%2F%C3%A9");
        assert!(valid_id("E") && !valid_id(" ") && !valid_id(&"x".repeat(65)) && !valid_id(ADD));
        assert_eq!(refusal(br#"{"error": "busy"}"#), "busy");
        assert_eq!(refusal(b"stop the channel first\n"), "stop the channel first");
        assert_eq!(refusal(b""), "the plugin refused");
    }

    #[test]
    fn a_plugin_takes_another_plugins_output_but_never_its_own() {
        let apps = [("air".to_string(), "Air".to_string()), ("probe".to_string(), "Probe".to_string()), ("gfx".to_string(), "Graphics".to_string())];
        let out = |key: &str| Source { key: key.into(), way: "app", kind: "mxl", ..src(true, true, false) };
        let fill = Source { app: Some("Graphics".into()), ..out("mxl/fill") };
        let sources = [out("plugin/air/A"), out("plugin/gfx/pgm"), fill.clone(), src(true, true, false)];
        assert_eq!(writer(&sources[0], &apps).as_deref(), Some("air"));
        assert_eq!(writer(&fill, &apps).as_deref(), Some("gfx"), "an app flow: by its app's name");
        assert_eq!(writer(&sources[3], &apps), None, "received by the Core");
        // Graphics prend Player A ; Probe prend le PGM de Graphics.
        let inputs = [
            ("gfx".to_string(), "bg".to_string(), "plugin/air/A".to_string()),
            ("probe".to_string(), "1".to_string(), "plugin/gfx/pgm".to_string()),
            ("probe".to_string(), "2".to_string(), "k".to_string()),
        ];
        let e = edges(&inputs, &sources, &apps);
        assert_eq!(e, [("air".to_string(), "gfx".to_string()), ("gfx".to_string(), "probe".to_string())]);
        assert!(!loops(&e, "air", "probe"), "Player A to Probe");
        assert!(loops(&e, "air", "air"), "its own output");
        assert!(loops(&e, "gfx", "air"), "Graphics already takes Player A");
        assert!(loops(&e, "probe", "air"), "in a chain: Air → Graphics → Probe → Air");
        assert!(!loops(&e, "air", "gfx"), "linked again: no loop");
        assert!(!loops(&[], "air", "probe"));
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
