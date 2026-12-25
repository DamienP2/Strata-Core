//! Un plugin à entrées multiples (`[inputs] multiple = true`, Probe) : dans Flux › Routage, relier
//! une source à son port « + » lui crée une entrée, couper une entrée la retire ; annuler les deux.
//! Un plugin à entrées fixes n'a pas de « + ».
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

/// Ses entrées : (id, source).
type Inputs = Arc<Mutex<Vec<(String, String)>>>;

/// Un plugin qui tient ses entrées : `GET`, `POST`, `PUT <id>`, `DELETE <id>` sur `/strata/inputs`.
fn plugin(inputs: Inputs) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let inputs = inputs.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut s = s;
                loop {
                    let mut first = String::new();
                    if r.read_line(&mut first).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut it = first.split_whitespace();
                    let method = it.next().unwrap_or("").to_string();
                    let path = it.next().unwrap_or("").to_string();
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
                    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let mut l = inputs.lock().unwrap();
                    let id = path.strip_prefix("/strata/inputs/").unwrap_or("").to_string();
                    let (code, out) = match (method.as_str(), path.as_str()) {
                        ("GET", "/strata/inputs") => {
                            let list: Vec<Value> = l.iter().map(|(id, src)| json!({"id": id, "name": src, "source": src})).collect();
                            (200, json!({ "inputs": list }))
                        }
                        ("POST", "/strata/inputs") => {
                            let n = l.iter().filter_map(|x| x.0.parse::<u32>().ok()).max().unwrap_or(0) + 1;
                            l.push((n.to_string(), body["source"].as_str().unwrap_or("").to_string()));
                            (200, json!({ "id": n.to_string() }))
                        }
                        ("PUT", _) if !id.is_empty() => match l.iter_mut().find(|x| x.0 == id) {
                            Some(x) => {
                                x.1 = body["source"].as_str().unwrap_or("").to_string();
                                (200, json!({}))
                            }
                            None => (404, json!({"error": "no such input"})),
                        },
                        ("DELETE", _) if !id.is_empty() => {
                            l.retain(|x| x.0 != id);
                            (200, json!({}))
                        }
                        _ => (404, json!({})),
                    };
                    drop(l);
                    let out = out.to_string();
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

struct Srv {
    dir: PathBuf,
    app: Router,
    /// Le même, appelé depuis la machine.
    here: Router,
    cookie: String,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn server(port: u16, multiple: bool) -> Srv {
    for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::remove_var(k);
    }
    let dir = std::env::temp_dir().join(format!("strata-multi-{}", strata_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Trois récepteurs ST 2110 : trois sources.
    let flow = |id: &str, n: u8| json!({"id": id, "name": id.to_uppercase(), "direction": "input", "essence": "video", "red": format!("239.21.9.{n}:20000"), "enabled": true});
    std::fs::write(dir.join("hardware.json"), json!({ "flows": [flow("cam1", 1), flow("cam2", 2), flow("cam3", 3)] }).to_string()).unwrap();
    let app = dir.join("apps/probe");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("strata-app.toml"),
        format!(
            "id = \"probe\"\nname = \"Probe\"\nversion = \"0.2.0\"\nport = {port}\n\n[requires]\ncore = \">=0.1, <1\"\n\n[inputs]\npath = \"/strata/inputs\"\nmultiple = {multiple}\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("apps.json"), r#"{"active": ["probe"]}"#).unwrap();
    let s = AppState::new(dir.clone());
    let admin = s.auth.add(NewUser { username: "admin".into(), display_name: String::new(), admin: true, password: Some("password1".into()) }).unwrap();
    let cookie = format!("strata_session={}", s.auth.open_session(&admin.id));
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    let near: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    let app = strata_core_server::app(s, None);
    Srv { here: app.clone().layer(MockConnectInfo(near)), app: app.layer(MockConnectInfo(far)), dir, cookie }
}

/// Les ports d'entrée de Probe dans le graphe, et d'où vient chacun.
async fn ports(srv: &Srv) -> Vec<(String, String)> {
    let (st, g) = call(&srv.app, "GET", "/api/flows/graph", Some(&srv.cookie), None).await;
    assert_eq!(st, StatusCode::OK, "{g}");
    let node = g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "p:probe").cloned().unwrap_or_else(|| panic!("no Probe: {g}"));
    node["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let port = i["port"].as_str().unwrap().to_string();
            let from = g["links"].as_array().unwrap().iter().find(|l| l["to"] == port).map_or(String::new(), |l| l["from"].as_str().unwrap().to_string());
            (port, from)
        })
        .collect()
}

#[tokio::test]
async fn as_many_inputs_as_linked_sources() {
    let inputs: Inputs = Arc::default();
    let srv = server(plugin(inputs.clone()), true);
    let c = Some(srv.cookie.as_str());
    assert_eq!(ports(&srv).await, [("i:probe/+".to_string(), String::new())], "only its + port");

    // Trois sources reliées au « + » : trois entrées chez le plugin.
    let mut made = Vec::new();
    for cam in ["cam1", "cam2", "cam3"] {
        let (st, v) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/+", "from": format!("s:2110in/{cam}")}))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["previous"]["from"], "", "{v}");
        made.push(v["previous"]["to"].as_str().unwrap().to_string());
    }
    assert_eq!(made, ["i:probe/1", "i:probe/2", "i:probe/3"], "previous names the input made");
    assert_eq!(inputs.lock().unwrap().iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["2110in/cam1", "2110in/cam2", "2110in/cam3"]);
    let p = ports(&srv).await;
    assert_eq!(p.len(), 4, "{p:?}");
    assert_eq!(p[1], ("i:probe/2".to_string(), "s:2110in/cam2".to_string()));
    assert_eq!(p[3].0, "i:probe/+", "the + port stays free");

    // Une source déjà reliée : rien de plus.
    let (st, v) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/+", "from": "s:2110in/cam2"}))).await;
    assert_eq!(
        (st, v["previous"]["to"].as_str(), v["previous"]["from"].as_str()),
        (StatusCode::OK, Some("i:probe/2"), Some("s:2110in/cam2")),
        "nothing to undo: {v}"
    );
    assert_eq!(inputs.lock().unwrap().len(), 3);

    // Couper une entrée la retire ; annuler (relier ce qu'elle avait) en recrée une.
    let (st, v) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/2", "from": ""}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["previous"], json!({"to": "i:probe/2", "from": "s:2110in/cam2", "enabled": null}));
    assert_eq!(inputs.lock().unwrap().iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["1", "3"]);
    let (st, v) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/2", "from": "s:2110in/cam2", "force": true}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["previous"]["to"], "i:probe/4", "a new input");
    // Annuler un ajout : le couper.
    let (st, _) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/4", "from": "", "force": true}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(inputs.lock().unwrap().len(), 2);

    // Changer la source d'une entrée : la même entrée.
    let (st, _) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/1", "from": "s:2110in/cam2"}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(inputs.lock().unwrap()[0], ("1".to_string(), "2110in/cam2".to_string()));

    // Réglages › Probe › Flux : ajouter et retirer aussi.
    let (st, v) = call(&srv.app, "POST", "/api/apps/probe/inputs", c, Some(json!({"source": "2110in/cam1"}))).await;
    assert_eq!((st, v["id"].as_str()), (StatusCode::OK, Some("4")), "{v}");
    let (st, _) = call(&srv.app, "DELETE", "/api/apps/probe/inputs/4", c, None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&srv.app, "POST", "/api/apps/probe/inputs", c, Some(json!({"source": "2110in/nope"}))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(&srv.app, "POST", "/api/apps/probe/inputs", None, Some(json!({"source": "2110in/cam1"}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(inputs.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_fixed_list_has_no_plus_port() {
    let inputs: Inputs = Arc::new(Mutex::new(vec![("E".into(), String::new())]));
    let srv = server(plugin(inputs.clone()), false);
    let c = Some(srv.cookie.as_str());
    assert_eq!(ports(&srv).await, [("i:probe/E".to_string(), String::new())]);
    let (st, _) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/+", "from": "s:2110in/cam1"}))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(&srv.app, "POST", "/api/apps/probe/inputs", c, Some(json!({"source": "2110in/cam1"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // Couper une entrée fixe la garde, sans source.
    let (st, _) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/E", "from": "s:2110in/cam1"}))).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&srv.app, "POST", "/api/flows/link", c, Some(json!({"to": "i:probe/E", "from": ""}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(*inputs.lock().unwrap(), [("E".to_string(), String::new())]);
}

/// Une requête d'une appli (`X-Strata-App`), à l'adresse de la machine.
async fn as_app(router: &Router, name: &str, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1")
        .header("x-strata-app", name)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_plugin_changes_the_source_of_its_own_inputs_only() {
    let inputs: Inputs = Arc::new(Mutex::new(vec![("E".into(), String::new())]));
    let srv = server(plugin(inputs.clone()), false);
    let (list, one) = ("/api/apps/probe/inputs", "/api/apps/probe/inputs/E");
    let (st, v) = as_app(&srv.here, "probe", "GET", list, Value::Null).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["sources"].as_array().map(Vec::len), Some(3), "{v}");
    let (st, v) = as_app(&srv.here, "probe", "PUT", one, json!({"source": "2110in/cam1", "force": true})).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(inputs.lock().unwrap()[0].1, "2110in/cam1");
    assert_eq!(ports(&srv).await, [("i:probe/E".to_string(), "s:2110in/cam1".to_string())], "the same link as in Routing");
    // Une source inconnue, une autre appli, une autre machine : refusé, rien de changé.
    let other = json!({"source": "2110in/cam2", "force": true});
    let (st, _) = as_app(&srv.here, "probe", "PUT", one, json!({"source": "2110in/nope"})).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = as_app(&srv.here, "air", "PUT", one, other.clone()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "not an active app");
    let (st, _) = as_app(&srv.app, "probe", "PUT", one, other.clone()).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "from another machine");
    assert_eq!(inputs.lock().unwrap()[0].1, "2110in/cam1");
}
