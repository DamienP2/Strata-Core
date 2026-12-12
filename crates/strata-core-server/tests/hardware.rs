//! Le matériel de bout en bout, avec des cartes DeckLink simulées (`STRATA_FAKE_DECKLINK`) : ce que
//! voit la machine, les réglages (vérifiés), les réglages NDI partagés, ce que lisent les applis.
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
    local: Router,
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
    let lo: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    let far: SocketAddr = "10.0.0.50:50000".parse().unwrap();
    Srv { local: app.clone().layer(MockConnectInfo(lo)), remote: app.layer(MockConnectInfo(far)), dir, cookie }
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

#[tokio::test]
async fn hardware_settings_and_what_apps_read() {
    let srv = server();
    let host = "strata.test";
    let c = Some(srv.cookie.as_str());

    // Ce que voit la machine : deux cartes simulées, leurs connecteurs, le gabarit des modèles.
    let (st, v) = call(&srv.remote, "GET", "/api/hardware", host, c, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cards = v["decklink"]["cards"].as_array().unwrap();
    assert_eq!(v["decklink"]["fake"], true);
    assert_eq!(cards.len(), 2);
    let quad = cards.iter().find(|c| c["modelName"] == "DeckLink Quad 2").unwrap();
    let mini = cards.iter().find(|c| c["modelName"] == "DeckLink Mini Monitor 4K").unwrap();
    assert_eq!(quad["connectors"], 8);
    assert_eq!(mini["ports"], json!(["out"]));
    assert!(v["models"].as_array().unwrap().iter().any(|m| m["name"] == "DeckLink 8K Pro"));
    assert!(v["nics"].is_array());
    assert_eq!(
        (v["config"]["ptp"]["domain"].clone(), v["config"]["ptp"]["taiOffset"].clone(), v["config"]["ptp"]["minorVersion"].clone()),
        (json!(127), json!(37), json!(0))
    );

    // Les réglages : SDI 1 en entrée, SDI 2 en sortie ; NDI ; un flux ST 2110.
    let quad_id = quad["id"].as_str().unwrap();
    let cfg = json!({
        "cards": [{"id": quad_id, "name": "Plateau", "connectors": [
            {"name": "Caméra 1", "function": "input"}, {"name": "Mélangeur clé 3", "function": "output"}
        ]}],
        "network": {"ndi": "lo"},
        "ndi": {"discovery": "10.0.0.2", "machine": "REGIE-1"},
        "flows": [{"name": "Régie 2", "direction": "input", "essence": "video", "red": "239.10.2.1:5004", "blue": "239.20.2.1:5004"}],
        "ptp": {"domain": 127, "taiOffset": 37},
    });
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(cfg.clone())).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["config"]["flows"][0]["id"], "flow-1");
    assert_eq!(v["ndiChanged"], true);
    let ndi: Value = serde_json::from_str(&std::fs::read_to_string(srv.dir.join("ndi/ndi-config.v1.json")).unwrap()).unwrap();
    assert_eq!(ndi["ndi"]["networks"]["discovery"], "10.0.0.2");
    assert_eq!(ndi["ndi"]["machinename"], "REGIE-1");
    assert_eq!(ndi["ndi"]["adapters"]["allowed"][0], "127.0.0.1");

    // Refusés : une Mini Monitor en entrée, une adresse qui n'est pas multicast.
    let mut bad = cfg.clone();
    bad["cards"] = json!([{"id": mini["id"], "connectors": [{"function": "input"}]}]);
    let (st, msg) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(bad)).await;
    assert_eq!((st, msg.as_str().unwrap()), (StatusCode::BAD_REQUEST, "SDI 1 of DeckLink Mini Monitor 4K cannot be an input"));
    let mut bad = cfg;
    bad["flows"][0]["red"] = json!("10.0.0.1:5004");
    let (st, _) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(bad)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Ce que lisent les applis (depuis la machine, sans session) : l'appareil Desktop Video de
    // chaque connecteur. D'ailleurs, sans être administrateur : refusé.
    let (st, v) = call(&srv.local, "GET", "/api/hardware/shared", "127.0.0.1:8080", None, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let card = &v["sdi"][0];
    assert_eq!((card["name"].as_str(), card["present"].as_bool()), (Some("Plateau"), Some(true)));
    let share = srv.dir.join("shm").join(format!("strata-sdi-{}-1", quad_id.to_ascii_lowercase()));
    assert_eq!(
        card["connectors"][0],
        json!({"number": 1, "name": "Caméra 1", "function": "input", "device": quad["devices"][0], "share": share, "mxlFlow": null, "audioFlow": null})
    );
    // Une sortie : où l'appli qui l'envoie publie ses images.
    let out_share = srv.dir.join("shm").join(format!("strata-sdi-out-{}-2", quad_id.to_ascii_lowercase()));
    assert_eq!(card["connectors"][1]["share"], json!(out_share));
    assert_eq!(card["connectors"][1]["function"], "output");
    assert_eq!(v["network"]["ndi"]["ip"], "127.0.0.1");
    assert_eq!(v["flows"][0]["blue"], "239.20.2.1:5004");
    assert_eq!(v["network"]["mediaMode"], "redundant");
    assert!(v["ndi"]["configDir"].as_str().unwrap().ends_with("/ndi"));
    let (st, _) = call(&srv.remote, "GET", "/api/hardware/shared", host, None, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = call(&srv.remote, "GET", "/api/hardware/shared", host, c, None).await;
    assert_eq!(st, StatusCode::OK, "administrators too");

    // L'entrée est captée (mire simulée) : son état, son aperçu.
    let (st, v) = call(&srv.remote, "GET", "/api/hardware/inputs", host, c, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["inputs"].as_array().unwrap().len(), 1);
    assert_eq!((v["inputs"][0]["connector"].as_u64(), v["inputs"][0]["simulated"].as_bool()), (Some(1), Some(true)));
    let url = format!("/api/hardware/inputs/{quad_id}/1/preview.jpg");
    let mut st = StatusCode::NOT_FOUND;
    for _ in 0..100 {
        st = call(&srv.remote, "GET", &url, host, c, None).await.0;
        if st == StatusCode::OK {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&srv.remote, "GET", &format!("/api/hardware/inputs/{quad_id}/2/preview.jpg"), host, c, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "an output is not an input");

    // La sortie : rien d'envoyé, puis une appli qui publie seulement quand l'aperçu regarde.
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/outputs", host, c, None).await;
    assert_eq!((v["outputs"][0]["connector"].as_u64(), v["outputs"][0]["sending"].as_bool()), (Some(2), Some(false)), "{v}");
    let url = format!("/api/hardware/outputs/{quad_id}/2/preview.jpg");
    assert_eq!(call(&srv.remote, "GET", &url, host, c, None).await.0, StatusCode::NOT_FOUND);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let app = {
        let (stop, path) = (stop.clone(), out_share.clone());
        std::thread::spawn(move || {
            let mut w = strata_share::Writer::create(&path, 2, 64 * 32 * 2).unwrap();
            let info = strata_share::FrameInfo {
                width: 64,
                height: 32,
                stride: 128,
                format: strata_share::Format::Uyvy,
                rate: (25, 1),
                interlaced: false,
                timecode: None,
            };
            let mut sent = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if w.watched() {
                    w.publish(&info, &[128u8; 64 * 32 * 2]).unwrap();
                    sent += 1;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            sent
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let (st, _) = call(&srv.remote, "GET", &url, host, c, None).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/outputs", host, c, None).await;
    assert_eq!((v["outputs"][0]["sending"].as_bool(), v["outputs"][0]["format"].as_str()), (Some(true), Some("32p25")), "{v}");
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(app.join().unwrap() > 0);

    // Le mode des connecteurs : en full duplex, SDI 5 à 8 deviennent les sorties des paires ; une
    // entrée réglée là redevient « inutilisé ».
    let (_, h) = call(&srv.remote, "GET", "/api/hardware", host, c, None).await;
    let quad = h["decklink"]["cards"].as_array().unwrap().iter().find(|d| d["id"] == *quad_id).unwrap().clone();
    assert_eq!((quad["profile"].as_str(), quad["fullDuplex"].as_bool()), (Some("2dhd"), Some(false)));
    let mut cfg = h["config"].clone();
    let mut ks = cfg["cards"][0]["connectors"].as_array().unwrap().clone();
    ks.resize(8, json!({"name": "", "function": "unused"}));
    ks[5] = json!({"name": "Caméra 6", "function": "input"});
    cfg["cards"][0]["connectors"] = json!(ks);
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(cfg)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = call(&srv.remote, "POST", "/api/hardware/decklink/profile", host, c, Some(json!({"card": quad_id, "profile": "1dfd"}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let quad = v["decklink"]["cards"].as_array().unwrap().iter().find(|d| d["id"] == *quad_id).unwrap().clone();
    assert_eq!(quad["ports"], json!(["both", "both", "both", "both", "out", "out", "out", "out"]));
    assert_eq!(quad["paired"][5], true);
    assert_eq!(v["config"]["cards"][0]["connectors"][5]["function"], "unused");
    let (st, _) = call(&srv.remote, "POST", "/api/hardware/decklink/profile", host, c, Some(json!({"card": quad_id, "profile": "9xyz"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, v) = call(&srv.remote, "POST", "/api/hardware/decklink/profile", host, c, Some(json!({"card": quad_id, "profile": "2dhd"}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["decklink"]["cards"].as_array().unwrap().iter().find(|d| d["id"] == *quad_id).unwrap()["ports"][5], "both");

    // Les flux : un flux reçu n'est rejoint que quand on regarde son aperçu.
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/flows", host, c, None).await;
    assert_eq!(v["flows"][0]["id"], "flow-1");
    assert_eq!(v["flows"][0]["reception"], Value::Null);
    let (st, _) = call(&srv.remote, "GET", "/api/hardware/flows/flow-9/preview.jpg", host, c, None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Plus d'entrée dans les réglages : la capture s'arrête, le partage disparaît.
    let (st, _) = call(
        &srv.remote,
        "PUT",
        "/api/hardware",
        host,
        c,
        Some(json!({"cards": [], "network": {"ndi": "lo"}, "ndi": {"discovery": "10.0.0.2", "machine": "REGIE-1"}})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(!share.exists());

    // L'horloge : PTP seul par ens2f0, NTP seulement mesuré ; enregistrer écrit les fichiers du
    // système.
    let (_, h) = call(&srv.remote, "GET", "/api/hardware", host, c, None).await;
    let mut cfg = h["config"].clone();
    assert_eq!(cfg["clock"]["house"], json!({"rate": "25", "offset": "local", "fixedMinutes": 0, "dropFrame": true, "dailyJam": "00:00"}));
    cfg["network"]["ptp"] = json!("ens2f0");
    cfg["clock"]["ntpServers"] = json!([" 10.0.0.1 ", "NTP.regie.lan"]);
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(cfg.clone())).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["config"]["clock"]["ntpServers"], json!(["10.0.0.1", "ntp.regie.lan"]));
    assert!(v["clockApplied"].as_array().unwrap().iter().all(|s| s["ok"] == true), "{v}");
    let chrony = std::fs::read_to_string(srv.dir.join("root/etc/chrony/conf.d/strata.conf")).unwrap();
    assert!(chrony.contains("refclock PHC /dev/ptp1 poll 0 dpoll -2 offset -37 trust prefer refid PTP"), "{chrony}");
    assert!(chrony.contains("server 10.0.0.1 iburst noselect\nserver ntp.regie.lan iburst noselect\n"), "{chrony}");
    let ptp4l = std::fs::read_to_string(srv.dir.join("root/etc/strata/ptp4l.conf")).unwrap();
    assert!(ptp4l.contains("domainNumber            127") && ptp4l.ends_with("[ens2f0]\n"));
    assert!(srv.dir.join("root/etc/systemd/system/strata-ptp4l.service").exists());
    // Rien de changé pour l'heure : rien n'est réécrit.
    let (_, v) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(cfg.clone())).await;
    assert_eq!(v["clockApplied"], Value::Null);
    // NTP seulement : le PTP est encore écouté, mesuré contre l'heure du serveur sans la tenir
    // (horodaté par le système, ptp4l ne touche à rien ; chrony sans le PTP).
    let mut ntp_only = cfg.clone();
    ntp_only["clock"]["source"] = json!("ntp");
    let (st, _) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(ntp_only.clone())).await;
    assert_eq!(st, StatusCode::OK);
    let ptp4l = std::fs::read_to_string(srv.dir.join("root/etc/strata/ptp4l.conf")).unwrap();
    assert!(ptp4l.contains("time_stamping           software") && ptp4l.contains("free_running            1"), "{ptp4l}");
    assert!(!std::fs::read_to_string(srv.dir.join("root/etc/chrony/conf.d/strata.conf")).unwrap().contains("refclock"));
    // Plus de carte au rôle PTP : ses fichiers sont retirés.
    ntp_only["network"]["ptp"] = json!("");
    let (st, _) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(ntp_only)).await;
    assert_eq!(st, StatusCode::OK);
    assert!(!srv.dir.join("root/etc/strata/ptp4l.conf").exists());
    let mut bad = cfg.clone();
    bad["clock"]["ntpServers"] = json!(["pas un serveur"]);
    let (st, msg) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(bad)).await;
    assert_eq!((st, msg.as_str().unwrap()), (StatusCode::BAD_REQUEST, "not an NTP server: pas un serveur"));
    let (st, _) = call(&srv.remote, "PUT", "/api/hardware", host, c, Some(cfg)).await;
    assert_eq!(st, StatusCode::OK);

    // L'état, le timecode maison, le bilan.
    let (st, v) = call(&srv.remote, "GET", "/api/hardware/clock", host, c, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["ptp"]["domain"], 127);
    assert_eq!(v["ntp"]["source"], "PTP");
    // Synchro externe (PTP) : aux deux cadences de diffusion, chaque flux le compte à la sienne.
    assert_eq!(v["house"]["internal"], false);
    let tc = v["house"]["rates"][0]["timecode"].as_str().unwrap();
    assert_eq!((tc.len(), v["house"]["rates"][0]["fps"].as_f64()), (11, Some(25.0)), "{tc}");
    assert_eq!(v["house"]["rates"][1]["rate"], "29.97");
    assert_eq!(v["timezone"], "Europe/Paris");
    assert_eq!(v["checks"][0]["code"], "timeFromPtp");
    assert_eq!(v["checks"][0]["level"], "ok");
    assert!(v["files"]["chrony"].as_str().unwrap().contains("refclock PHC"));
    let (st, v) = call(&srv.remote, "POST", "/api/hardware/clock/apply", host, c, Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // chrony, ptp4l, son service, phc2sys (rien à écrire : son service n'est pas posé ici).
    assert_eq!(v["steps"].as_array().unwrap().len(), 4, "{v}");

    // Les GPU : prêt, ou pilote à installer ; les applis savent où encoder.
    let (_, v) = call(&srv.remote, "GET", "/api/hardware", host, c, None).await;
    assert_eq!((v["gpus"][0]["api"].as_str(), v["gpus"][0]["ready"].as_bool()), (Some("nvenc"), Some(true)));
    assert_eq!(v["gpus"][1]["ready"], false);
    let (_, v) = call(&srv.local, "GET", "/api/hardware/shared", "127.0.0.1:8080", None, None).await;
    assert!(v["gpus"][0]["encode"].as_array().unwrap().iter().any(|c| c == "av1"));
    assert_eq!(v["gpus"][0]["renderNode"], "/dev/dri/renderD128");
    assert_eq!((v["gpus"][0]["role"].as_str(), v["gpus"][0]["index"].as_u64()), (Some("all"), Some(0)));

    // La page GPU : le rôle de chacun, la répartition ; un rôle changé aussitôt, gardé.
    let (st, v) = call(&srv.remote, "GET", "/api/hardware/gpus", host, c, None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["mode"].as_str(), v["gpus"][0]["role"].as_str()), (Some("balance"), Some("all")));
    assert!(v["gpus"][0]["consumers"].as_array().unwrap().iter().any(|c| c["app"] == "livecut"), "{v}");
    let pci = v["gpus"][0]["pci"].as_str().unwrap().to_string();
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"roles": {&pci: "decode"}}))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["mode"].as_str(), v["roles"][&pci].as_str()), (Some("balance"), Some("decode")));
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"mode": "first"}))).await;
    assert_eq!((st, v["roles"][&pci].as_str()), (StatusCode::OK, Some("decode")));
    let (st, _) = call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"mode": "random"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (_, v) = call(&srv.local, "GET", "/api/hardware/shared", "127.0.0.1:8080", None, None).await;
    assert_eq!((v["gpus"][0]["role"].as_str(), v["gpuMode"].as_str()), (Some("decode"), Some("first")));
    let (_, v) = call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"mode": "balance", "roles": {&pci: "all"}}))).await;
    assert_eq!(v["roles"], json!({}));

    // Les applis lisent le timecode maison.
    let (_, v) = call(&srv.local, "GET", "/api/hardware/shared", "127.0.0.1:8080", None, None).await;
    assert_eq!(v["clock"]["house"]["offset"], "local");
    assert_eq!(v["clock"]["timezone"], "Europe/Paris");

    // Les GPU prêtés aux plugins : un bail temps réel, la file d'attente.
    gpu_leases(&srv, host, c, &pci).await;
}

