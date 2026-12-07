//! Le service MOS de bout en bout : les conducteurs pour les applis (attente longue), l'état des
//! éléments vers la rédaction, les réglages (administrateurs).
use axum::{
    body::Body,
    extract::connect_info::MockConnectInfo,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf};
use strata_core_server::state::{AppState, Shared};
use tower::ServiceExt;

struct Srv {
    dir: PathBuf,
    s: Shared,
    local: Router,
    remote: Router,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn server() -> Srv {
    let dir = std::env::temp_dir().join(format!("strata-mos-api-{}", strata_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), r#"{"name":"Régie A","dnsName":"strata01.regie.exemple.fr","https":{"mode":"proxy"}}"#).unwrap();
    let s = AppState::new(dir.clone());
    let app = strata_core_server::app(s.clone(), None);
    let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    Srv { local: app.clone().layer(MockConnectInfo(lo)), remote: app.layer(MockConnectInfo(far)), s, dir }
}

async fn call(app: &Router, method: &str, path: &str, host: &str, cookie: Option<&str>, body: Option<Value>) -> (StatusCode, Option<String>, Value) {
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
    let cookie = res.headers().get(header::SET_COOKIE).map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, cookie, value)
}

const LOCAL: &str = "localhost:8080";
const NAMED: &str = "strata01.regie.exemple.fr";

fn ro_create(id: &str) -> String {
    format!(
        "<mos><mosID>strata.mos</mosID><ncsID>SAGA</ncsID><messageID>1</messageID><roCreate><roID>{id}</roID><roSlug>News</roSlug><story><storyID>S1</storyID><storySlug>Open</storySlug><item><itemID>I1</itemID><objID>graphics/lt</objID><mosID>strata.mos</mosID><itemChannel>CG1</itemChannel><mosExternalMetadata><mosSchema>urn:x</mosSchema><mosPayload><a k=\"v\"/></mosPayload></mosExternalMetadata></item></story></roCreate></mos>"
    )
}

#[tokio::test]
async fn mos_running_orders_for_the_apps() {
    let srv = server();
    // Seulement depuis la machine (ou un administrateur).
    let (st, _, _) = call(&srv.remote, "GET", "/api/mos/running-orders", NAMED, None, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, v) = call(&srv.local, "GET", "/api/mos/running-orders", LOCAL, None, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["enabled"].as_bool(), v["mosId"].as_str()), (Some(false), Some("strata.mos")));
    assert!(v["runningOrders"].as_array().unwrap().is_empty());
    let rev = v["rev"].as_u64().unwrap();

    // Rien ne change : « unchanged » au bout de l'attente.
    let (st, _, v) = call(&srv.local, "GET", &format!("/api/mos/running-orders?rev={rev}&wait=1"), LOCAL, None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v, json!({"rev": rev, "unchanged": true}));

