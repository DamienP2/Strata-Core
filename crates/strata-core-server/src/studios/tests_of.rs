//! Les boutons « Tester » et « Essayer » d'un studio. Le Core remet les mots de passe qu'il garde, puis demande au
//! plugin (`POST <path>/test`), qui joint l'appareil lui-même, avec les réglages de la page même pas encore enregistrés.
//!
//! Le Core répond lui-même pour `server` (un serveur de fichiers, `id`) et `page` (une page du studio, `with.path`).
//!
//! `what` : `camera`, `deck`, `recorder`, `player`, `mixer`, `screen` (un écran, `with` : sa commande), `graphics`,
//! `mcp`, `ai` ; et des gestes : `screen-on`, `screen-off`, `screen-input`, `play`, `stop`, `cut` (le mélangeur montre
//! l'entrée `id`), `back` (il revient), `walls` (chaque écran dit son nom), `beep` (l'oreillette), `on`, `off` (le studio).
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

use super::{app_of, devices::MASK, passwords, valid_id, Studio};
use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    state::{AppState, Shared},
};

#[derive(Serialize, Deserialize)]
pub(super) struct Ask {
    studio: String,
    what: String,
    #[serde(default)]
    id: String,
    /// Les réglages de l'appareil, tels que la page les montre.
    #[serde(default)]
    with: Value,
}

/// Où est gardé le secret de cet appareil.
fn place(b: &Ask) -> String {
    match b.what.as_str() {
        "camera" => b.id.clone(),
        w if w.starts_with("screen") && b.id.is_empty() => format!("{}/back", b.studio),
        w if w.starts_with("screen") => format!("{}/screen/{}", b.studio, b.id),
        _ => format!("{}/{}", b.studio, b.id),
    }
}

/// Un secret masqué redevient celui que le Core garde, pour cet appareil à cette adresse seulement : une page ne
/// l'envoie jamais ailleurs.
fn open(b: &mut Ask, kept: &[Studio]) {
    let at = place(b);
    let mut l = kept.to_vec();
    let Some(st) = l.iter_mut().find(|s| s.id == b.studio) else { return clear(b) };
    let address = address_of(st, b);
    let secret = passwords(st).into_iter().find(|(id, _)| *id == at).map(|(_, p)| p.clone()).unwrap_or_default();
    let same = b.with["address"].as_str().is_some_and(|a| a.trim() == address);
    if !same {
        return clear(b);
    }
    for k in ["password", "key"] {
        if b.with[k] == MASK {
            b.with[k] = json!(secret);
        }
    }
}

fn clear(b: &mut Ask) {
    for k in ["password", "key"] {
        if b.with[k] == MASK {
            b.with[k] = json!("");
        }
    }
}

fn address_of(st: &Studio, b: &Ask) -> String {
    let of = |v: Option<&String>| v.cloned().unwrap_or_default();
    match b.what.as_str() {
        "camera" => of(st.cameras.iter().find(|c| c.id == b.id).map(|c| &c.address)),
        w if w.starts_with("screen") && b.id.is_empty() => st.back.address.clone(),
        w if w.starts_with("screen") => of(st.set.screens.iter().find(|x| x.id == b.id).map(|x| &x.net.address)),
        _ => of(st.recorders.iter().find(|r| r.id == b.id).map(|r| &r.address).or(st.players.iter().find(|p| p.id == b.id).map(|p| &p.address))),
    }
}

pub(super) async fn test(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut b): Json<Ask>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if !valid_id(&b.studio) || b.id.len() > 64 {
        return Err(bad("no such studio"));
    }
    if b.what == "server" {
        return server(&s, &b.id).await.map(Json);
    }
    open(&mut b, &s.studios.all());
    blocking(move || {
        if b.what == "page" {
            return page(&s, b.with["path"].as_str().unwrap_or_default());
        }
        if ["on", "off", "cut", "play"].contains(&b.what.as_str()) {
            tracing::info!("studios : essai « {} » sur {} par {}", b.what, b.studio, me.username);
        }
        ask(&s, &b)
    })
    .await?
}

