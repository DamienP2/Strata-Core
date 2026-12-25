//! La convention multicast tenue par un plugin (Network) : le Core la lit chez lui quand il le
//! prévient, réattribue les adresses de ses flux envoyés, et refuse de la changer lui-même. Et les
//! récepteurs ST 2110, sans interrupteur : ils suivent leur connexion.
use axum::{
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use strata_core_server::{auth::NewUser, state::AppState};
use tower::ServiceExt;

/// Un plugin qui répond `GET /strata/convention` avec la convention qu'il tient.
fn plugin(conv: Arc<Mutex<Value>>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let conv = conv.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut s = s;
                loop {
                    let mut first = String::new();
                    if r.read_line(&mut first).unwrap_or(0) == 0 {
                        return;
                    }
                    let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                    let mut len = 0usize;
                    loop {
                        let mut l = String::new();
                        r.read_line(&mut l).unwrap();
                        let l = l.trim_end().to_ascii_lowercase();
                        if l.is_empty() {
                            break;
                        }
                        if let Some(v) = l.strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0u8; len];
                    r.read_exact(&mut body).unwrap();
                    let (code, out) = if path == "/strata/convention" {
                        (200, json!({ "convention": conv.lock().unwrap().clone() }).to_string())
                    } else {
                        (404, String::new())
                    };
                    let head = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n", out.len());
                    if s.write_all(head.as_bytes()).and_then(|_| s.write_all(out.as_bytes())).is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

async fn call(app: &Router, method: &str, path: &str, cookie: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:8080");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let req = match body {
        Some(b) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

struct Srv {
    dir: PathBuf,
    local: Router,
    remote: Router,
    cookie: String,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn server(with_plugin: Option<u16>) -> Srv {
    for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::remove_var(k);
    }
    let dir = std::env::temp_dir().join(format!("strata-conv-{}", strata_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Un flux envoyé à la convention par défaut ; un récepteur coupé à la main (d'avant), un autre
    // débranché par NMOS, un sans adresse.
    let flow = |id: &str, group: &str, dir: &str, red: &str, enabled: bool, set_by: &str| json!({"id": id, "name": group.to_uppercase(), "group": group, "direction": dir, "essence": "video", "red": red, "enabled": enabled, "setBy": set_by});
    let hw = json!({
        "flows": [
            flow("pgm", "pgm", "output", "239.21.1.1:20000", true, ""),
            flow("cam1", "cam1", "input", "239.21.9.1:20000", false, "damien"),
            flow("cam2", "cam2", "input", "239.21.9.2:20000", false, "nmos"),
            flow("cam3", "cam3", "input", "0.0.0.0:0", true, ""),
        ],
        "convention": {"prefix": 239, "e": {"video": 2, "audio": 3, "data": 4}, "r": {"a": 1, "b": 2}, "ids": [1, 254], "core": 1}
    });
    std::fs::write(dir.join("hardware.json"), hw.to_string()).unwrap();
    if let Some(port) = with_plugin {
        let app = dir.join("apps/network");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("strata-app.toml"),
            format!("id = \"network\"\nname = \"Network\"\nversion = \"0.3.0\"\nport = {port}\nconvention = \"/strata/convention\"\n\n[requires]\ncore = \">=0.1, <1\"\n"),
        )
        .unwrap();
        std::fs::write(dir.join("apps.json"), r#"{"active": ["network"]}"#).unwrap();
    }
    let s = AppState::new(dir.clone());
    let admin = s.auth.add(NewUser { username: "admin".into(), display_name: String::new(), admin: true, password: Some("password1".into()) }).unwrap();
    let cookie = format!("strata_session={}", s.auth.open_session(&admin.id));
    let app = strata_core_server::app(s, None);
    let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    Srv { local: app.clone().layer(MockConnectInfo(lo)), remote: app.layer(MockConnectInfo(far)), dir, cookie }
}

fn video_of<'a>(hw: &'a Value, id: &str) -> &'a Value {
    hw["config"]["flows"].as_array().unwrap().iter().find(|f| f["id"] == id).unwrap()
}

#[tokio::test]
async fn the_convention_follows_its_plugin() {
    let conv = Arc::new(Mutex::new(json!({"prefix": 239, "e": {"video": 2, "audio": 3, "data": 4}, "r": {"a": 1, "b": 2}, "ids": [1, 254], "core": 1})));
    let srv = server(Some(plugin(conv.clone())));
    let (st, v) = call(&srv.remote, "GET", "/api/hardware/convention", Some(&srv.cookie), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["from"], "network");
    // Changée dans Network, qui prévient le Core (depuis la machine) : les flux envoyés suivent.
    conv.lock().unwrap()["prefix"] = json!(235);
    conv.lock().unwrap()["core"] = json!(7);
    let (st, v) = call(&srv.remote, "POST", "/api/hardware/convention/changed", None, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    let (st, v) = call(&srv.local, "POST", "/api/hardware/convention/changed", None, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["convention"]["prefix"], 235);
    let (_, hw) = call(&srv.remote, "GET", "/api/hardware", Some(&srv.cookie), None).await;
    assert_eq!(video_of(&hw, "pgm")["red"], "235.21.7.1:20000");
    // Une convention invalide est ignorée.
    conv.lock().unwrap()["prefix"] = json!(12);
    call(&srv.local, "POST", "/api/hardware/convention/changed", None, None).await;
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/convention", Some(&srv.cookie), None).await;
    assert_eq!(v["convention"]["prefix"], 235);
    // Tenue par Network : le Core ne la change plus.
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware/convention", Some(&srv.cookie), Some(json!({"convention": v["convention"]}))).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
}

#[tokio::test]
async fn without_its_plugin_the_core_keeps_its_convention() {
    let srv = server(None);
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/convention", Some(&srv.cookie), None).await;
    assert!(v["from"].is_null());
    let (st, v) = call(&srv.local, "POST", "/api/hardware/convention/changed", None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["convention"]["prefix"], 239);
}

#[tokio::test]
async fn receivers_follow_their_connection() {
    let srv = server(None);
    let (_, hw) = call(&srv.remote, "GET", "/api/hardware", Some(&srv.cookie), None).await;
    // Coupé à la main d'avant, avec ses adresses : il reçoit. Débranché par NMOS : il attend.
    // Sans adresse : il ne reçoit rien (aucun groupe rejoint).
    assert_eq!(video_of(&hw, "cam1")["enabled"], true);
    assert_eq!(video_of(&hw, "cam2")["enabled"], false);
    assert_eq!(video_of(&hw, "cam3")["enabled"], false);
    // Son interrupteur : coupé, il garde ses adresses ; rallumé, il reçoit.
    for on in [false, true] {
        let (st, v) = call(&srv.remote, "PUT", "/api/hardware/switch", Some(&srv.cookie), Some(json!({"kind": "flow", "id": "cam1", "on": on}))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let (_, hw) = call(&srv.remote, "GET", "/api/hardware", Some(&srv.cookie), None).await;
        assert_eq!(video_of(&hw, "cam1")["enabled"], on);
        assert_ne!(video_of(&hw, "cam1")["red"], "0.0.0.0:0");
    }
    // Les réglages renvoyés tels quels : NMOS garde la main sur cam2 ; une adresse donnée ici branche cam3.
    let mut cfg = hw["config"].clone();
    for f in cfg["flows"].as_array_mut().unwrap() {
        f["enabled"] = json!(false);
        if f["id"] == "cam3" {
            f["red"] = json!("239.21.9.3:20000");
        }
    }
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", Some(&srv.cookie), Some(cfg)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, hw) = call(&srv.remote, "GET", "/api/hardware", Some(&srv.cookie), None).await;
    assert_eq!(video_of(&hw, "cam1")["enabled"], true);
    assert_eq!(video_of(&hw, "cam2")["enabled"], false);
    assert_eq!(video_of(&hw, "cam3")["enabled"], true);
}