/// Un appel d'un plugin, depuis la machine.
async fn plugin(srv: &Srv, app: Option<&str>, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path).header(header::HOST, "127.0.0.1:8080");
    if let Some(a) = app {
        req = req.header("x-strata-app", a);
    }
    let req = match body {
        Some(b) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = srv.local.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn gpu_leases(srv: &Srv, host: &str, c: Option<&str>, pci: &str) {
    let leases = "/api/hardware/gpus/leases";
    let ask = |name: &str, realtime: bool| json!({"name": name, "work": "encode", "codec": "h264", "format": "1080p25", "realtime": realtime, "task": "MPEG-2 → H.264"});
    // Un plugin installé, actif, qui se nomme ; depuis la machine.
    let (st, _) = plugin(srv, Some("extract"), "POST", leases, Some(ask("Direct", true))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "not installed");
    let d = srv.dir.join("apps/extract");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("strata-app.toml"),
        "id = \"extract\"\nname = \"Extract\"\nversion = \"1.0.0\"\nicon = \"archive\"\nport = 18190\n\n[requires]\ncore = \">=0.1\"\n",
    )
    .unwrap();
    strata_core_server::apps::Apps::new(&srv.dir).set_active("extract", true).unwrap();
    let (st, _) = plugin(srv, None, "POST", leases, Some(ask("Direct", true))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "no X-Strata-App");
    let (st, _) = call(&srv.remote, "POST", leases, host, None, Some(ask("Direct", true))).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = plugin(srv, Some("extract"), "POST", leases, Some(json!({"name": "x", "work": "encode", "api": "cuda"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Temps réel : servi tout de suite, sur la carte NVIDIA prête (l'autre n'a pas de pilote).
    let (st, rt) = plugin(srv, Some("extract"), "POST", leases, Some(ask("Direct", true))).await;
    assert_eq!(st, StatusCode::OK, "{rt}");
    assert_eq!(
        (rt["state"].as_str(), rt["gpu"]["pci"].as_str(), rt["gpu"]["api"].as_str(), rt["gpu"]["index"].as_u64()),
        (Some("running"), Some(pci), Some("nvenc"), Some(0))
    );
    assert_eq!((rt["beat"].as_u64(), rt["expires"].as_u64()), (Some(2), Some(15)));
    let rt_id = rt["id"].as_str().unwrap().to_string();
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/gpus", host, c, None).await;
    assert!(v["gpus"][0]["consumers"].as_array().unwrap().iter().any(|c| c["app"] == "extract" && c["name"] == "Direct"), "{v}");

    // La file : sans réserve, un travail à la fois sur la carte ; le deuxième attend.
    let (st, v) = call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"reserve": 0, "perCard": 1}))).await;
    assert_eq!((st, v["reserve"].as_u64(), v["perCard"].as_u64()), (StatusCode::OK, Some(0), Some(1)), "{v}");
    let (st, _) = call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"reserve": 90}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (_, a) = plugin(srv, Some("extract"), "POST", leases, Some(ask("Lot 12", false))).await;
    let (_, b) = plugin(srv, Some("extract"), "POST", leases, Some(ask("Lot 13", false))).await;
    assert_eq!((a["state"].as_str(), a["gpu"]["pci"].as_str()), (Some("running"), Some(pci)), "{a}");
    assert_eq!((b["state"].as_str(), b["position"].as_u64(), &b["gpu"]), (Some("queued"), Some(1), &Value::Null), "{b}");
    let (a_id, b_id) = (a["id"].as_str().unwrap().to_string(), b["id"].as_str().unwrap().to_string());
    // Son avancement, à chaque battement ; la page le montre.
    let (st, v) = plugin(srv, Some("extract"), "POST", &format!("{leases}/{a_id}"), Some(json!({"progress": 64, "speed": 3.4, "eta": 42}))).await;
    assert_eq!((st, v["state"].as_str()), (StatusCode::OK, Some("running")), "{v}");
    let (st, _) = plugin(srv, Some("other"), "POST", &format!("{leases}/{a_id}"), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "not an app");
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/gpus", host, c, None).await;
    let q = v["queue"].as_array().unwrap();
    assert_eq!(q.len(), 2, "{v}");
    assert_eq!(
        (q[0]["name"].as_str(), q[0]["state"].as_str(), q[0]["progress"].as_f64(), q[0]["appName"].as_str()),
        (Some("Lot 12"), Some("running"), Some(64.0), Some("Extract"))
    );
    assert_eq!((q[1]["state"].as_str(), q[1]["task"].as_str()), (Some("queued"), Some("MPEG-2 → H.264")));
    assert!(v["gpus"][0]["consumers"].as_array().unwrap().iter().any(|c| c["name"] == "Lot 12"));
    let (_, v) = plugin(srv, Some("extract"), "GET", leases, None).await;
    assert_eq!(v["leases"].as_array().unwrap().len(), 3);

    // Les ordres de la page : la pause à la main, l'annulation ; le plugin l'apprend au battement.
    let order = |id: &str| format!("/api/hardware/gpus/queue/{id}");
    let (st, _) = call(&srv.local, "POST", &order(&a_id), "127.0.0.1:8080", None, Some(json!({"action": "pause"}))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "the page only");
    let (st, _) = call(&srv.remote, "POST", &order(&b_id), host, c, Some(json!({"action": "pause"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "waiting");
    let (st, _) = call(&srv.remote, "POST", &order(&a_id), host, c, Some(json!({"action": "pause"}))).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = plugin(srv, Some("extract"), "POST", &format!("{leases}/{a_id}"), None).await;
    assert_eq!(v["state"], "paused");
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/gpus", host, c, None).await;
    assert_eq!(v["queue"][0]["held"], true);
    call(&srv.remote, "POST", &order(&b_id), host, c, Some(json!({"action": "cancel"}))).await;
    let (st, v) = plugin(srv, Some("extract"), "POST", &format!("{leases}/{b_id}"), None).await;
    assert_eq!((st, v["state"].as_str()), (StatusCode::OK, Some("cancelled")));
    let (st, _) = plugin(srv, Some("extract"), "DELETE", &format!("{leases}/{b_id}"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = plugin(srv, Some("extract"), "POST", &format!("{leases}/{b_id}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "given back");
    let (st, _) = call(&srv.remote, "POST", &order(&a_id), host, c, Some(json!({"action": "resume"}))).await;
    assert_eq!(st, StatusCode::OK);

    // Rendus : plus sur la page.
    for id in [&a_id, &rt_id] {
        let (st, _) = plugin(srv, Some("extract"), "DELETE", &format!("{leases}/{id}"), None).await;
        assert_eq!(st, StatusCode::OK);
    }
    let (_, v) = call(&srv.remote, "GET", "/api/hardware/gpus", host, c, None).await;
    assert_eq!(v["queue"], json!([]));
    assert!(!v["gpus"][0]["consumers"].as_array().unwrap().iter().any(|c| c["app"] == "extract"));
    call(&srv.remote, "PUT", "/api/hardware/gpus/settings", host, c, Some(json!({"reserve": 30, "perCard": 2}))).await;
}
