//! Les entrées NDI choisies, NDI coupé dans les Fonctions, et la suppression d’un flux avec ses
//! liaisons (`POST /api/flows/delete`), avec des cartes DeckLink simulées.
use axum::{
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf};
use strata_core_server::{auth::NewUser, state::AppState};
use tower::ServiceExt;

struct Srv {
    dir: PathBuf,
    remote: Router,
    cookie: String,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn server() -> Srv {
    std::env::set_var("STRATA_FAKE_DECKLINK", "quad2");
    let dir = std::env::temp_dir().join(format!("strata-ndi-in-{}", strata_core::new_id()));
    std::fs::create_dir_all(dir.join("shm")).unwrap();
    std::env::set_var("STRATA_SHARE_DIR", dir.join("shm"));
    std::env::set_var("STRATA_FAKE_CLOCK", "ptp");
    std::env::set_var("STRATA_FAKE_NICS", "connectx");
    std::env::set_var("STRATA_SYSTEM_ROOT", dir.join("root"));
    let s = AppState::new(dir.clone());
    let admin = s.auth.add(NewUser { username: "admin".into(), display_name: String::new(), admin: true, password: Some("password1".into()) }).unwrap();
    let cookie = format!("strata_session={}", s.auth.open_session(&admin.id));
    let app = strata_core_server::app(s, None);
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    Srv { remote: app.layer(MockConnectInfo(far)), dir, cookie }
}

async fn call(app: &Router, method: &str, path: &str, cookie: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "strata.test");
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

const CAM: &str = "ndi-in/REGIE (Caméra 1)";
const GFX: &str = "ndi-in/GFX (PGM)";

struct Api<'a>(&'a Srv);

impl Api<'_> {
    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (st, v) = call(&self.0.remote, method, path, Some(&self.0.cookie), body).await;
        assert_eq!(st, StatusCode::OK, "{method} {path}: {v}");
        v
    }

    /// Les clés de `/api/sources` (`all` : aussi les coupées).
    async fn sources(&self, all: bool) -> Vec<String> {
        let v = self.ok("GET", if all { "/api/sources?all=1" } else { "/api/sources" }, None).await;
        v["sources"].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap().to_string()).collect()
    }

    /// Les nœuds et les liens du Routage.
    async fn graph(&self) -> (Vec<String>, Vec<(String, String)>) {
        let v = self.ok("GET", "/api/flows/graph", None).await;
        let text = |x: &Value| x.as_str().unwrap().to_string();
        let nodes = v["nodes"].as_array().unwrap().iter().map(|n| text(&n["id"])).collect();
        (nodes, v["links"].as_array().unwrap().iter().map(|l| (text(&l["from"]), text(&l["to"]))).collect())
    }

    async fn link(&self, from: &str, to: &str) {
        self.ok("POST", "/api/flows/link", Some(json!({ "from": from, "to": to }))).await;
    }

    async fn delete(&self, node: &str) -> StatusCode {
        call(&self.0.remote, "POST", "/api/flows/delete", Some(&self.0.cookie), Some(json!({ "node": node }))).await.0
    }

    async fn setup(&self) {
        let flow = |id: &str, dir: &str, ip: &str| json!({"id": id, "name": id, "direction": dir, "essence": "video", "red": ip});
        let hw = json!({
            "ndiInputs": [{"id": "REGIE (Caméra 1)"}, {"id": "GFX (PGM)"}, {"id": "GFX (PGM)"}],
            "ndiOutputs": [{"id": "pgm", "name": "PGM"}, {"id": "aux", "name": "AUX"}],
            "flows": [flow("rx", "input", "239.21.23.1:20000"), flow("tx", "output", "239.21.23.2:20000")],
        });
        self.ok("PUT", "/api/hardware", Some(hw)).await;
        let streams = json!({
            "inputs": [{"id": "lyon", "name": "Lyon", "url": "udp://239.1.1.1:5000"}],
            "outputs": [{"id": "yt", "name": "YT", "url": "srt://127.0.0.1:9"}, {"id": "fb", "name": "FB", "url": "srt://127.0.0.1:10"}],
        });
        self.ok("PUT", "/api/streams", Some(streams)).await;
        self.ok("PUT", "/api/patterns", Some(json!({"generators": [{"id": "bars", "name": "Bars"}]}))).await;
    }
}

