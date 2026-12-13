//! Les sorties prises par un plugin, avec des cartes DeckLink simulées (`STRATA_FAKE_DECKLINK`) : une
//! source ne les écrase par aucune route. À part : les variables du serveur simulé sont celles de
//! ce binaire seul.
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
    // Ce binaire de test est à lui seul : la variable ne gêne aucun autre test.
    std::env::set_var("STRATA_FAKE_DECKLINK", "quad2,minimonitor");
    let dir = std::env::temp_dir().join(format!("strata-hw-{}", strata_core::new_id()));
    std::fs::create_dir_all(dir.join("shm")).unwrap();
    // Les entrées partagées : dans le dossier du test, pas dans /dev/shm.
    std::env::set_var("STRATA_SHARE_DIR", dir.join("shm"));
    // L'horloge : un PTP simulé, les fichiers du système écrits dans le dossier du test.
    std::env::set_var("STRATA_FAKE_CLOCK", "ptp");
    std::env::set_var("STRATA_FAKE_GPU", "nvidia,nouveau");
    std::env::set_var("STRATA_FAKE_NICS", "connectx");
    std::env::set_var("STRATA_SYSTEM_ROOT", dir.join("root"));
    let s = AppState::new(dir.clone());
    let admin = s.auth.add(NewUser { username: "admin".into(), display_name: String::new(), admin: true, password: Some("password1".into()) }).unwrap();
    let cookie = format!("strata_session={}", s.auth.open_session(&admin.id));
    let app = strata_core_server::app(s, None);
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    Srv { remote: app.layer(MockConnectInfo(far)), dir, cookie }
}

async fn call(app: &Router, method: &str, path: &str, host: &str, cookie: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, host);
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

/// Une sortie prise par un plugin installé : les anciennes routes (sortie SDI, flux ST 2110) n'y
/// routent pas de source, comme `/api/destinations/feed` ; refus 409 avec le plugin.
#[tokio::test]
async fn a_source_does_not_override_a_plugin_output() {
    let srv = server();
    let host = "strata.test";
    let c = Some(srv.cookie.as_str());
    let (_, v) = call(&srv.remote, "GET", "/api/hardware", host, c, None).await;
    let quad = v["decklink"]["cards"].as_array().unwrap().iter().find(|c| c["modelName"] == "DeckLink Quad 2").unwrap()["id"].as_str().unwrap().to_string();
    let cfg = json!({
        "cards": [{"id": quad, "name": "Plateau", "connectors": [{"function": "input"}, {"function": "output"}]}],
        "flows": [{"name": "PGM", "direction": "input", "essence": "video", "red": "239.10.9.1:5004"}],
    });
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(cfg)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Le plugin, et ses sorties : SDI 2 et un flux ST 2110 envoyé.
    let app = srv.dir.join("apps/graphics");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("strata-app.toml"),
        "id = \"graphics\"\nname = \"Graphics\"\nversion = \"0.7.1\"\nport = 8102\n\n[requires]\ncore = \">=0.1, <1\"\n",
    )
    .unwrap();
    let path = srv.dir.join("hardware.json");
    let mut hw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    hw["cards"][0]["connectors"][1]["plugin"] = json!("graphics");
    let mut flow = hw["flows"][0].clone();
    flow["id"] = json!("pgm");
    flow["direction"] = json!("output");
    flow["group"] = json!("");
    flow["plugin"] = json!("graphics");
    hw["flows"] = json!([flow]);
    std::fs::write(&path, serde_json::to_string_pretty(&hw).unwrap()).unwrap();

    let src = json!({"source": "pattern/bars"});
    let (st, v) = call(&srv.remote, "PUT", &format!("/api/hardware/outputs/{quad}/2/source"), host, c, Some(src.clone())).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert!(v.as_str().unwrap().contains("reserved for Graphics"), "{v}");
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware/flows/pgm/feed", host, c, Some(src.clone())).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert!(v.as_str().unwrap().contains("reserved for Graphics"), "{v}");
    let (st, _) = call(&srv.remote, "PUT", "/api/destinations/feed", host, c, Some(json!({"id": format!("sdi:{quad}/2"), "source": "pattern/bars"}))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (_, v) = call(&srv.remote, "GET", "/api/hardware", host, c, None).await;
    assert_eq!(v["config"]["cards"][0]["connectors"][1]["plugin"], "graphics", "the reservation stays");
    assert!(v["config"]["cards"][0]["connectors"][1]["source"].as_str().unwrap_or("").is_empty());

    // Le plugin désinstallé : la sortie se route de nouveau.
    std::fs::remove_dir_all(&app).unwrap();
    let (st, v) = call(&srv.remote, "PUT", &format!("/api/hardware/outputs/{quad}/2/source"), host, c, Some(src)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
}
