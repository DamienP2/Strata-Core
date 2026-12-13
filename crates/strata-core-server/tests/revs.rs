//! Le temps réel : la révision de chaque domaine augmente à chaque écriture, `/api/events` la
//! pousse, une écriture faite sur une révision dépassée est refusée (409).
use axum::{
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{header, HeaderMap, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf, time::Duration};
use strata_core_server::state::AppState;
use tower::ServiceExt;

const HOST: &str = "strata01.regie.exemple.fr";

struct Srv {
    dir: PathBuf,
    app: Router,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn request(method: &str, path: &str, cookie: Option<&str>, body: Option<Value>, rev: Option<&str>) -> Request<Body> {
    let host = if path == "/api/auth/setup" { "localhost:8080" } else { HOST };
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, host);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    if let Some(r) = rev {
        req = req.header("x-strata-rev", r);
    }
    match body {
        Some(b) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    }
}

impl Srv {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("strata-revs-{}", strata_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), format!(r#"{{"name":"Régie A","dnsName":"{HOST}","https":{{"mode":"proxy"}}}}"#)).unwrap();
        let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let app = strata_core_server::app(AppState::new(dir.clone()), None).layer(MockConnectInfo(lo));
        Srv { dir, app }
    }

    async fn call(&self, method: &str, path: &str, cookie: Option<&str>, body: Option<Value>, rev: Option<&str>) -> (StatusCode, HeaderMap, Value) {
        let res = self.app.clone().oneshot(request(method, path, cookie, body, rev)).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
        (status, headers, value)
    }

    async fn admin(&self) -> String {
        let (st, h, v) = self.call("POST", "/api/auth/setup", None, Some(json!({"username": "damien", "password": "password1"})), None).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        h.get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string()
    }

    async fn revs(&self) -> Value {
        self.call("GET", "/api/health", None, None, None).await.2["revs"].clone()
    }
}

#[tokio::test]
async fn each_write_raises_its_domain() {
    let srv = Srv::new();
    let admin = srv.admin().await;
    let before = srv.revs().await;
    for d in ["users", "hardware", "alerts", "server", "apps", "sources", "features", "access", "restart"] {
        assert!(before[d].as_u64().is_some(), "{d} missing from {before}");
    }
    let (st, _, v) = srv.call("POST", "/api/users", Some(&admin), Some(json!({"username": "claire", "password": "password1"})), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let after = srv.revs().await;
    assert!(after["users"].as_u64() > before["users"].as_u64());
    assert!(after["access"].as_u64() > before["access"].as_u64(), "a new account changes who sees what");
    // Les autres domaines ne bougent pas.
    assert_eq!(after["hardware"], before["hardware"]);
    assert_eq!(after["alerts"], before["alerts"]);
    // Une écriture refusée ne compte pas.
    let (st, _, _) = srv.call("POST", "/api/users", Some(&admin), Some(json!({"username": "claire", "password": "password1"})), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(srv.revs().await["users"], after["users"]);
    // Rien de redémarrer.
    assert_eq!(srv.call("GET", "/api/health", None, None, None).await.2["restart"], Value::Null);
}

#[tokio::test]
async fn a_write_on_an_old_revision_is_refused() {
    let srv = Srv::new();
    let admin = srv.admin().await;
    let (st, h, v) = srv.call("GET", "/api/health/alerts", Some(&admin), None, None).await;
    assert_eq!(st, StatusCode::OK);
    let rev = h.get("x-strata-rev").unwrap().to_str().unwrap().to_string();
    let mut settings = v["settings"].clone();
    settings["delaySecs"] = json!(45);
    // Sur la révision lue : accepté, et la nouvelle révision est donnée.
    let (st, h, v) = srv.call("PUT", "/api/health/alerts", Some(&admin), Some(settings.clone()), Some(&rev)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let new_rev = h.get("x-strata-rev").unwrap().to_str().unwrap().to_string();
    assert_ne!(new_rev, rev);
    // Un autre écrit sur la révision qu'il avait lue avant : refusé, rien n'est changé.
    settings["delaySecs"] = json!(90);
    let (st, _, _) = srv.call("PUT", "/api/health/alerts", Some(&admin), Some(settings.clone()), Some(&rev)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (_, h, v) = srv.call("GET", "/api/health/alerts", Some(&admin), None, None).await;
    assert_eq!(v["settings"]["delaySecs"], 45);
    assert_eq!(h.get("x-strata-rev").unwrap().to_str().unwrap(), new_rev);
    // Un essai (rien d'écrit) ne change pas la révision.
    let _ = srv.call("POST", "/api/health/alerts/test", Some(&admin), Some(settings.clone()), None).await;
    let (st, _, _) = srv.call("PUT", "/api/health/alerts", Some(&admin), Some(settings), Some(&new_rev)).await;
    assert_eq!(st, StatusCode::OK);
}

/// Le prochain morceau du flux d'événements.
async fn next(body: &mut Body) -> String {
    let f = tokio::time::timeout(Duration::from_secs(5), body.frame()).await.expect("an event").unwrap().unwrap();
    String::from_utf8_lossy(&f.into_data().unwrap()).to_string()
}

#[tokio::test]
async fn events_push_each_change() {
    let srv = Srv::new();
    let admin = srv.admin().await;
    // Sans connexion : refusé.
    let res = srv.app.clone().oneshot(request("GET", "/api/events", None, None, None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let res = srv.app.clone().oneshot(request("GET", "/api/events", Some(&admin), None, None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/event-stream"));
    let mut body = res.into_body();
    let first = next(&mut body).await;
    assert!(first.contains("event: revs") && first.contains("\"users\""), "{first}");
    let (st, _, _) = srv.call("POST", "/api/users", Some(&admin), Some(json!({"username": "hugo", "password": "password1"})), None).await;
    assert_eq!(st, StatusCode::OK);
    let mut seen = String::new();
    while !seen.contains("\"domain\":\"users\"") {
        seen.push_str(&next(&mut body).await);
    }
    let rev = srv.revs().await["users"].as_u64().unwrap();
    assert!(seen.contains(&format!("\"rev\":{rev}")), "{seen}");
}

#[tokio::test]
async fn a_hardware_switch_changes_only_itself() {
    let srv = Srv::new();
    let admin = srv.admin().await;
    let before = srv.revs().await["hardware"].as_u64().unwrap();
    let (st, _, v) = srv.call("PUT", "/api/hardware/switch", Some(&admin), Some(json!({"kind": "nmos", "on": false})), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(srv.revs().await["hardware"].as_u64().unwrap() > before);
    let (_, _, v) = srv.call("GET", "/api/hardware", Some(&admin), None, None).await;
    assert_eq!(v["config"]["nmos"]["enabled"], false);
    // L'annonce SAP n'a plus d'interrupteur : elle suit les appareils AES67 entendus.
    let (st, _, _) = srv.call("PUT", "/api/hardware/switch", Some(&admin), Some(json!({"kind": "sap", "on": true})), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // Un flux ou une destination qui n'existe pas, un interrupteur inconnu : refusés.
    let (st, _, _) = srv.call("PUT", "/api/hardware/switch", Some(&admin), Some(json!({"kind": "flow", "id": "nope", "on": true})), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _, _) = srv.call("PUT", "/api/hardware/switch", Some(&admin), Some(json!({"kind": "ndi", "id": "nope", "on": true})), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _, _) = srv.call("PUT", "/api/hardware/switch", Some(&admin), Some(json!({"kind": "what", "on": true})), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}