    // Un conducteur arrive pendant l'attente : la réponse part aussitôt, complète.
    let s = srv.s.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let _ = tokio::task::spawn_blocking(move || strata_core_server::mos::handle(&s.mos, &ro_create("RO-9"), &Vec::new)).await;
    });
    let t = std::time::Instant::now();
    let (_, _, v) = call(&srv.local, "GET", &format!("/api/mos/running-orders?rev={rev}"), LOCAL, None, None).await;
    assert!(t.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(v["rev"].as_u64(), Some(rev + 1));
    let item = &v["runningOrders"][0]["stories"][0]["items"][0];
    assert_eq!(v["runningOrders"][0]["id"], "RO-9");
    assert!(v["runningOrders"][0]["updated"].as_i64().unwrap() > 0);
    assert_eq!(
        (item["id"].as_str(), item["objId"].as_str(), item["channel"].as_str(), item["mosId"].as_str()),
        (Some("I1"), Some("graphics/lt"), Some("CG1"), Some("strata.mos"))
    );
    assert_eq!(item["metadata"], json!([{"schema": "urn:x", "payload": "<a k=\"v\"/>"}]));
    assert!(item["xml"].as_str().unwrap().starts_with("<item><itemID>I1</itemID>"));
    // Un numéro ancien : tout de suite.
    let (_, _, v) = call(&srv.local, "GET", &format!("/api/mos/running-orders?rev={rev}&wait=25"), LOCAL, None, None).await;
    assert_eq!(v["runningOrders"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn mos_item_state_from_the_apps() {
    let srv = server();
    let body = |status: &str| json!({"roId": "RO-1", "storyId": "S1", "itemId": "I1", "objId": "o", "channel": "CG1", "status": status});
    let (st, _, _) = call(&srv.remote, "POST", "/api/mos/stat", NAMED, None, Some(body("PLAY"))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "only the apps of this server");
    let (st, _, _) = call(&srv.local, "POST", "/api/mos/stat", LOCAL, None, Some(body("PAUSE"))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _, _) = call(&srv.local, "POST", "/api/mos/stat", LOCAL, None, Some(json!({"roId": "", "storyId": "S1", "itemId": "I1", "status": "PLAY"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    for status in ["READY", "NOT READY", "PLAY", "stop"] {
        let (st, _, v) = call(&srv.local, "POST", "/api/mos/stat", LOCAL, None, Some(body(status))).await;
        assert_eq!(st, StatusCode::ACCEPTED);
        assert_eq!(v, json!({"queued": true}), "kept until a newsroom takes it");
    }
    // Une rédaction de ce serveur s'annonce : c'est à elle que l'état est envoyé.
    let (st, _, _) = call(&srv.remote, "POST", "/api/mos/ncs", NAMED, None, Some(json!({"ncsId": "strata.newsroom", "upperPort": 10641}))).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _, v) = call(&srv.local, "POST", "/api/mos/ncs", LOCAL, None, Some(json!({"ncsId": "strata.newsroom", "upperPort": 10641}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v, json!({"reporting": true}));
    let (st, _, _) = call(&srv.local, "POST", "/api/mos/ncs", LOCAL, None, Some(json!({"ncsId": "a b", "upperPort": 0}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mos_device_for_a_newsroom_of_this_server() {
    let srv = server();
    let (st, _, _) = call(&srv.remote, "GET", "/api/mos/device", NAMED, None, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "only the apps of this server");
    let (st, _, v) = call(&srv.local, "GET", "/api/mos/device?at=newsroom.example.org", LOCAL, None, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!((v["mosId"].as_str(), v["lowerPort"].as_u64(), v["upperPort"].as_u64()), (Some("strata.mos"), Some(10540), Some(10541)));
    assert_eq!(v["plugins"], json!([]), "no app with a MOS plugin");
    let (st, _, _) = call(&srv.local, "GET", "/api/mos/device?at=a%20b", LOCAL, None, None).await;
    assert_eq!(st, StatusCode::OK, "a strange address is left out");
}

#[tokio::test]
async fn mos_settings_for_administrators() {
    let srv = server();
    // Une appli qui déclare [mos] (arrêtée : ses objets ne se comptent pas).
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let app = srv.dir.join("apps").join("graphics");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("strata-app.toml"),
        format!("id = \"graphics\"\nname = \"Graphics\"\nversion = \"1.0.0\"\nport = {port}\n[requires]\ncore = \"*\"\n[mos]\nobjects = \"/strata/mos/objects\"\nplugin = \"/mos/plugin\"\n"),
    )
    .unwrap();
    std::fs::write(srv.dir.join("apps.json"), r#"{"active":["graphics"]}"#).unwrap();

    let (_, admin, _) = call(&srv.local, "POST", "/api/auth/setup", LOCAL, None, Some(json!({"username": "damien", "password": "password1"}))).await;
    let admin = admin.unwrap();
    let (st, _, _) = call(&srv.remote, "GET", "/api/mos", NAMED, None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _, v) = call(&srv.remote, "GET", "/api/mos", NAMED, Some(&admin), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["settings"],
        json!({"enabled": false, "mosId": "strata.mos", "ncsId": "", "lowerPort": 10540, "upperPort": 10541, "queryPort": 10542, "source": "local", "ncsHost": "", "ncsPort": 10541})
    );
    assert_eq!(v["status"]["state"], "off");
    let apps = v["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 1, "{v}");
    assert_eq!((apps[0]["id"].as_str(), apps[0]["plugin"].as_str()), (Some("graphics"), Some("/mos/plugin")));
    assert!(apps[0]["objects"].is_null(), "unreachable");
    assert_eq!(apps[0]["url"], format!("https://graphics.{NAMED}/mos/plugin"));
    assert_eq!(apps[0]["mode"], "shared", "a new server shares its device");

    // Les réglages : vérifiés, enregistrés (le plugin désactivé : rien n'écoute ici).
    let mut set = v["settings"].clone();
    let body = |set: &Value| json!({"settings": set, "apps": {"graphics": {"mode": "off"}}});
    set["upperPort"] = json!(10540);
    let (st, _, _) = call(&srv.remote, "PUT", "/api/mos", NAMED, Some(&admin), Some(body(&set))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    set["upperPort"] = json!(10541);
    set["mosId"] = json!("");
    let (st, _, _) = call(&srv.remote, "PUT", "/api/mos", NAMED, Some(&admin), Some(body(&set))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    set["mosId"] = json!("strata.regie-a");
    set["ncsId"] = json!("SAGA");
    let rev = srv.s.mos.rev();
    let (st, _, v) = call(&srv.remote, "PUT", "/api/mos", NAMED, Some(&admin), Some(body(&set))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["mosId"], "strata.regie-a");
    assert_eq!(v["apps"][0]["mode"], "off");
    assert_eq!(v["settings"]["enabled"], false, "no plugin shares the device");
    assert!(srv.s.mos.rev() > rev, "the apps see the new MOS ID");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(srv.dir.join("mos.json")).unwrap()).unwrap();
    assert_eq!(saved["ncsId"], "SAGA");
    let modes: Value = serde_json::from_str(&std::fs::read_to_string(srv.dir.join("mos").join("modes.json")).unwrap()).unwrap();
    assert_eq!(modes["apps"]["graphics"], "off");
}
