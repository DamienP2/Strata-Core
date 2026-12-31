//! Les services d'IA (Réglages › Système › IA › Services) : les fournisseurs de modèles de langage
//! (Claude par l'API d'Anthropic, avec sa clé ; un LLM local compatible OpenAI, par son adresse), les
//! connecteurs MCP (adresse, jeton), et ce que chaque plugin a le droit d'utiliser.
//!
//! Les clés et les jetons sont gardés avec les réglages de l'IA (`ai.json`, lisible par le seul
//! compte du Core) et jamais renvoyés au navigateur (sa fin seulement : `…7f2a`). Un plugin demande
//! au Core ceux qu'il a le droit d'utiliser (`GET /api/ai/granted`, depuis la machine), avec leur
//! clé : il appelle le service lui-même.
//!
//! L'état de chacun est vérifié par le Core en s'y connectant (en fond, au plus toutes les minutes
//! quand la page le montre, et dès qu'il est ajouté) : Claude par la liste de ses modèles, un LLM
//! local par `/v1/models` (sinon `/api/tags` d'Ollama), un connecteur MCP (HTTP « streamable ») par
//! `initialize` puis `tools/list` (le nombre d'outils).
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Un fournisseur de modèles de langage.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// `anthropic` (Claude, une clé) ou `openai` (un LLM local compatible OpenAI, une adresse).
    pub kind: String,
    /// L'adresse de base (`http://10.0.3.40:11434`) ; Claude : celle de l'API d'Anthropic.
    pub url: String,
    /// Sa clé (Claude) : secrète.
    pub key: String,
    pub on: bool,
}

/// Un connecteur MCP.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Connector {
    pub id: String,
    pub name: String,
    pub url: String,
    /// Son jeton (`Authorization: Bearer`), s'il en faut un : secret.
    pub token: String,
}

pub const ANTHROPIC: &str = "https://api.anthropic.com";
pub const ANTHROPIC_VERSION: &str = "2026-10-21";

/// La fin d'un secret, pour le reconnaître sans le montrer (`…7f2a`) ; rien s'il est trop court.
pub fn hint(secret: &str) -> Option<String> {
    let n = secret.chars().count();
    (n >= 12).then(|| format!("…{}", secret.chars().skip(n - 4).collect::<String>()))
}

impl Provider {
    /// Tel que la page le montre : sans sa clé.
    pub fn public(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "kind": self.kind, "url": self.url, "key": !self.key.is_empty(), "hint": hint(&self.key), "on": self.on })
    }

    /// Tel qu'un plugin permis le reçoit : avec sa clé.
    pub fn granted(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "kind": self.kind, "url": self.url, "key": (!self.key.is_empty()).then_some(&self.key) })
    }
}

impl Connector {
    pub fn public(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "url": self.url, "token": !self.token.is_empty() })
    }

    pub fn granted(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "kind": "mcp", "url": self.url, "token": (!self.token.is_empty()).then_some(&self.token) })
    }
}

// ---------- L'état de chacun ----------

/// Ce que la dernière vérification a vu.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    /// `checking`, `ok`, `refused` (clé ou jeton refusés), `unreachable`, `error`.
    pub state: String,
    /// Un connecteur MCP : ses outils.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Ce qui a été vérifié (la clé ou l'adresse a changé : à revoir).
    #[serde(skip)]
    pub sig: String,
}

static HEALTH: Mutex<Option<HashMap<String, (Instant, Health)>>> = Mutex::new(None);

fn health_map() -> std::sync::MutexGuard<'static, Option<HashMap<String, (Instant, Health)>>> {
    HEALTH.lock().unwrap_or_else(|p| p.into_inner())
}

/// La dernière vérification d'un service ; `sig` : ce qu'il est maintenant.
pub fn health(id: &str, sig: &str) -> Health {
    match health_map().as_ref().and_then(|m| m.get(id)) {
        Some((_, h)) if h.sig == sig => h.clone(),
        _ => Health { state: "checking".into(), ..Health::default() },
    }
}

/// À revérifier : jamais vu, changé, ou plus vieux qu'une minute.
pub fn stale(id: &str, sig: &str) -> bool {
    health_map().as_ref().and_then(|m| m.get(id)).is_none_or(|(at, h)| h.sig != sig || at.elapsed() > Duration::from_secs(60))
}

fn put(id: &str, h: Health) {
    health_map().get_or_insert_with(HashMap::new).insert(id.to_string(), (Instant::now(), h));
}

