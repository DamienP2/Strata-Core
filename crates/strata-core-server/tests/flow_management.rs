//! Flux › Gestion des flux › Entrées (`/api/sources/inputs`), avec des cartes DeckLink simulées
//! (`STRATA_FAKE_DECKLINK`) : les entrées rangées par type, et les sorties qui les envoient. À part :
//! les variables du serveur simulé sont celles de ce binaire seul.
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
    let dir = std::env::temp_dir().join(format!("strata-manage-{}", strata_core::new_id()));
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

#[tokio::test]
async fn the_inputs_by_kind_and_the_outputs_that_send_them() {
    let srv = server();
    let c = Some(srv.cookie.as_str());
    let (st, _) = call(&srv.remote, "GET", "/api/sources/inputs", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "an administrator only");

    let (_, v) = call(&srv.remote, "GET", "/api/hardware", c, None).await;
    let quad = v["decklink"]["cards"].as_array().unwrap().iter().find(|c| c["modelName"] == "DeckLink Quad 2").unwrap()["id"].as_str().unwrap().to_string();
    let cfg = json!({
        "cards": [{"id": quad, "name": "Plateau", "connectors": [{"function": "input", "name": "Caméra 1"}, {"function": "output"}]}],
        "flows": [
            {"id": "cam1", "name": "CAM 1", "direction": "input", "essence": "video", "red": "239.21.23.1:20000", "enabled": true},
            {"id": "cam2", "name": "CAM 2", "direction": "input", "essence": "video", "red": "239.21.24.1:20000", "enabled": false},
        ],
    });
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", c, Some(cfg)).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Envoyer l'entrée SDI 1 sur la sortie SDI 2 (le « + » des entrées : la même route que Sorties).
    let (_, v) = call(&srv.remote, "GET", "/api/sources/inputs", c, None).await;
    let of = |v: &Value, key: &str| v["inputs"].as_array().unwrap().iter().find(|x| x["key"] == key).cloned().unwrap_or_else(|| panic!("{key}: {v}"));
    let sdi = of(&v, &format!("sdi/{quad}/1"));
    assert_eq!((sdi["kind"].as_str(), sdi["feed"].as_str()), (Some("sdi"), Some(format!("sdi/{quad}/1").as_str())));
    assert_eq!(sdi["usage"]["outputs"], json!([]));
    let (st, v) = call(&srv.remote, "PUT", "/api/destinations/feed", c, Some(json!({"id": format!("sdi:{quad}/2"), "source": sdi["feed"]}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let (st, v) = call(&srv.remote, "GET", "/api/sources/inputs", c, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(of(&v, &format!("sdi/{quad}/1"))["usage"]["outputs"], json!([format!("sdi:{quad}/2")]));
    let cam1 = of(&v, "2110in/cam1");
    assert_eq!((cam1["kind"].as_str(), cam1["feed"].as_str(), cam1["label"].as_str()), (Some("2110"), Some("2110/cam1"), Some("CAM 1")));
    let cam2 = of(&v, "2110in/cam2");
    assert_eq!((cam2["kind"].as_str(), cam2["enabled"].as_bool()), (Some("2110"), Some(true)), "a receiver has no switch: with its addresses, it receives");
    // Les sorties ne sont pas des entrées.
    assert!(v["inputs"].as_array().unwrap().iter().all(|x| x["kind"].is_string() && !x["key"].as_str().unwrap().contains("-out/")));
}

#[tokio::test]
async fn the_flows_of_a_card_no_longer_seen_are_hidden_and_kept() {
    let srv = server();
    let c = Some(srv.cookie.as_str());
    let (_, v) = call(&srv.remote, "GET", "/api/hardware", c, None).await;
    let quad = v["decklink"]["cards"].as_array().unwrap().iter().find(|c| c["modelName"] == "DeckLink Quad 2").unwrap()["id"].as_str().unwrap().to_string();
    // Une carte réglée un jour, que le pilote ne voit plus.
    let gone = "0BADCAFE";
    let cfg = json!({
        "cards": [
            {"id": quad, "name": "Plateau", "connectors": [{"function": "input"}, {"function": "output"}]},
            {"id": gone, "name": "Partie", "connectors": [{"function": "input"}, {"function": "output"}]},
        ],
    });
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", c, Some(cfg)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = call(&srv.remote, "GET", "/api/sources/inputs", c, None).await;
    let keys: Vec<&str> = v["inputs"].as_array().unwrap().iter().filter_map(|x| x["key"].as_str()).collect();
    assert!(keys.contains(&format!("sdi/{quad}/1").as_str()), "{keys:?}");
    assert!(!keys.iter().any(|k| k.contains(gone)), "hidden: {keys:?}");
    let (_, v) = call(&srv.remote, "GET", "/api/destinations", c, None).await;
    let ids: Vec<&str> = v["destinations"].as_array().unwrap().iter().filter_map(|x| x["id"].as_str()).collect();
    assert!(ids.contains(&format!("sdi:{quad}/2").as_str()), "{ids:?}");
    assert!(!ids.iter().any(|k| k.contains(gone)), "hidden: {ids:?}");
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/inputs", c, None).await;
    assert!(v["inputs"].as_array().unwrap().iter().all(|x| x["card"] != gone), "{v}");
    // Gardée dans les réglages : elle revient avec la carte.
    let (_, v) = call(&srv.remote, "GET", "/api/hardware", c, None).await;
    assert!(v["config"]["cards"].as_array().unwrap().iter().any(|x| x["id"] == gone), "kept");
}

#[tokio::test]
async fn a_thumbnail_wakes_an_unlinked_input() {
    let srv = server();
    let c = Some(srv.cookie.as_str());
    let (st, _) = call(&srv.remote, "GET", "/api/sources/thumb.jpg?source=2110in%2Fcam1", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "an administrator only");
    let (st, _) = call(&srv.remote, "GET", "/api/sources/thumb.jpg", c, None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "a source or a destination");

    let cfg = json!({
        "flows": [{"id": "cam1", "name": "CAM 1", "direction": "input", "essence": "video", "red": "239.21.23.1:20000", "enabled": true}],
    });
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", c, Some(cfg)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let standby = |v: &Value| v["sources"].as_array().unwrap().iter().find(|x| x["key"] == "2110in/cam1").cloned().unwrap_or_else(|| panic!("{v}"));
    let (_, v) = call(&srv.remote, "GET", "/api/sources?all=1", c, None).await;
    assert_eq!(standby(&v)["standby"], json!(true), "not linked: in standby");

    let read =
        |v: &Value| v["sources"].as_array().unwrap().iter().find(|x| x["key"] == "2110in/cam1").map(|x| (x["standby"].clone(), x["usedBy"].clone())).unwrap();
    // Ce qui n'existe pas ne réveille rien.
    for q in ["source=nothing", "dest=nothing"] {
        let (st, _) = call(&srv.remote, "GET", &format!("/api/sources/thumb.jpg?{q}"), c, None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{q}");
    }
    let (_, v) = call(&srv.remote, "GET", "/api/sources?all=1", c, None).await;
    assert_eq!(read(&v), (json!(true), Value::Null), "still in standby");
    // Regardée : pas encore d'image, mais elle est reçue, reliée ou non.
    let (st, _) = call(&srv.remote, "GET", "/api/sources/thumb.jpg?source=2110in%2Fcam1", c, None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = call(&srv.remote, "GET", "/api/sources?all=1", c, None).await;
    assert_eq!(read(&v), (json!(false), json!(["aperçu"])), "received while watched");
}