fn said(r: Result<String, String>) -> Value {
    match r {
        Ok(t) => json!({ "ok": true, "text": t }),
        Err(t) => json!({ "ok": false, "text": t }),
    }
}

/// Écrit un petit fichier sur ce serveur, puis l'efface.
async fn server(s: &Shared, id: &str) -> ApiResult<Value> {
    let t = crate::storage::find(&s.data_dir, id).ok_or_else(|| bad("no such storage server"))?;
    let tr = crate::storage::Transfer::new(&t, &s.data_dir);
    let r = tokio::time::timeout(Duration::from_secs(40), tr.test()).await;
    Ok(said(match r {
        Ok(r) => r.map(|ms| format!("{ms} ms")),
        Err(_) => Err("no answer from the server (address, port or firewall)".into()),
    }))
}

/// Une page du studio, chez le plugin, répond-elle ?
fn page(s: &AppState, path: &str) -> ApiResult<Json<Value>> {
    let (a, _) = app_of(s).filter(|(a, _)| a.active).ok_or_else(|| bad("the plugin is not running"))?;
    let ok = path.starts_with('/') && !path.starts_with("//") && path.len() <= 200 && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-_~.".contains(&b));
    if !ok {
        return Err(bad("path"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).http_status_as_error(false).build().into();
    let from = std::time::Instant::now();
    let r = agent.get(&format!("http://127.0.0.1:{}{path}", a.manifest.port)).call();
    Ok(Json(said(match r {
        Ok(r) if r.status().is_success() => Ok(format!("{} ms", from.elapsed().as_millis())),
        Ok(r) => Err(format!("HTTP {}", r.status().as_u16())),
        Err(_) => Err("no answer".into()),
    })))
}

fn ask(s: &AppState, b: &Ask) -> ApiResult<Json<Value>> {
    let (a, p) = app_of(s).filter(|(a, _)| a.active).ok_or_else(|| bad("the plugin is not running"))?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(45))).http_status_as_error(false).build().into();
    let url = format!("http://127.0.0.1:{}{p}/test", a.manifest.port);
    let sent = agent.post(&url).header("content-type", "application/json").send(serde_json::to_vec(b).map_err(bad)?.as_slice());
    let mut r = sent.map_err(|_| bad(format!("{} does not answer", a.manifest.name)))?;
    let text = r.body_mut().with_config().limit(64 * 1024).read_to_string().unwrap_or_default();
    if r.status().is_success() {
        return Ok(Json(serde_json::from_str(&text).unwrap_or_else(|_| json!({ "ok": true, "text": "" }))));
    }
    Err(bad(if [404, 405].contains(&r.status().as_u16()) || text.trim().is_empty() {
        format!("{} does not know how to do this yet", a.manifest.name)
    } else {
        text.chars().take(300).collect()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_secret_only_goes_to_its_device() {
        let st: Studio = serde_json::from_value(json!({
            "id": "a", "name": "A", "number": 1,
            "cameras": [{ "id": "c", "address": "10.0.0.1", "password": "cam" }],
            "recorders": [{ "id": "r", "address": "10.0.0.2", "password": "deck" }],
            "back": { "address": "10.0.0.3", "key": "tv" },
            "set": { "screens": [{ "id": "mur", "net": { "address": "10.0.0.4", "key": "mur" } }] },
        }))
        .unwrap();
        let try_ = |what: &str, id: &str, at: &str, k: &str| {
            let mut b = Ask { studio: "a".into(), what: what.into(), id: id.into(), with: json!({ "address": at, k: MASK }) };
            open(&mut b, std::slice::from_ref(&st));
            b.with[k].as_str().unwrap().to_string()
        };
        assert_eq!(try_("camera", "c", "10.0.0.1", "password"), "cam");
        assert_eq!(try_("recorder", "r", "10.0.0.2", "password"), "deck");
        assert_eq!((try_("screen", "", "10.0.0.3", "key"), try_("screen-on", "mur", "10.0.0.4", "key")), ("tv".into(), "mur".into()));
        // Une autre adresse, un autre appareil : rien ne part.
        assert_eq!((try_("camera", "c", "10.6.6.6", "password"), try_("player", "x", "10.0.0.1", "password")), (String::new(), String::new()));
    }
}