pub fn forget(id: &str) {
    if let Some(m) = health_map().as_mut() {
        m.remove(id);
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .user_agent(format!("strata-core/{}", strata_core::VERSION))
        .build()
        .into()
}

fn sig_provider(p: &Provider) -> String {
    format!("{}|{}|{}", p.kind, p.url, crate::install::hex(ring::digest::digest(&ring::digest::SHA256, p.key.as_bytes()).as_ref()))
}

fn sig_connector(c: &Connector) -> String {
    format!("{}|{}", c.url, crate::install::hex(ring::digest::digest(&ring::digest::SHA256, c.token.as_bytes()).as_ref()))
}

pub fn provider_sig(p: &Provider) -> String {
    sig_provider(p)
}

pub fn connector_sig(c: &Connector) -> String {
    sig_connector(c)
}

/// Le code HTTP : 2xx bon, 401/403 refusé, le reste une erreur.
fn by_status(code: u16) -> Health {
    match code {
        200..=299 => Health { state: "ok".into(), ..Health::default() },
        401 | 403 => Health { state: "refused".into(), error: Some(format!("HTTP {code}")), ..Health::default() },
        c => Health { state: "error".into(), error: Some(format!("HTTP {c}")), ..Health::default() },
    }
}

fn unreachable(e: impl std::fmt::Display) -> Health {
    Health { state: "unreachable".into(), error: Some(e.to_string()), ..Health::default() }
}

/// Vérifie un fournisseur (bloquant, 10 s au plus).
pub fn check_provider(p: &Provider) -> Health {
    let a = agent();
    let base = p.url.trim_end_matches('/');
    let mut h = match p.kind.as_str() {
        "anthropic" => match a.get(&format!("{base}/v1/models")).header("x-api-key", &p.key).header("anthropic-version", ANTHROPIC_VERSION).call() {
            Ok(r) => by_status(r.status().as_u16()),
            Err(e) => unreachable(e),
        },
        _ => {
            let get = |path: &str| {
                let mut r = a.get(&format!("{base}{path}"));
                if !p.key.is_empty() {
                    r = r.header("authorization", &format!("Bearer {}", p.key));
                }
                r.call()
            };
            match get("/v1/models") {
                Ok(r) if r.status().is_success() => by_status(200),
                Ok(r) if r.status().as_u16() == 404 => match get("/api/tags") {
                    Ok(r) => by_status(r.status().as_u16()),
                    Err(e) => unreachable(e),
                },
                Ok(r) => by_status(r.status().as_u16()),
                Err(e) => unreachable(e),
            }
        }
    };
    h.sig = sig_provider(p);
    h
}

/// Les modèles d'une réponse de `/v1/models`, ou de `/api/tags` (Ollama).
fn names(v: &Value) -> Vec<String> {
    let l = v["data"].as_array().or(v["models"].as_array());
    let name = |m: &Value| m["id"].as_str().or(m["name"].as_str()).map(str::to_string);
    let mut l: Vec<String> = l.into_iter().flatten().filter_map(name).collect();
    l.sort();
    l
}

/// Ses modèles (bloquant, 10 s au plus).
pub fn models(p: &Provider) -> Result<Vec<String>, String> {
    let a = agent();
    let base = p.url.trim_end_matches('/');
    let paths: &[&str] = if p.kind == "anthropic" { &["/v1/models?limit=100"] } else { &["/v1/models", "/api/tags"] };
    let mut why = "no answer".to_string();
    for path in paths {
        let mut r = a.get(&format!("{base}{path}"));
        if p.kind == "anthropic" {
            r = r.header("x-api-key", &p.key).header("anthropic-version", ANTHROPIC_VERSION);
        } else if !p.key.is_empty() {
            r = r.header("authorization", &format!("Bearer {}", p.key));
        }
        match r.call() {
            Ok(mut r) if r.status().is_success() => {
                let b = r.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|e| e.to_string())?;
                let v: Value = serde_json::from_slice(&b).map_err(|_| "not a list of models".to_string())?;
                return Ok(names(&v));
            }
            Ok(r) => why = format!("HTTP {}", r.status().as_u16()),
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

/// Une réponse JSON-RPC à la requête `id`, en JSON ou en flux d'événements (`text/event-stream`).
fn rpc_answer(content_type: &str, body: impl Read, id: u64) -> Result<Value, String> {
    let matches = |v: &Value| v["id"].as_u64() == Some(id);
    if content_type.starts_with("text/event-stream") {
        for line in BufReader::new(body.take(8 << 20)).lines() {
            let line = line.map_err(|e| format!("the event stream was cut: {e}"))?;
            if let Some(data) = line.strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                    if matches(&v) {
                        return Ok(v);
                    }
                }
            }
        }
        return Err("no answer in the event stream".into());
    }
    let mut text = Vec::new();
    body.take(8 << 20).read_to_end(&mut text).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&text).map_err(|_| "not a JSON-RPC answer".to_string())?;
    let v = match v {
        Value::Array(list) => list.into_iter().find(|x| matches(x)).ok_or("no answer in the batch")?,
        v => v,
    };
    Ok(v)
}

