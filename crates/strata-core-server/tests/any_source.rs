//! Une appli qui lit n'importe quelle source (Probe) : toutes dans `/api/sources?all=1`, coupées
//! comprises ; la lire la réveille le temps de la lecture, sans rien relier ni changer d'un réglage,
//! et l'appli n'est pas dans le Routage.
use axum::{
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    time::{Duration, Instant},
};
use strata_core_server::{auth::NewUser, state::AppState};
use tower::ServiceExt;

struct Srv {
    dir: PathBuf,
    /// Appelé depuis la machine (les applis).
    local: Router,
    state: strata_core_server::state::Shared,
    remote: Router,
    cookie: String,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Un plugin qui dit ses canaux : Player B n'a pas de destination, il annonce son flux.
fn air() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            while r.read_line(&mut line).unwrap_or(0) > 2 {
                line.clear();
            }
            let out = json!({"channels": [{"id": "A", "name": "Player A", "many": true}, {"id": "B", "name": "Player B", "many": true, "flow": "air/B"}]})
                .to_string();
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{out}", out.len());
        }
    });
    port
}

fn server() -> Srv {
    for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::remove_var(k);
    }
    let dir = std::env::temp_dir().join(format!("strata-any-{}", strata_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let flow = |id: &str, enabled: bool, by: &str| json!({"id": id, "name": id.to_uppercase(), "direction": "input", "essence": "video", "red": "239.21.9.1:20000", "enabled": enabled, "setBy": by});
    std::fs::write(dir.join("hardware.json"), json!({ "flows": [flow("cam1", true, "")] }).to_string()).unwrap();
    std::fs::write(dir.join("patterns.json"), json!({ "generators": [{"id": "bars", "name": "MIRE", "enabled": false}] }).to_string()).unwrap();
    std::fs::write(
        dir.join("streams.json"),
        json!({ "inputs": [
            {"id": "cut", "name": "COUPÉE", "url": "srt://0.0.0.0:9101?mode=listener", "enabled": false, "opts": {"srtMode": "listener"}},
            {"id": "web", "name": "WEB", "url": "https://example.test/index.m3u8", "enabled": false},
        ] })
        .to_string(),
    )
    .unwrap();
    let app = |id: &str, more: &str| {
        let d = dir.join("apps").join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("strata-app.toml"), format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"0.4.0\"\n{more}")).unwrap();
    };
    app("probe", "port = 8130\n\n[requires]\ncore = \">=0.1, <1\"\n");
    app("air", &format!("port = {}\n\n[requires]\ncore = \">=0.1, <1\"\n\n[outputs]\nname = \"Sorties\"\nchannels = \"/strata/outputs\"\n", air()));
    std::fs::write(dir.join("apps.json"), r#"{"active": ["probe", "air"]}"#).unwrap();
    let s = AppState::new(dir.clone());
    let admin = s.auth.add(NewUser { username: "admin".into(), display_name: String::new(), admin: true, password: Some("password1".into()) }).unwrap();
    let cookie = format!("strata_session={}", s.auth.open_session(&admin.id));
    let app = strata_core_server::app(s.clone(), None);
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    let near: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    Srv { remote: app.clone().layer(MockConnectInfo(far)), local: app.layer(MockConnectInfo(near)), dir, cookie, state: s }
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

impl Srv {
    /// Comme Probe : depuis la machine, en se nommant.
    async fn probe(&self, path: &str) -> (StatusCode, Value) {
        let req = Request::builder().uri(path).header(header::HOST, "127.0.0.1:8443").header("x-strata-app", "probe");
        send(&self.local, req.body(Body::empty()).unwrap()).await
    }

    async fn graph(&self) -> Value {
        let req = Request::builder().uri("/api/flows/graph").header(header::HOST, "strata.test").header(header::COOKIE, &self.cookie);
        let (st, g) = send(&self.remote, req.body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK, "{g}");
        g
    }

    async fn state(&self, key: &str) -> String {
        let (_, v) = self.probe("/api/sources?all=1").await;
        let list = v["sources"].as_array().unwrap();
        list.iter().find(|x| x["key"] == key).unwrap_or_else(|| panic!("no {key}: {v}"))["state"].as_str().unwrap().to_string()
    }

    /// Les réglages du routage, tels qu'enregistrés.
    fn settings(&self) -> Vec<Option<Vec<u8>>> {
        ["hardware.json", "streams.json", "patterns.json", "dest-channels.json", "source-meta.json"]
            .iter()
            .map(|f| std::fs::read(self.dir.join(f)).ok())
            .collect()
    }
}

#[tokio::test]
async fn every_source_is_offered_and_wakes_when_read() {
    let srv = server();
    let g = srv.graph().await;
    let (st, v) = srv.probe("/api/sources?all=1").await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let find = |k: &str| v["sources"].as_array().unwrap().iter().find(|x| x["key"] == k).cloned().unwrap_or_else(|| panic!("no {k}: {v}"));
    assert_eq!(find("2110in/cam1")["standby"], true);
    assert_eq!((find("pattern/bars")["state"].as_str(), find("pattern/bars")["enabled"].as_bool()), (Some("standby"), Some(true)), "offered on demand");
    assert_eq!((find("stream-in/cut")["state"].as_str(), find("stream-in/cut")["enabled"].as_bool()), (Some("off"), Some(false)), "cut: listed, said so");
    assert_eq!((find("stream-in/cut")["protocol"].as_str(), find("stream-in/web")["protocol"].as_str()), (Some("srt"), Some("hls")));
    // Player B, sans destination : son flux annoncé en fait une source ; Player A, sans rien : non.
    assert_eq!((find("plugin/air/B")["label"].as_str(), find("plugin/air/B")["video"].as_str()), (Some("air · Player B"), Some("air/B")));
    assert!(!v.to_string().contains("plugin/air/A"));
    let air = g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "p:air").cloned().unwrap();
    assert_eq!(air["outputs"][1]["feed"], "air/B", "{air}");
    // Les autres applis (sans `all`) ne voient pas les coupées, comme avant.
    let (_, v) = srv.probe("/api/sources").await;
    assert!(!v.to_string().contains("stream-in/cut"), "{v}");

    // Lire une source en veille la réveille ; rien n'est relié, aucun réglage ne change.
    let before = srv.settings();
    let links = g["links"].clone();
    let (st, v) = srv.probe("/api/sources/status?all=1&source=pattern/bars").await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_ne!(srv.state("pattern/bars").await, "standby", "read by Probe");
    assert_eq!(srv.state("2110in/cam1").await, "standby", "the others still sleep");
    // Une source coupée se lit, sans se rallumer.
    let (st, _) = srv.probe("/api/sources/status?all=1&source=stream-in/cut").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(srv.state("stream-in/cut").await, "off");
    let (st, _) = srv.probe("/api/sources/status?source=stream-in/cut").await;
    assert_eq!(st, StatusCode::NOT_FOUND, "without all: as before");
    let g = srv.graph().await;
    assert_eq!(g["links"], links, "nothing linked");
    assert!(!g["nodes"].as_array().unwrap().iter().any(|n| n["id"] == "p:probe"), "Probe has nothing to link: {g}");
    let bars = g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "s:pattern/bars").cloned().unwrap();
    assert_ne!(bars["state"], "standby", "{bars}");
    assert_eq!(srv.settings(), before, "no setting written");
}