#[tokio::test]
async fn only_the_chosen_ndi_sources_exist() {
    let srv = server();
    let api = Api(&srv);
    api.setup().await;
    for all in [false, true] {
        let ndi: Vec<String> = api.sources(all).await.into_iter().filter(|k| k.starts_with("ndi-in/")).collect();
        assert_eq!(ndi, [CAM, GFX], "each one once, offline ones included (all: {all})");
    }
    let v = api.ok("GET", "/api/sources", None).await;
    let cam = v["sources"].as_array().unwrap().iter().find(|x| x["key"] == CAM).unwrap().clone();
    assert_eq!((&cam["offline"], &cam["state"]), (&json!(true), &json!("fault")), "absent from the network");
    // Reliée : en défaut, « hors ligne ».
    api.link(&format!("s:{CAM}"), "d:yt").await;
    let v = api.ok("GET", "/api/flows/graph", None).await;
    let cam = v["nodes"].as_array().unwrap().iter().find(|n| n["key"] == CAM).unwrap().clone();
    assert_eq!((&cam["state"], &cam["cause"]), (&json!("fault"), &json!("hors ligne")));
    // Une autre page, qui ne connaît pas la liste, ne l'efface pas.
    let mut hw = api.ok("GET", "/api/hardware", None).await["config"].clone();
    assert_eq!(hw["ndiInputs"].as_array().unwrap().len(), 2);
    hw.as_object_mut().unwrap().remove("ndiInputs");
    let v = api.ok("PUT", "/api/hardware", Some(hw)).await;
    assert_eq!(v["config"]["ndiInputs"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_new_2110_receiver_is_listed_before_it_has_an_address() {
    let srv = server();
    let api = Api(&srv);
    let flow = |id: &str, essence: &str, ip: &str| json!({"id": id, "group": "cam", "name": "CAM", "direction": "input", "essence": essence, "red": ip, "enabled": false});
    let hw = |ip: &str| json!({"flows": [flow("cam", "video", ip), flow("cam-audio", "audio", "0.0.0.0:0")]});
    api.ok("PUT", "/api/hardware", Some(hw("0.0.0.0:0"))).await;
    let node = |v: &Value| v["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "s:2110in/cam").cloned();
    let n = node(&api.ok("GET", "/api/flows/graph", None).await).expect("in Inputs and in the Routing");
    assert_eq!((&n["state"], &n["cause"], &n["label"], &n["audioOnly"]), (&json!("off"), &json!("sans adresse"), &json!("CAM"), &json!(false)));
    let v = api.ok("GET", "/api/sources?all=1", None).await;
    let src = v["sources"].as_array().unwrap().iter().find(|x| x["key"] == "2110in/cam").unwrap().clone();
    assert_eq!((&src["enabled"], &src["state"]), (&json!(false), &json!("off")));
    assert!(!api.sources(false).await.contains(&"2110in/cam".to_string()), "not a source for the plugins");
    // Ses adresses données : une source comme les autres.
    api.ok("PUT", "/api/hardware", Some(hw("239.21.23.1:20000"))).await;
    let n = node(&api.ok("GET", "/api/flows/graph", None).await).unwrap();
    assert_ne!(n["state"], "off", "on by itself");
    // Coupée : gardée, avec ses adresses.
    api.ok("PUT", "/api/sources/enabled", Some(json!({"key": "2110in/cam", "enabled": false}))).await;
    let cut = api.ok("GET", "/api/hardware", None).await["config"]["flows"][0].clone();
    assert_eq!((&cut["off"], &cut["enabled"], &cut["red"]), (&json!(true), &json!(false), &json!("239.21.23.1:20000")));
    let n = node(&api.ok("GET", "/api/flows/graph", None).await).unwrap();
    assert_eq!((&n["state"], &n["cause"], &n["enabled"]), (&json!("off"), &json!("coupée"), &json!(false)));
    assert!(!api.sources(false).await.contains(&"2110in/cam".to_string()));
    // Un réglage enregistré ne la rallume pas ; son interrupteur, si.
    api.ok("PUT", "/api/hardware", Some(hw("239.21.23.1:20000"))).await;
    let n = node(&api.ok("GET", "/api/flows/graph", None).await).unwrap();
    assert_eq!(n["cause"], "coupée");
    api.ok("PUT", "/api/sources/enabled", Some(json!({"key": "2110in/cam", "enabled": true}))).await;
    assert!(api.sources(false).await.contains(&"2110in/cam".to_string()));
}

#[tokio::test]
async fn ndi_off_hides_its_flows_and_keeps_their_links() {
    let srv = server();
    let api = Api(&srv);
    api.setup().await;
    let cam = format!("s:{CAM}");
    api.link(&cam, "d:yt").await;
    api.link("s:pattern/bars", "d:ndi:pgm").await;
    let before = api.graph().await;
    assert!(before.0.contains(&cam) && before.0.contains(&"d:ndi:pgm".to_string()), "{before:?}");
    api.ok("PUT", "/api/features/ndi", Some(json!({"on": false}))).await;
    for all in [false, true] {
        let v = api.sources(all).await;
        assert!(!v.iter().any(|k| k.starts_with("ndi")), "{v:?}");
        assert!(v.contains(&"pattern/bars".to_string()));
    }
    let (nodes, links) = api.graph().await;
    assert!(!nodes.iter().any(|n| n.contains("ndi")), "{nodes:?}");
    assert!(!links.iter().any(|(f, t)| f.contains("ndi") || t.contains("ndi")), "{links:?}");
    assert_eq!(api.ok("GET", "/api/hardware/ndi/sources", None).await["sources"], json!([]));
    let (st, _) = call(&srv.remote, "GET", "/api/hardware/ndi/X/preview.jpg", Some(&srv.cookie), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    api.ok("PUT", "/api/features/ndi", Some(json!({"on": true}))).await;
    assert_eq!(api.graph().await, before, "everything is back");
}

#[tokio::test]
async fn a_flow_is_deleted_with_its_links_and_nothing_else() {
    let srv = server();
    let api = Api(&srv);
    api.setup().await;
    let cam = format!("s:{CAM}");
    api.link(&cam, "d:yt").await;
    api.link(&cam, "d:ndi:pgm").await;
    api.link("s:pattern/bars", "d:fb").await;
    api.link("s:pattern/bars", "d:ndi:aux").await;
    api.ok("PUT", "/api/sources/meta", Some(json!({"key": CAM, "label": "Plateau"}))).await;

    assert_eq!(api.delete(&cam).await, StatusCode::OK);
    let (nodes, links) = api.graph().await;
    assert!(!nodes.contains(&cam) && nodes.contains(&"d:yt".to_string()));
    assert_eq!(links.len(), 2, "its links are gone, the others stay: {links:?}");
    let v = api.ok("GET", "/api/hardware", None).await["config"].clone();
    assert_eq!((v["ndiInputs"].clone(), v["ndiOutputs"][0]["source"].clone()), (json!([{"id": "GFX (PGM)"}]), json!("")));
    assert_eq!(v["flows"].as_array().unwrap().iter().filter(|f| f["direction"] == "input").count(), 1);
    // Choisie de nouveau : neuve, sans son ancien libellé.
    let mut hw = v.clone();
    hw["ndiInputs"].as_array_mut().unwrap().push(json!({"id": "REGIE (Caméra 1)"}));
    api.ok("PUT", "/api/hardware", Some(hw)).await;
    let v = api.ok("GET", "/api/sources", None).await;
    let back = v["sources"].as_array().unwrap().iter().find(|x| x["key"] == CAM).unwrap().clone();
    assert_eq!(back["label"], "REGIE (Caméra 1)");

    assert_eq!(api.delete("d:ndi:pgm").await, StatusCode::OK);
    // Une mire, même reliée à une sortie d'une fonction coupée.
    api.ok("PUT", "/api/features/ndi", Some(json!({"on": false}))).await;
    assert_eq!(api.delete("s:pattern/bars").await, StatusCode::OK);
    api.ok("PUT", "/api/features/ndi", Some(json!({"on": true}))).await;
    for node in ["s:2110in/rx", "d:2110:tx", "s:stream-in/lyon", "d:fb"] {
        assert_eq!(api.delete(node).await, StatusCode::OK, "{node}");
        assert_eq!(api.delete(node).await, StatusCode::NOT_FOUND, "{node}, twice");
    }
    let (mut nodes, links) = api.graph().await;
    nodes.retain(|n| !n.contains(":sdi"));
    nodes.sort();
    assert_eq!((nodes, links), (vec!["d:ndi:aux".to_string(), "d:yt".into(), format!("s:{GFX}"), cam], vec![]));
    // Le matériel ne se supprime pas ; un administrateur seulement.
    for node in ["s:sdi/x/1", "d:sdi:x/1", "s:aes67/239.1.1.1:5004", "s:plugin/air/A"] {
        assert_eq!(api.delete(node).await, StatusCode::BAD_REQUEST, "{node}");
    }
    let (st, _) = call(&srv.remote, "POST", "/api/flows/delete", None, Some(json!({"node": "d:yt"}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}