/// Vérifie un connecteur MCP (HTTP « streamable ») : `initialize`, puis `tools/list` (bloquant).
pub fn check_connector(c: &Connector) -> Health {
    let mut h = match mcp_tools(c) {
        Ok(n) => Health { state: "ok".into(), tools: Some(n), ..Health::default() },
        Err(e) => e,
    };
    h.sig = sig_connector(c);
    h
}

fn mcp_tools(c: &Connector) -> Result<usize, Health> {
    let a = agent();
    let mut session: Option<String> = None;
    let call = |body: &Value, session: &Option<String>| {
        let mut r = a
            .post(&c.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-06-18");
        if !c.token.is_empty() {
            r = r.header("authorization", &format!("Bearer {}", c.token));
        }
        if let Some(s) = session {
            r = r.header("mcp-session-id", s);
        }
        r.send(body.to_string().as_bytes())
    };
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "strata-core", "version": strata_core::VERSION}}});
    let r = call(&init, &session).map_err(unreachable)?;
    let code = r.status().as_u16();
    if !(200..300).contains(&code) {
        return Err(by_status(code));
    }
    session = r.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(str::to_string);
    let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let v = rpc_answer(&ct, r.into_body().into_reader(), 1).map_err(|e| Health { state: "error".into(), error: Some(e), ..Health::default() })?;
    if v.get("error").is_some() {
        return Err(Health { state: "error".into(), error: Some(v["error"]["message"].as_str().unwrap_or("initialize refused").into()), ..Health::default() });
    }
    let _ = call(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), &session);
    let mut tools = 0;
    let mut cursor: Option<String> = None;
    for page in 0..10u64 {
        let params = match &cursor {
            Some(c) => json!({ "cursor": c }),
            None => json!({}),
        };
        let r = call(&json!({"jsonrpc": "2.0", "id": 2 + page, "method": "tools/list", "params": params}), &session).map_err(unreachable)?;
        let code = r.status().as_u16();
        if !(200..300).contains(&code) {
            return Err(by_status(code));
        }
        let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let v = rpc_answer(&ct, r.into_body().into_reader(), 2 + page).map_err(|e| Health { state: "error".into(), error: Some(e), ..Health::default() })?;
        tools += v["result"]["tools"].as_array().map_or(0, Vec::len);
        cursor = v["result"]["nextCursor"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    if let Some(s) = &session {
        let _ = a.delete(&c.url).header("mcp-session-id", s).call();
    }
    Ok(tools)
}

/// Vérifie en fond ce qui est à revoir.
pub fn refresh(providers: Vec<Provider>, connectors: Vec<Connector>, force: bool, done: impl FnOnce() + Send + 'static) {
    let providers: Vec<Provider> = providers.into_iter().filter(|p| p.on && (force || stale(&p.id, &sig_provider(p)))).collect();
    let connectors: Vec<Connector> = connectors.into_iter().filter(|c| force || stale(&c.id, &sig_connector(c))).collect();
    if providers.is_empty() && connectors.is_empty() {
        return;
    }
    // Marqués tout de suite : une autre lecture de la page n'en relance pas.
    for p in &providers {
        if stale(&p.id, &sig_provider(p)) {
            put(&p.id, Health { state: "checking".into(), sig: sig_provider(p), ..Health::default() });
        }
    }
    for c in &connectors {
        if stale(&c.id, &sig_connector(c)) {
            put(&c.id, Health { state: "checking".into(), sig: sig_connector(c), ..Health::default() });
        }
    }
    let _ = std::thread::Builder::new().name("ai-services".into()).spawn(move || {
        for p in &providers {
            put(&p.id, check_provider(p));
        }
        for c in &connectors {
            put(&c.id, check_connector(c));
        }
        done();
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// Un petit serveur HTTP local : chaque requête (méthode, chemin, en-têtes, corps) passe à
    /// `answer`, qui rend (code, type, corps) ; il s'arrête avec le test.
    pub fn serve(answer: impl Fn(&str, &str, &[(String, String)], &[u8]) -> (u16, String, Vec<u8>) + Send + Sync + 'static) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let answer = std::sync::Arc::new(answer);
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let answer = answer.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    let mut s = s;
                    loop {
                        let mut first = String::new();
                        if r.read_line(&mut first).unwrap_or(0) == 0 {
                            return;
                        }
                        let mut parts = first.split_whitespace();
                        let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                        let mut headers = Vec::new();
                        let mut len = 0usize;
                        loop {
                            let mut l = String::new();
                            r.read_line(&mut l).unwrap();
                            let l = l.trim_end();
                            if l.is_empty() {
                                break;
                            }
                            if let Some((k, v)) = l.split_once(':') {
                                let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_string());
                                if k == "content-length" {
                                    len = v.parse().unwrap_or(0);
                                }
                                headers.push((k, v));
                            }
                        }
                        let mut body = vec![0u8; len];
                        r.read_exact(&mut body).unwrap();
                        let (code, ct, out) = answer(&method, &path, &headers, &body);
                        let head = format!("HTTP/1.1 {code} X\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nmcp-session-id: s1\r\n\r\n", out.len());
                        if s.write_all(head.as_bytes()).and_then(|_| s.write_all(&out)).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        port
    }

    #[test]
    fn a_secret_is_never_shown_whole() {
        let p = Provider {
            id: "p1".into(),
            name: "Claude".into(),
            kind: "anthropic".into(),
            url: ANTHROPIC.into(),
            key: "sk-ant-api03-secret-7f2a".into(),
            on: true,
        };
        let shown = p.public().to_string();
        assert!(!shown.contains("secret") && shown.contains("…7f2a"), "{shown}");
        assert_eq!(hint("short"), None);
        let c = Connector { id: "c1".into(), name: "R".into(), url: "https://x".into(), token: "tok-very-secret".into() };
        assert!(!c.public().to_string().contains("secret"));
        // Le plugin permis, lui, la reçoit.
        assert_eq!(p.granted()["key"], "sk-ant-api03-secret-7f2a");
    }

    #[test]
    fn models_are_listed() {
        assert_eq!(names(&json!({ "data": [{ "id": "b" }, { "id": "a" }] })), ["a", "b"]);
        assert_eq!(names(&json!({ "models": [{ "name": "llama3:8b" }] })), ["llama3:8b"]);
        assert!(names(&json!({ "error": 1 })).is_empty());
    }

    #[test]
    fn providers_and_mcp_connectors_are_checked() {
        let port = serve(|method, path, headers, body| {
            let h = |k: &str| headers.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str()).unwrap_or("");
            match (method, path) {
                ("GET", "/v1/models") if h("x-api-key") == "good" && h("anthropic-version") == ANTHROPIC_VERSION => {
                    (200, "application/json".into(), b"{\"data\":[]}".to_vec())
                }
                ("GET", "/v1/models") if !h("x-api-key").is_empty() => (401, "application/json".into(), b"{}".to_vec()),
                ("GET", "/v1/models") => (404, "text/plain".into(), Vec::new()),
                ("GET", "/api/tags") => (200, "application/json".into(), b"{\"models\":[]}".to_vec()),
                ("POST", "/mcp") => {
                    if h("authorization") != "Bearer t" {
                        return (401, "application/json".into(), Vec::new());
                    }
                    let v: Value = serde_json::from_slice(body).unwrap();
                    match v["method"].as_str().unwrap() {
                        "initialize" => {
                            (200, "application/json".into(), json!({"jsonrpc": "2.0", "id": v["id"], "result": {"capabilities": {}}}).to_string().into_bytes())
                        }
                        "notifications/initialized" => (202, "application/json".into(), Vec::new()),
                        "tools/list" if v["params"]["cursor"].is_null() => {
                            let r = json!({"jsonrpc": "2.0", "id": v["id"], "result": {"tools": [{"name": "a"}, {"name": "b"}], "nextCursor": "p2"}});
                            (200, "text/event-stream".into(), format!("event: message\ndata: {r}\n\n").into_bytes())
                        }
                        "tools/list" => (
                            200,
                            "application/json".into(),
                            json!({"jsonrpc": "2.0", "id": v["id"], "result": {"tools": [{"name": "c"}]}}).to_string().into_bytes(),
                        ),
                        _ => (400, "application/json".into(), Vec::new()),
                    }
                }
                ("DELETE", "/mcp") => (200, "text/plain".into(), Vec::new()),
                _ => (404, "text/plain".into(), Vec::new()),
            }
        });
        let base = format!("http://127.0.0.1:{port}");
        let claude = |key: &str| Provider { id: "p".into(), kind: "anthropic".into(), url: base.clone(), key: key.into(), on: true, ..Default::default() };
        assert_eq!(check_provider(&claude("good")).state, "ok");
        assert_eq!(check_provider(&claude("bad")).state, "refused");
        // Un LLM local sans /v1/models : Ollama.
        let local = Provider { id: "l".into(), kind: "openai".into(), url: base.clone(), on: true, ..Default::default() };
        assert_eq!(check_provider(&local).state, "ok");
        let mcp = Connector { id: "c".into(), name: "R".into(), url: format!("{base}/mcp"), token: "t".into() };
        let h = check_connector(&mcp);
        assert_eq!((h.state.as_str(), h.tools), ("ok", Some(3)), "{h:?}");
        assert_eq!(check_connector(&Connector { token: "x".into(), ..mcp.clone() }).state, "refused");
        assert_eq!(check_connector(&Connector { url: "http://127.0.0.1:1/mcp".into(), ..mcp }).state, "unreachable");
    }
}