/// Plus lue : arrêtée. Attend pour de vrai (30 s) : `cargo test --test any_source -- --ignored`.
#[tokio::test]
#[ignore]
async fn a_source_left_by_probe_stops() {
    let srv = server();
    srv.probe("/api/sources/status?all=1&source=stream-in/web").await;
    let t0 = Instant::now();
    assert_ne!(srv.state("stream-in/web").await, "standby");
    while srv.state("stream-in/web").await != "standby" {
        assert!(t0.elapsed() < Duration::from_secs(40), "still on");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(t0.elapsed() > Duration::from_secs(28), "{:?}", t0.elapsed());
}

/// Le flux d'un player n'existe qu'au premier clip, et plus rien ne s'y écrit au noir : en veille,
/// puis reprise seule, la même source. Avec libmxl : `STRATA_MXL_LIB=… STRATA_MXL_DOMAIN=<à part>
/// cargo test --test any_source -- --ignored`.
#[tokio::test]
#[ignore]
async fn a_player_flow_comes_and_goes() {
    let mxl = std::sync::Arc::new(strata_mxl::Mxl::open().unwrap());
    let srv = server();
    assert!(srv.state.mxl.set(Ok(mxl.clone())).is_ok());
    srv.graph().await;
    let one = || async {
        let (_, v) = srv.probe("/api/sources?all=1").await;
        let mut x = v["sources"].as_array().unwrap().iter().find(|x| x["key"] == "plugin/air/B").cloned().unwrap_or_else(|| panic!("not listed: {v}"));
        let state = x["state"].take().as_str().unwrap().to_string();
        (state, x)
    };
    let (state, was) = one().await;
    assert_eq!(state, "standby", "no clip loaded yet");
    let f = strata_mxl::Video { width: 1280, height: 720, rate: (25, 1), interlaced: false };
    let mut w = mxl.video_writer(strata_mxl::flow_id("air/B"), "Air · B", &f).unwrap();
    let frame = vec![128u8; 1280 * 2 * 720];
    let mut play = |ms: u64| {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(ms) {
            let at = w.index_at(mxl.now_ns());
            let _ = w.write_uyvy_at(&frame, 2560, at);
            std::thread::sleep(Duration::from_millis(40));
        }
    };
    play(400);
    assert_eq!(one().await, ("active".into(), was.clone()), "a clip plays");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(one().await, ("standby".into(), was.clone()), "black: nothing written, the flow still open");
    play(400);
    assert_eq!(one().await, ("active".into(), was), "back by itself");
}
