//! L'IA de bout en bout : un plugin qui déclare un besoin (`[[ai]]`), un catalogue d'essai servi par
//! un petit serveur local (téléchargement, empreinte vérifiée), le choix dit au plugin, ce qu'il a
//! chargé sur la page GPU, les services (secrets jamais renvoyés, permissions par plugin). À part :
//! les variables (catalogue, GPU simulés) sont celles de ce binaire seul.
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

/// Un petit serveur HTTP local : `answer(méthode, chemin, corps)` → (code, corps).
fn serve(answer: impl Fn(&str, &str, &[u8]) -> (u16, Vec<u8>) + Send + Sync + 'static) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let answer = Arc::new(answer);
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
                    let mut p = first.split_whitespace();
                    let (method, path) = (p.next().unwrap_or("").to_string(), p.next().unwrap_or("").to_string());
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
                    let (code, out) = answer(&method, &path, &body);
                    let head = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n", out.len());
                    if s.write_all(head.as_bytes()).and_then(|_| s.write_all(&out)).is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

fn sha(b: &[u8]) -> String {
    use std::fmt::Write;
    let d = ring::digest::digest(&ring::digest::SHA256, b);
    d.as_ref().iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

struct Srv {
    dir: PathBuf,
    local: Router,
    remote: Router,
    cookie: String,
    /// Ce que le plugin a reçu (chemin, corps).
    heard: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Drop for Srv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn call(app: &Router, method: &str, path: &str, cookie: Option<&str>, plugin: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:8080");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    if let Some(p) = plugin {
        req = req.header("x-strata-app", p);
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

const MODEL_A: &[u8] = b"fake onnx model A, a few bytes";
const MODEL_B: &[u8] = b"fake onnx model B";

fn server() -> Srv {
    for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::remove_var(k);
    }
    let dir = std::env::temp_dir().join(format!("strata-ai-{}", strata_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("STRATA_FAKE_GPU", "nvidia");
    // Les fichiers des modèles, servis en local.
    let files = serve(|_, path, _| match path {
        "/a.onnx" => (200, MODEL_A.to_vec()),
        "/b.onnx" => (200, MODEL_B.to_vec()),
        _ => (404, Vec::new()),
    });
    let catalog = json!({"models": [
        {"id": "matte-a", "name": "Matte A", "licence": "Apache-2.0", "source": "https://example.org/a", "runtime": "onnxruntime", "gpuMb": 500,
         "files": [{"name": "a.onnx", "url": format!("http://127.0.0.1:{files}/a.onnx"), "bytes": MODEL_A.len(), "sha256": sha(MODEL_A)}]},
        {"id": "matte-bad", "name": "Matte B", "licence": "Apache-2.0", "source": "https://example.org/b", "runtime": "onnxruntime", "gpuMb": 900,
         "files": [{"name": "b.onnx", "url": format!("http://127.0.0.1:{files}/b.onnx"), "bytes": MODEL_B.len(), "sha256": "0".repeat(64)}]},
        {"id": "matte-sdk", "name": "Matte SDK", "licence": "Propriétaire", "source": "https://example.org/sdk", "runtime": "tensorrt", "gpuMb": 1300, "key": true, "provided": true, "files": []},
        {"id": "matte-todo", "name": "Matte TODO", "licence": "MIT", "source": "https://example.org/t", "runtime": "onnxruntime", "gpuMb": 100,
         "files": [{"name": "t.onnx", "url": "", "bytes": 0, "sha256": ""}]}
    ]});
    let cat = dir.join("catalog.json");
    std::fs::write(&cat, catalog.to_string()).unwrap();
    std::env::set_var("STRATA_AI_CATALOG", &cat);
    // Le plugin : il écoute (lancé à part), et retient ce que le Core lui dit.
    let heard: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let h = heard.clone();
    let port = serve(move |_, path, body| {
        h.lock().unwrap().push((path.to_string(), serde_json::from_slice(body).unwrap_or(Value::Null)));
        if path == "/strata/ai/test" {
            return (200, br#"{"ms": 4.2}"#.to_vec());
        }
        (200, b"{}".to_vec())
    });
    let app = dir.join("apps/graphics");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("strata-app.toml"),
        format!(
            "id = \"graphics\"\nname = \"Graphics\"\nversion = \"0.7.1\"\nicon = \"layers\"\nport = {port}\n\n[requires]\ncore = \">=0.1, <1\"\n\n\
             [[ai]]\nid = \"people.matte\"\nname = \"Découpe des personnes\"\nmodels = [\"matte-a\", \"matte-bad\", \"matte-sdk\", \"matte-todo\"]\n\
             notify = \"/strata/ai\"\ntest = \"/strata/ai/test\"\n"
        ),
    )
    .unwrap();
    let other = dir.join("apps/livecut");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        other.join("strata-app.toml"),
        "id = \"livecut\"\nname = \"LiveCut\"\nversion = \"0.2.0\"\nport = 8101\n\n[requires]\ncore = \">=0.1, <1\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("apps.json"), r#"{"active": ["graphics", "livecut"]}"#).unwrap();
    let s = AppState::new(dir.clone());
    let admin = s.auth.add(NewUser { username: "admin".into(), display_name: String::new(), admin: true, password: Some("password1".into()) }).unwrap();
    let cookie = format!("strata_session={}", s.auth.open_session(&admin.id));
    let app = strata_core_server::app(s, None);
    let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    Srv { local: app.clone().layer(MockConnectInfo(lo)), remote: app.layer(MockConnectInfo(far)), dir, cookie, heard }
}

fn model<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["plugins"][0]["needs"][0]["models"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()
}

/// Attend que le modèle ne soit plus en téléchargement ; son état.
async fn settled(srv: &Srv, id: &str) -> Value {
    for _ in 0..100 {
        let (_, v) = call(&srv.remote, "GET", "/api/ai", Some(&srv.cookie), None, None).await;
        let m = model(&v, id).clone();
        if m["state"] != "dl" {
            return m;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("{id} never finished");
}

async fn heard(srv: &Srv, path: &str, pred: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        if let Some((_, b)) = srv.heard.lock().unwrap().iter().rev().find(|(p, b)| p == path && pred(b)) {
            return b.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    panic!("the plugin never heard {path}");
}

#[tokio::test]
async fn models_are_downloaded_checked_chosen_and_told() {
    let srv = server();
    let c = Some(srv.cookie.as_str());
    let (st, v) = call(&srv.remote, "GET", "/api/ai", c, None, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Le seul plugin qui déclare un besoin ; la carte simulée et sa mémoire libre.
    assert_eq!(v["plugins"].as_array().unwrap().len(), 1);
    assert_eq!(v["plugins"][0]["needs"][0]["active"], "matte-a", "the first model by default");
    assert!(v["gpu"]["freeMb"].as_u64().unwrap() > 0);
    assert_eq!(model(&v, "matte-a")["state"], "get");
    assert_eq!(model(&v, "matte-sdk")["state"], "provide");
    assert_eq!(model(&v, "matte-todo")["state"], "unavailable");
    assert_eq!(call(&srv.remote, "POST", "/api/ai/models/matte-todo/download", c, None, None).await.0, StatusCode::BAD_REQUEST);

    // Téléchargé, vérifié, en place.
    let (st, v) = call(&srv.remote, "POST", "/api/ai/models/matte-a/download", c, None, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let m = settled(&srv, "matte-a").await;
    assert_eq!(m["state"], "ready", "{m}");
    // Le modèle choisi (par défaut) est arrivé : le plugin le sait (pas encore prêt : pas de moteur).
    let told = heard(&srv, "/strata/ai", |_| true).await;
    assert_eq!((told["model"].as_str(), told["ready"].as_bool(), told["why"].as_str()), (Some("matte-a"), Some(false), Some("ONNX Runtime is not installed")));
    assert_eq!(std::fs::read(srv.dir.join("ai-models/matte-a/a.onnx")).unwrap(), MODEL_A);
    // Une autre empreinte : refusé, rien ne reste.
    call(&srv.remote, "POST", "/api/ai/models/matte-bad/download", c, None, None).await;
    let m = settled(&srv, "matte-bad").await;
    assert_eq!(m["state"], "get");
    assert!(m["error"].as_str().unwrap().contains("fingerprint"), "{m}");
    assert!(!srv.dir.join("ai-models/matte-bad").exists());
    assert!(std::fs::read_dir(srv.dir.join("ai-models")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with('.')));

    // Sans ONNX Runtime : pas de choix possible.
    let choose = json!({"app": "graphics", "need": "people.matte", "model": "matte-a"});
    let (st, v) = call(&srv.remote, "PUT", "/api/ai/choice", c, None, Some(choose.clone())).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v.as_str().unwrap().contains("ONNX Runtime"), "{v}");
    // Une installation d'ONNX Runtime (sa fiche et sa bibliothèque).
    let ort = srv.dir.join("gpu-libs/1.26.0");
    std::fs::create_dir_all(&ort).unwrap();
    std::fs::write(ort.join("libonnxruntime.so"), b"x").unwrap();
    std::fs::write(ort.join("strata-gpu-libs.json"), r#"{"onnxruntime": "1.26.0", "cuda": "12.9", "cudnn": "9.29", "bytes": 1}"#).unwrap();
    let (st, v) = call(&srv.remote, "PUT", "/api/ai/choice", c, None, Some(choose)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Dit au plugin, à chaud, avec le chemin de ses fichiers et la carte où le charger.
    let told = heard(&srv, "/strata/ai", |b| b["ready"] == true).await;
    assert_eq!((told["need"].as_str(), told["model"].as_str(), told["ready"].as_bool()), (Some("people.matte"), Some("matte-a"), Some(true)), "{told}");
    assert_eq!(told["files"]["a.onnx"].as_str().unwrap(), srv.dir.join("ai-models/matte-a/a.onnx").display().to_string());
    assert_eq!(told["runtime"], "onnxruntime");
    assert!(told["gpu"]["pci"].is_string(), "{told}");
    // Et dans son runtime (relu au démarrage).
    let (_, rt) = call(&srv.local, "GET", "/api/apps/graphics/runtime", None, None, None).await;
    assert_eq!(rt["ai"]["people.matte"]["model"], "matte-a", "{rt}");

    // Un modèle choisi ne s'efface pas.
    assert_eq!(call(&srv.remote, "DELETE", "/api/ai/models/matte-a", c, None, None).await.0, StatusCode::CONFLICT);

    // Essayé par le plugin.
    let (st, v) = call(&srv.remote, "POST", "/api/ai/test", c, None, Some(json!({"app": "graphics", "need": "people.matte", "model": "matte-a"}))).await;
    assert_eq!((st, v["ms"].as_f64()), (StatusCode::OK, Some(4.2)), "{v}");

    // Ce que le plugin a chargé : sur la page GPU, avec le tag IA.
    let loaded = json!({"need": "people.matte", "model": "matte-a", "memoryMb": 480});
    assert_eq!(
        call(&srv.remote, "POST", "/api/ai/loaded", None, Some("graphics"), Some(loaded.clone())).await.0,
        StatusCode::FORBIDDEN,
        "from the machine only"
    );
    let (st, v) = call(&srv.local, "POST", "/api/ai/loaded", None, Some("graphics"), Some(loaded)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, g) = call(&srv.remote, "GET", "/api/hardware/gpus", c, None, None).await;
    let ai: Vec<&Value> =
        g["gpus"].as_array().unwrap().iter().flat_map(|g| g["consumers"].as_array().unwrap()).filter(|c| c["work"] == json!(["ai"])).collect();
    assert_eq!(ai.len(), 1, "{g}");
    assert_eq!((ai[0]["app"].as_str(), ai[0]["memory"].as_u64()), (Some("graphics"), Some(480 << 20)));
    assert!(ai[0]["name"].as_str().unwrap().contains("Matte A"));
    let (_, v) = call(&srv.remote, "GET", "/api/ai", c, None, None).await;
    assert_eq!(v["plugins"][0]["needs"][0]["loaded"]["model"], "matte-a");
    // Un modèle qui n'est pas de ce besoin : refusé.
    let (st, _) = call(&srv.local, "POST", "/api/ai/loaded", None, Some("graphics"), Some(json!({"need": "people.matte", "model": "x"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn secrets_stay_on_the_server_and_plugins_get_what_they_may_use() {
    let srv = server();
    let c = Some(srv.cookie.as_str());
    // La clé de licence d'un modèle : gardée, jamais renvoyée.
    let key = "nvapi-licence-secret-0123456789";
    let (st, v) = call(&srv.remote, "PUT", "/api/ai/models/matte-sdk/licence", c, None, Some(json!({"key": key}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = call(&srv.remote, "GET", "/api/ai", c, None, None).await;
    assert!(!v.to_string().contains("licence-secret"), "{v}");
    assert_eq!(model(&v, "matte-sdk")["licenceKey"]["key"], true);
    assert_eq!(model(&v, "matte-sdk")["licenceKey"]["hint"], "…6789");

    // Un fournisseur et un connecteur.
    let (st, p) = call(&srv.remote, "POST", "/api/ai/providers", c, None, Some(json!({"kind": "anthropic", "key": "sk-ant-api03-very-secret-7f2a"}))).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let pid = p["id"].as_str().unwrap().to_string();
    let (st, k) = call(
        &srv.remote,
        "POST",
        "/api/ai/connectors",
        c,
        None,
        Some(json!({"name": "Rédaction", "url": "http://127.0.0.1:1/mcp", "token": "tok-also-secret"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{k}");
    let cid = k["id"].as_str().unwrap().to_string();
    assert_eq!(call(&srv.remote, "POST", "/api/ai/providers", c, None, Some(json!({"kind": "openai", "url": "ftp://x"}))).await.0, StatusCode::BAD_REQUEST);
    let (_, v) = call(&srv.remote, "GET", "/api/ai/services", c, None, None).await;
    let shown = v.to_string();
    assert!(!shown.contains("very-secret") && !shown.contains("also-secret"), "{shown}");
    assert_eq!(v["providers"][0]["hint"], "…7f2a");
    // Sur le disque : lisible du seul compte du Core.
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(srv.dir.join("ai.json")).unwrap().permissions().mode() & 0o777, 0o600);

    // Rien n'est permis tant qu'on n'a rien coché.
    let (st, v) = call(&srv.local, "GET", "/api/ai/granted", None, Some("graphics"), None).await;
    assert_eq!((st, v["services"].as_array().unwrap().len()), (StatusCode::OK, 0), "{v}");
    for (svc, on) in [(&pid, true), (&cid, true)] {
        let (st, v) = call(&srv.remote, "PUT", "/api/ai/access", c, None, Some(json!({"app": "graphics", "service": svc, "on": on}))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    let (_, v) = call(&srv.local, "GET", "/api/ai/granted", None, Some("graphics"), None).await;
    let list = v["services"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|s| s["key"] == "sk-ant-api03-very-secret-7f2a"));
    assert!(list.iter().any(|s| s["kind"] == "mcp" && s["token"] == "tok-also-secret"));
    // L'autre plugin : rien ; de l'extérieur : refusé.
    let (_, v) = call(&srv.local, "GET", "/api/ai/granted", None, Some("livecut"), None).await;
    assert!(v["services"].as_array().unwrap().is_empty());
    assert_eq!(call(&srv.remote, "GET", "/api/ai/granted", None, Some("graphics"), None).await.0, StatusCode::FORBIDDEN);
    // Coupé, puis retiré : plus donné.
    call(&srv.remote, "PATCH", &format!("/api/ai/providers/{pid}"), c, None, Some(json!({"on": false}))).await;
    let (_, v) = call(&srv.local, "GET", "/api/ai/granted", None, Some("graphics"), None).await;
    assert_eq!(v["services"].as_array().unwrap().len(), 1);
    assert_eq!(call(&srv.remote, "DELETE", &format!("/api/ai/connectors/{cid}"), c, None, None).await.0, StatusCode::OK);
    let (_, v) = call(&srv.local, "GET", "/api/ai/granted", None, Some("graphics"), None).await;
    assert!(v["services"].as_array().unwrap().is_empty());
    let (_, v) = call(&srv.remote, "GET", "/api/ai/services", c, None, None).await;
    assert_eq!(v["access"]["graphics"], json!([pid]), "the removed connector is no longer allowed");
    // Les administrateurs seulement.
    assert_eq!(call(&srv.remote, "GET", "/api/ai/services", None, None, None).await.0, StatusCode::UNAUTHORIZED);
}
