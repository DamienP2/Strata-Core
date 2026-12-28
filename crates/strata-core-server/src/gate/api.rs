//! L'API de Gate :
//!
//! - Réglages › Gate (administrateurs) : `GET/POST /api/gates`, `PUT/DELETE /api/gates/<id>`,
//!   `/cut` (une ligne), `/pause` (tout), `/update`.
//! - Applis (depuis la machine, `X-Strata-App`) : `GET /api/app/gate`, l'adresse à donner dehors.
use super::{lock, unix, GateCfg, Session, PORTS, RTMP, TURN};
use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    guard, install,
    state::Shared,
    streams::StreamsConfig,
};
use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    time::Duration,
};

const REPO: &str = "DamienP2/Strata-Gate";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/gates", get(read).post(add))
        .route("/api/gates/{id}", put(write).delete(remove))
        .route("/api/gates/{id}/cut", post(cut))
        .route("/api/gates/{id}/pause", post(pause))
        .route("/api/gates/{id}/update", post(update))
        .route("/api/app/gate", get(for_app))
}

fn missing() -> (StatusCode, String) {
    (StatusCode::NOT_FOUND, "no such Gate".into())
}

/// Les applis qui peuvent passer par Gate.
fn apps(s: &Shared) -> Vec<Value> {
    s.apps
        .list()
        .into_iter()
        .filter(|a| a.active && a.compatible)
        .filter_map(|a| {
            let d = a.manifest.gate.as_ref()?;
            Some(json!({ "id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "text": d.text }))
        })
        .collect()
}

fn view(s: &Shared, g: &GateCfg, cfg: &StreamsConfig) -> Value {
    let seen = s.gates.seen(&g.id);
    let link = s.gates.link(&g.id);
    let mut lines: Vec<Value> = Vec::new();
    if let Some(l) = &link {
        // Une ligne par entrée (plusieurs connexions, une seule source).
        let mut by: BTreeMap<String, (u64, f32)> = BTreeMap::new();
        for x in l.lines() {
            let e = by.entry(x.line).or_insert((x.since, 0.0));
            *e = (e.0.min(x.since), e.1 + x.kbps);
        }
        for (line, (since, kbps)) in by {
            let Some(i) = line.strip_prefix("in:").and_then(|id| cfg.inputs.iter().find(|i| i.id == id)) else { continue };
            let srt = s.streams.input_status(&i.id).and_then(|x| x.srt).filter(|x| x.rtt_ms > 0.0);
            let ms = srt.map_or(l.rtt_ms(), |x| x.rtt_ms as f32);
            let kind = crate::streams::scheme(&i.url).unwrap_or("").to_uppercase();
            lines.push(json!({ "id": line, "name": i.name, "kind": kind, "since": since, "kbps": kbps, "ms": ms }));
        }
        // Les personnes, dites par leur appli : sur la liaison par où passe l'appli.
        for (app, side) in lock(&s.gates.apps).iter() {
            if s.gates.of_app(app).is_none_or(|(o, _)| o.id != g.id) {
                continue;
            }
            let name = s.apps.get(app).map(|a| a.manifest.name.clone()).unwrap_or_else(|| app.clone());
            for Session { id, name: who, since, kbps, ms } in &side.sessions {
                lines.push(json!({ "id": format!("app:{app}:{id}"), "app": app, "name": who, "kind": name, "since": since, "kbps": kbps, "ms": ms }));
            }
        }
    }
    let st = link.as_ref().map(|l| l.state());
    let error = seen.as_ref().and_then(|x| lock(&x.error).clone()).filter(|_| link.is_none());
    let (rx, tx) = link.as_ref().map_or((0.0, 0.0), |l| l.rate());
    json!({
        "id": g.id,
        "name": g.name,
        "host": g.host,
        "domain": g.domain,
        "spare": g.spare,
        "apps": g.apps,
        "sources": g.sources,
        "paused": g.paused,
        "connected": link.is_some(),
        "error": error,
        "version": link.as_ref().map(|l| l.version.clone()),
        "rttMs": link.as_ref().map(|l| l.rtt_ms()),
        "rxKbps": rx,
        "txKbps": tx,
        "webs": st.as_ref().map(|x| &x.webs),
        "ports": st.as_ref().map(|x| &x.ports),
        "lines": lines,
        "now": unix(),
    })
}

fn all(s: &Shared) -> Value {
    let cfg = StreamsConfig::load(&s.data_dir);
    json!({
        "gates": s.gates.list().iter().map(|g| view(s, g, &cfg)).collect::<Vec<_>>(),
        "apps": apps(s),
        "latest": lock(&s.gates.latest).clone(),
        "firewall": { "turn": TURN, "from": PORTS.start(), "to": PORTS.end(), "rtmp": RTMP, "link": strata_gate_link::PORT },
    })
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || Json(all(&s))).await
}

#[derive(Deserialize)]
struct Add {
    name: String,
    host: String,
    code: String,
    #[serde(default)]
    spare: bool,
}

async fn add(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(a): Json<Add>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let (name, host) = (a.name.trim().to_string(), a.host.trim().to_string());
    if name.is_empty() || host.is_empty() {
        return Err(bad("a name and an address are needed"));
    }
    let pin = super::link::pair(&s, &host, &a.code).await.map_err(bad)?;
    tracing::info!("Gate {name} relié par {}", me.username);
    blocking(move || {
        s.gates
            .change(|l| {
                // Le même serveur ajouté de nouveau (son code a été refait) : il garde ses réglages.
                match l.iter_mut().find(|g| g.pin == pin) {
                    Some(g) => (g.name, g.host, g.spare) = (name, host, a.spare),
                    None => {
                        // Le nom de domaine se devine quand l'adresse en est un.
                        let is_name = host.chars().any(char::is_alphabetic) && host.contains('.') && !host.contains(':');
                        let domain = if is_name { host.to_ascii_lowercase() } else { String::new() };
                        l.push(GateCfg { id: strata_core::new_id(), name, host, domain, spare: a.spare, pin, ..Default::default() })
                    }
                }
                Ok(())
            })
            .map_err(bad)?;
        super::reconcile(&s);
        Ok(Json(all(&s)))
    })
    .await?
}

#[derive(Deserialize)]
struct Write {
    name: String,
    host: String,
    domain: String,
    spare: bool,
    apps: BTreeSet<String>,
    sources: bool,
}

/// Un nom de domaine : `gate.exemple.fr`.
fn domain(d: &str) -> Result<String, String> {
    let d = d.trim().trim_end_matches('.').to_ascii_lowercase();
    let part = |p: &str| !p.is_empty() && p.len() <= 63 && !p.starts_with('-') && !p.ends_with('-') && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if d.is_empty() || (d.len() <= 200 && d.contains('.') && d.split('.').all(part) && d.parse::<std::net::IpAddr>().is_err()) {
        return Ok(d);
    }
    Err(format!("{d}: this is not a domain name"))
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(w): Json<Write>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || {
        if s.gates.get(&id).is_none() {
            return Err(missing());
        }
        let d = domain(&w.domain).map_err(bad)?;
        let (name, host) = (w.name.trim().to_string(), w.host.trim().to_string());
        if name.is_empty() || host.is_empty() {
            return Err(bad("a name and an address are needed"));
        }
        s.gates
            .change(|l| {
                let g = l.iter_mut().find(|g| g.id == id).ok_or("no such Gate")?;
                (g.name, g.host, g.domain, g.spare, g.apps, g.sources) = (name, host, d, w.spare, w.apps, w.sources);
                Ok(())
            })
            .map_err(bad)?;
        tracing::info!("Gate réglé par {}", me.username);
        super::reconcile(&s);
        Ok(Json(all(&s)))
    })
    .await?
}

async fn remove(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    if s.gates.get(&id).is_none() {
        return Err(missing());
    }
    if let Some(l) = s.gates.link(&id) {
        l.forget().await;
    }
    blocking(move || {
        s.gates
            .change(|l| {
                l.retain(|g| g.id != id);
                Ok(())
            })
            .map_err(bad)?;
        tracing::info!("Gate retiré par {}", me.username);
        super::reconcile(&s);
        Ok(StatusCode::NO_CONTENT)
    })
    .await?
}

#[derive(Deserialize)]
struct Cut {
    line: String,
}

/// Coupe une ligne : l'entrée est désactivée, l'appli raccroche.
async fn cut(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(c): Json<Cut>) -> ApiResult<StatusCode> {
    require(me.admin)?;
    if s.gates.get(&id).is_none() {
        return Err(missing());
    }
    blocking(move || {
        if let Some(i) = c.line.strip_prefix("in:") {
            return super::close_input(&s, i).map(|()| StatusCode::NO_CONTENT).map_err(bad);
        }
        let (app, session) = c.line.strip_prefix("app:").and_then(|x| x.split_once(':')).ok_or_else(|| bad("no such line"))?;
        let a = s.apps.get(app).filter(|a| a.active).ok_or_else(|| bad("no such app"))?;
        let d = a.manifest.gate.as_ref().ok_or_else(|| bad("no such app"))?;
        let (code, v) = crate::ai::tell(a.manifest.port, &format!("{}/cut", d.path), &json!({ "id": session }), Duration::from_secs(5)).map_err(bad)?;
        if code >= 300 {
            return Err(bad(v.as_str().unwrap_or("the app refused")));
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await?
}

#[derive(Deserialize)]
struct Pause {
    on: bool,
}

async fn pause(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(p): Json<Pause>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    blocking(move || {
        s.gates
            .change(|l| {
                l.iter_mut().find(|g| g.id == id).ok_or("no such Gate")?.paused = p.on;
                Ok(())
            })
            .map_err(bad)?;
        tracing::warn!("Gate {} par {}", if p.on { "coupé" } else { "rétabli" }, me.username);
        super::reconcile(&s);
        Ok(Json(all(&s)))
    })
    .await?
}

/// La dernière version de Gate, prise sur GitHub par le Core et donnée par la liaison.
async fn update(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let link = s.gates.link(&id).ok_or_else(|| bad("Gate is not connected"))?;
    let (s2, has, l2) = (s.clone(), link.version.clone(), link.clone());
    let got = blocking(move || fetch(&s2, &has, &l2.system)).await?.map_err(bad)?;
    let version = match got {
        Some((version, bytes, sum)) => {
            link.program(&version, &bytes, &sum).await.map_err(bad)?;
            tracing::info!("Gate mis à jour en {version} par {}", me.username);
            version
        }
        None => link.version.clone(),
    };
    Ok(Json(json!({ "version": version, "was": link.version })))
}

type Program = (String, Vec<u8>, String);

/// Le programme de la dernière release ; rien : `has` l'est déjà.
fn fetch(s: &Shared, has: &str, system: &str) -> Result<Option<Program>, String> {
    let (agent, api, key) = (install::agent(), s.installer.api(), s.installer.core_key());
    let (release, f) = install::pick(&agent, &api, REPO, &key)?;
    *lock(&s.gates.latest) = Some(f.version.to_string());
    if semver::Version::parse(has).is_ok_and(|h| h >= f.version) {
        return Ok(None);
    }
    let kind = format!("gate-{}", if system.is_empty() { "linux-x86_64" } else { system });
    let a = f.assets.iter().find(|a| a.kind == kind).ok_or("this release has no program")?;
    let asset = release.assets.iter().find(|x| x.name == a.name).ok_or("this release has no program")?;
    let tmp = install::TempFile(s.data_dir.join(format!(".core-gate-{}", strata_core::new_id())));
    let sum = install::download(&agent, &install::asset_url(&api, REPO, asset.id), REPO, &key, &tmp.0, |_, _| {})?;
    if !sum.eq_ignore_ascii_case(a.sha256.trim()) {
        return Err("the download does not match its fingerprint".into());
    }
    Ok(Some((f.version.to_string(), std::fs::read(&tmp.0).map_err(|e| e.to_string())?, sum)))
}

/// Ce qu'une appli donne à quelqu'un de l'extérieur : son adresse sur Internet, et où vont le son
/// et l'image (TURN). `null` : elle ne passe pas par Gate.
async fn for_app(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only from this machine".into()));
    }
    let app = crate::sources::app_of(&headers).ok_or_else(|| bad("X-Strata-App is missing"))?;
    Ok(Json(match s.gates.of_app(&app) {
        Some((g, connected)) => {
            let host = format!("{app}.{}", g.domain);
            json!({ "url": format!("https://{host}"), "host": host, "turn": TURN, "https": 443, "connected": connected })
        }
        None => Value::Null,
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn domains() {
        assert_eq!(super::domain(" Gate.Exemple.fr. ").unwrap(), "gate.exemple.fr");
        assert_eq!(super::domain("").unwrap(), "");
        for d in ["gate", "10.0.0.1", "a b.fr", "-a.fr", "a..fr", "https://a.fr"] {
            assert!(super::domain(d).is_err(), "{d}");
        }
    }
}
