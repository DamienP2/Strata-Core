//! Le service MOS (Réglages › Applis › MOS) : le serveur est un appareil MOS 2.8.5 face à la
//! rédaction (NRCS : Saga, iNews, ENPS, Octopus…), partagé par toutes les applis.
//!
//! - Port bas (10540) : `heartbeat`, `reqMachInfo`, et les objets des applis qui déclarent `[mos]`
//!   (`mosReqAll`, `mosReqObj`), lus chez chacune (`GET <objects>`).
//! - Port haut (10541) : les conducteurs (`roCreate`, `roReplace`, `roElementAction`…), gardés
//!   dans `<données>/mos/` ; les applis les lisent (`GET /api/mos/running-orders`, en attente
//!   longue) et y prennent ce qui les concerne.
//! - Vers la rédaction : l'état des éléments (`roElementStat`) que les applis donnent
//!   (`POST /api/mos/stat`), sur une connexion au port haut de la rédaction.
//!
//! Le protocole (codage, découpage, modèle) est repris de Strata Graphics : [`proto`].
pub mod objects;
pub mod proto;

use axum::{
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    guard,
    logs::now_ms,
    state::{AppState, Shared},
};
use objects::AppObject;
use proto::{text, Encoding, RunningOrder};

/// Connexions à la fois (une rédaction en ouvre une ou deux par port).
const MAX_CONNECTIONS: u32 = 8;
/// Un message au plus (un conducteur de quelques centaines de sujets).
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
/// L'attente longue de `/api/mos/running-orders`.
const LONG_POLL: Duration = Duration::from_secs(25);

// ---------- Les réglages ----------

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct MosSettings {
    pub enabled: bool,
    /// Le MOS ID de ce serveur, donné à la rédaction.
    pub mos_id: String,
    /// Le NCS ID de la rédaction ; vide : celui qu'elle a donné en dernier.
    pub ncs_id: String,
    pub lower_port: u16,
    pub upper_port: u16,
    /// Où envoyer l'état des éléments (le port haut de la rédaction) ; vide : rien n'est envoyé.
    /// Donné, seules ses connexions sont acceptées.
    pub ncs_host: String,
    pub ncs_port: u16,
}

impl Default for MosSettings {
    fn default() -> Self {
        MosSettings {
            enabled: false,
            mos_id: "strata.mos".into(),
            ncs_id: String::new(),
            lower_port: 10540,
            upper_port: 10541,
            ncs_host: String::new(),
            ncs_port: 10541,
        }
    }
}

impl MosSettings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("mos.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        strata_core::files::read_json(&Self::path(data_dir)).unwrap_or_default()
    }

    pub fn check(&mut self) -> Result<(), String> {
        self.mos_id = self.mos_id.trim().to_string();
        self.ncs_id = self.ncs_id.trim().to_string();
        self.ncs_host = self.ncs_host.trim().to_string();
        let id_ok = |s: &str| s.len() <= 128 && s.chars().all(|c| c.is_ascii_graphic());
        if self.mos_id.is_empty() || !id_ok(&self.mos_id) {
            return Err("the MOS ID is 1 to 128 letters, digits and signs, without spaces".into());
        }
        if !id_ok(&self.ncs_id) {
            return Err("the NCS ID is letters, digits and signs, without spaces".into());
        }
        if self.lower_port == 0 || self.upper_port == 0 || self.ncs_port == 0 {
            return Err("ports are 1 to 65535".into());
        }
        if self.lower_port == self.upper_port {
            return Err("the lower and upper ports must differ".into());
        }
        if self.ncs_host.len() > 253 || self.ncs_host.contains(|c: char| c.is_whitespace() || "/?#@".contains(c)) {
            return Err(format!("not an address: {}", self.ncs_host));
        }
        Ok(())
    }
}

// ---------- L'état ----------

/// L'état montré dans les réglages.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub listening: bool,
    pub connections: u32,
    pub last_message: Option<String>,
    pub last_message_at: Option<i64>,
    pub error: Option<String>,
    pub report: Report,
    /// Le tour d'écoute : une connexion d'un tour fini n'est plus décomptée.
    #[serde(skip)]
    generation: u64,
}

/// L'envoi de l'état des éléments à la rédaction.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// `hôte:port` où l'état est envoyé (rien : pas d'envoi).
    pub host: Option<String>,
    pub connected: bool,
    pub error: Option<String>,
    /// Le dernier état que la rédaction a reçu (`PLAY`…).
    pub last_status: Option<String>,
    pub last_at: Option<i64>,
    pub sent: u64,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    rev: u64,
    running_orders: Vec<RunningOrder>,
}

pub struct Mos {
    pub settings: Mutex<MosSettings>,
    settings_path: PathBuf,
    /// `<données>/mos/running-orders.json`.
    path: PathBuf,
    ros: Mutex<BTreeMap<String, RunningOrder>>,
    /// Le numéro des conducteurs : il monte à chaque changement (et aux réglages).
    rev: watch::Sender<u64>,
    status: Mutex<Status>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Un `apply` à la fois.
    applying: tokio::sync::Mutex<()>,
    /// Les messages à envoyer à la rédaction (corps, sans l'enveloppe).
    outbox: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// Le NCS ID et le codage que la rédaction a utilisés en dernier.
    last_ncs: Mutex<String>,
    last_enc: Mutex<Option<Encoding>>,
}

impl Mos {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("mos").join("running-orders.json");
        let saved: Saved = strata_core::files::read_json(&path).unwrap_or_default();
        Mos {
            settings: Mutex::new(MosSettings::load(data_dir)),
            settings_path: MosSettings::path(data_dir),
            path,
            ros: Mutex::new(saved.running_orders.into_iter().map(|r| (r.id.clone(), r)).collect()),
            rev: watch::Sender::new(saved.rev),
            status: Mutex::default(),
            tasks: Mutex::default(),
            applying: tokio::sync::Mutex::new(()),
            outbox: Mutex::default(),
            last_ncs: Mutex::default(),
            last_enc: Mutex::default(),
        }
    }

    pub fn settings(&self) -> MosSettings {
        self.settings.lock().unwrap().clone()
    }

    /// Enregistre et prend de nouveaux réglages (sans relancer l'écoute : [`apply`]).
    pub fn set_settings(&self, mut s: MosSettings) -> Result<MosSettings, String> {
        s.check()?;
        strata_core::files::write_json(&self.settings_path, &s, false).map_err(|e| format!("cannot save the MOS settings: {e}"))?;
        *self.settings.lock().unwrap() = s.clone();
        self.rev.send_modify(|r| *r += 1);
        Ok(s)
    }

    pub fn rev(&self) -> u64 {
        *self.rev.borrow()
    }

    pub fn running_orders(&self) -> Vec<RunningOrder> {
        self.ros.lock().unwrap().values().cloned().collect()
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    fn set_status(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap());
    }

    /// Change les conducteurs (sous le verrou), puis les enregistre et monte le numéro si `f`
    /// dit qu'il y a eu un changement.
    fn change<R>(&self, f: impl FnOnce(&mut BTreeMap<String, RunningOrder>) -> (bool, R)) -> R {
        let mut ros = self.ros.lock().unwrap_or_else(|e| e.into_inner());
        let (changed, r) = f(&mut ros);
        if changed {
            let rev = self.rev() + 1;
            let saved = Saved { rev, running_orders: ros.values().cloned().collect() };
            if let Some(d) = self.path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Err(e) = strata_core::files::write_json(&self.path, &saved, false) {
                tracing::warn!("MOS: cannot save the running orders: {e}");
            }
            self.rev.send_replace(rev);
        }
        r
    }

    fn store_ro(&self, mut ro: RunningOrder) -> String {
        if ro.id.is_empty() {
            return "no roID".into();
        }
        ro.updated = now_ms();
        tracing::info!("MOS: running order {} ({} stories)", ro.id, ro.stories.len());
        self.change(|ros| {
            ros.insert(ro.id.clone(), ro);
            (true, "OK".into())
        })
    }

    fn update_ro(&self, ro_id: &str, f: impl FnOnce(&mut RunningOrder) -> Result<(), String>) -> String {
        self.change(|ros| {
            let Some(ro) = ros.get_mut(ro_id) else { return (false, format!("unknown running order {ro_id}")) };
            let mut copy = ro.clone();
            match f(&mut copy) {
                Ok(()) => {
                    copy.updated = now_ms();
                    *ro = copy;
                    (true, "OK".into())
                }
                Err(e) => (false, e),
            }
        })
    }

    fn delete_ro(&self, ro_id: &str) -> String {
        self.change(|ros| (ros.remove(ro_id).is_some(), "OK".into()))
    }

    /// Attend que le numéro ne soit plus `rev` (au plus `max`) : vrai s'il a changé.
    pub async fn wait_change(&self, rev: u64, max: Duration) -> bool {
        let mut rx = self.rev.subscribe();
        if *rx.borrow_and_update() != rev {
            return true;
        }
        let changed = matches!(tokio::time::timeout(max, rx.wait_for(|r| *r != rev)).await, Ok(Ok(_)));
        changed
    }

    /// Met un état d'élément dans la file vers la rédaction : faux s'il n'y a pas d'envoi.
    pub fn queue_stat(&self, body: String) -> bool {
        self.outbox.lock().unwrap().as_ref().is_some_and(|tx| tx.send(body).is_ok())
    }
}

// ---------- Les messages reçus ----------

/// Traite un message de la rédaction ; rend la réponse à envoyer sur la même connexion.
/// Bloquant (enregistre, lit les objets des applis).
pub fn handle(mos: &Mos, xml: &str, objects: &dyn Fn() -> Vec<AppObject>) -> Option<String> {
    let set = mos.settings();
    let doc = match roxmltree::Document::parse(xml) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("MOS: invalid XML: {e}");
            return None;
        }
    };
    let root = doc.root_element();
    let ncs_id = text(root, "ncsID");
    if !ncs_id.is_empty() {
        *mos.last_ncs.lock().unwrap() = ncs_id.clone();
    }
    let cmd = root.children().find(|c| c.is_element() && !matches!(c.tag_name().name(), "mosID" | "ncsID" | "messageID"))?;
    let name = cmd.tag_name().name().to_string();
    tracing::debug!("MOS message {name}");
    mos.set_status(|s| {
        s.last_message = Some(name.clone());
        s.last_message_at = Some(now_ms());
    });
    let ro_id = text(cmd, "roID");
    let body = match name.as_str() {
        "heartbeat" => proto::heartbeat(),
        "reqMachInfo" => proto::list_mach_info(),
        "mosReqAll" | "mosReqObjList" => objects::list_all(&objects()),
        "mosReqObj" => {
            let id = text(cmd, "objID");
            match objects().into_iter().find(|o| o.obj_id == id) {
                Some(o) => objects::mos_obj(&o),
                None => proto::mos_nack(&id, "unknown object"),
            }
        }
        "roCreate" | "roReplace" => {
            let ro = proto::parse_ro(cmd);
            let id = ro.id.clone();
            proto::ro_ack(&id, &mos.store_ro(ro))
        }
        "roMetadataReplace" => {
            let slug = text(cmd, "roSlug");
            proto::ro_ack(
                &ro_id,
                &mos.update_ro(&ro_id, |ro| {
                    ro.slug = slug;
                    Ok(())
                }),
            )
        }
        "roElementAction" => proto::ro_ack(&ro_id, &mos.update_ro(&ro_id, |ro| ro.element_action(cmd))),
        "roDelete" => proto::ro_ack(&ro_id, &mos.delete_ro(&ro_id)),
        "roReq" => match mos.ros.lock().unwrap().get(&ro_id) {
            Some(ro) => proto::ro_list(ro),
            None => proto::ro_ack(&ro_id, &format!("unknown running order {ro_id}")),
        },
        "roReqAll" => proto::ro_list_all(mos.ros.lock().unwrap().values()),
        // Reçus ; rien à faire pour le Core (les applis jouent).
        "roReadyToAir" | "roItemCue" | "roCtrl" | "roStorySend" => proto::ro_ack(&ro_id, "OK"),
        "mosAck" | "roAck" => return None,
        other => {
            tracing::info!("MOS: {other} not supported");
            if ro_id.is_empty() {
                proto::mos_nack("", &format!("{other} not supported"))
            } else {
                proto::ro_ack(&ro_id, &format!("{other} not supported"))
            }
        }
    };
    Some(proto::wrap(&set.mos_id, &ncs_id, &text(root, "messageID"), &body))
}

// ---------- Les objets des applis ----------

/// Les applis actives qui déclarent `[mos]` : (appli, en marche).
fn mos_apps(s: &AppState) -> Vec<(crate::apps::Installed, bool)> {
    let running = s.supervisor.running();
    s.apps
        .list()
        .into_iter()
        .filter(|a| a.active && a.manifest.mos.is_some())
        .map(|a| {
            let on = a.manifest.run.is_none() || running.contains(&a.manifest.id);
            (a, on)
        })
        .collect()
}

/// Les objets de chaque appli (en parallèle) : `None` pour une appli arrêtée ou qui ne répond pas.
fn objects_by_app(apps: &[(crate::apps::Installed, bool)]) -> Vec<Option<Vec<AppObject>>> {
    std::thread::scope(|sc| {
        let jobs: Vec<_> = apps
            .iter()
            .map(|(a, on)| {
                let decl = a.manifest.mos.clone();
                let (port, on) = (a.manifest.port, *on);
                sc.spawn(move || decl.filter(|_| on).and_then(|d| objects::fetch(port, &d.objects)))
            })
            .collect();
        jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
    })
}

/// Les objets de toutes les applis en marche.
pub fn app_objects(s: &AppState) -> Vec<AppObject> {
    let apps: Vec<_> = mos_apps(s).into_iter().filter(|(_, on)| *on).collect();
    objects_by_app(&apps).into_iter().flatten().flatten().collect()
}

// ---------- L'écoute ----------

/// Une connexion comptée tant qu'elle vit (même arrêtée de force), dans son tour d'écoute.
struct Counted(Weak<AppState>, u64);

impl Drop for Counted {
    fn drop(&mut self) {
        if let Some(s) = self.0.upgrade() {
            s.mos.set_status(|st| {
                if st.generation == self.1 {
                    st.connections = st.connections.saturating_sub(1);
                }
            });
        }
    }
}

/// (Re)lance l'écoute des deux ports et l'envoi vers la rédaction selon les réglages.
pub async fn apply(s: &Shared) {
    let _one = s.mos.applying.lock().await;
    let old: Vec<JoinHandle<()>> = std::mem::take(&mut *s.mos.tasks.lock().unwrap());
    for t in old {
        // Fini avant de rouvrir les ports (ses connexions avec).
        t.abort();
        let _ = t.await;
    }
    *s.mos.outbox.lock().unwrap() = None;
    let set = s.mos.settings();
    s.mos.set_status(|st| *st = Status { generation: st.generation + 1, ..Status::default() });
    if !set.enabled {
        return;
    }
    let mut tasks = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for port in [set.lower_port, set.upper_port] {
        match TcpListener::bind(("0.0.0.0", port)).await {
            Ok(l) => {
                tracing::info!("MOS device {} on TCP {port}", set.mos_id);
                tasks.push(tokio::spawn(accept_loop(Arc::downgrade(s), l)));
            }
            Err(e) => {
                tracing::warn!("MOS: cannot listen on TCP port {port}: {e}");
                errors.push(format!("cannot listen on TCP port {port}: {e}"));
            }
        }
    }
    let host = set.ncs_host.clone();
    if !host.is_empty() {
        let (tx, rx) = mpsc::unbounded_channel();
        *s.mos.outbox.lock().unwrap() = Some(tx);
        tasks.push(tokio::spawn(send_loop(Arc::downgrade(s), set.clone(), rx)));
    }
    s.mos.set_status(|st| {
        st.listening = errors.len() < 2;
        st.error = (!errors.is_empty()).then(|| errors.join("; "));
        st.report.host = (!host.is_empty()).then(|| format!("{host}:{}", set.ncs_port));
    });
    *s.mos.tasks.lock().unwrap() = tasks;
}

async fn accept_loop(weak: Weak<AppState>, listener: TcpListener) {
    // Les connexions : arrêtées avec l'écoute.
    let mut conns = JoinSet::new();
    loop {
        let Ok((sock, peer)) = listener.accept().await else {
            // Plus de descripteurs… : sans tourner à vide.
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        while conns.try_join_next().is_some() {}
        let Some(s) = weak.upgrade() else { return };
        let host = s.mos.settings().ncs_host;
        if !from_ncs(&host, peer.ip()).await {
            tracing::warn!("MOS: {peer} refused (not the newsroom system of the settings)");
            continue;
        }
        if s.mos.status().connections >= MAX_CONNECTIONS {
            tracing::warn!("MOS: {peer} refused (too many connections)");
            continue;
        }
        tracing::info!("MOS: newsroom system {peer} connected");
        let generation = {
            let mut st = s.mos.status.lock().unwrap();
            st.connections += 1;
            st.generation
        };
        let guard = Counted(weak.clone(), generation);
        let weak = weak.clone();
        conns.spawn(async move {
            let _guard = guard;
            if let Err(e) = connection(weak, sock).await {
                tracing::debug!("MOS: connection {peer} closed: {e}");
            }
        });
    }
}

/// `ip` est-elle la rédaction que `host` nomme (« » : toutes), ou cette machine ?
async fn from_ncs(host: &str, ip: std::net::IpAddr) -> bool {
    let host = host.trim();
    if host.is_empty() || ip.is_loopback() {
        return true;
    }
    let ip = ip.to_canonical();
    match tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, 0))).await {
        Ok(Ok(mut addrs)) => addrs.any(|a| a.ip().to_canonical() == ip),
        _ => host.parse::<std::net::IpAddr>().is_ok_and(|h| h.to_canonical() == ip),
    }
}

async fn connection(weak: Weak<AppState>, mut sock: TcpStream) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut enc = None;
    let mut tmp = [0u8; 16 * 1024];
    loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if enc.is_none() && proto::looks_like_http(&buf) {
            return Ok(());
        }
        if enc.is_none() {
            enc = proto::detect(&buf);
        }
        let Some(e) = enc else { continue };
        for msg in proto::take_messages(&mut buf, e) {
            let Some(s) = weak.upgrade() else { return Ok(()) };
            *s.mos.last_enc.lock().unwrap() = Some(e);
            let reply = tokio::task::spawn_blocking(move || handle(&s.mos, &msg, &|| app_objects(&s))).await.ok().flatten();
            if let Some(r) = reply {
                sock.write_all(&proto::encode(&r, e)).await?;
            }
        }
        if buf.len() > MAX_MESSAGE {
            return Err(std::io::Error::other("message too large"));
        }
    }
}

// ---------- L'état des éléments, vers la rédaction ----------

/// Garde une connexion au port haut de la rédaction et y envoie chaque message, en attendant
/// son accusé (une connexion perdue est rouverte pour le message suivant).
async fn send_loop(weak: Weak<AppState>, set: MosSettings, mut rx: mpsc::UnboundedReceiver<String>) {
    let report = |f: &dyn Fn(&mut Report)| {
        if let Some(s) = weak.upgrade() {
            s.mos.set_status(|st| f(&mut st.report));
        }
    };
    let host = set.ncs_host.clone();
    let mut conn: Option<TcpStream> = None;
    let mut id: u64 = 1;
    let wait = Duration::from_secs(5);
    while let Some(body) = rx.recv().await {
        let Some(s) = weak.upgrade() else { return };
        let ncs = if set.ncs_id.is_empty() { s.mos.last_ncs.lock().unwrap().clone() } else { set.ncs_id.clone() };
        let enc = s.mos.last_enc.lock().unwrap().unwrap_or(Encoding::Utf16Be);
        drop(s);
        let bytes = proto::encode(&proto::wrap(&set.mos_id, &ncs, &id.to_string(), &body), enc);
        id += 1;
        let mut sent = false;
        // Deux fois : sur la connexion gardée, puis sur une nouvelle.
        for _ in 0..2 {
            if conn.is_none() {
                match tokio::time::timeout(wait, TcpStream::connect((host.as_str(), set.ncs_port))).await {
                    Ok(Ok(c)) => {
                        conn = Some(c);
                        report(&|r| {
                            r.connected = true;
                            r.error = None;
                        });
                    }
                    Ok(Err(e)) => {
                        let why = format!("cannot reach {host}:{}: {e}", set.ncs_port);
                        report(&|r| {
                            r.connected = false;
                            r.error = Some(why.clone());
                        });
                        break;
                    }
                    Err(_) => {
                        let why = format!("{host}:{} does not answer", set.ncs_port);
                        report(&|r| {
                            r.connected = false;
                            r.error = Some(why.clone());
                        });
                        break;
                    }
                }
            }
            let Some(sock) = conn.as_mut() else { break };
            let answer = async {
                sock.write_all(&bytes).await?;
                // Son accusé (roAck), dans le codage où elle répond.
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).await?;
                    if n == 0 {
                        return Err(std::io::Error::other("closed"));
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(e) = proto::detect(&buf) {
                        if let Some(m) = proto::take_messages(&mut buf, e).into_iter().next() {
                            return Ok::<String, std::io::Error>(m);
                        }
                    }
                }
            };
            match tokio::time::timeout(wait, answer).await {
                Ok(Ok(reply)) => {
                    if reply.contains("NACK") {
                        tracing::warn!("MOS: the newsroom system refused a state: {reply}");
                    }
                    sent = true;
                    break;
                }
                _ => {
                    conn = None;
                    report(&|r| r.connected = false);
                }
            }
        }
        if sent {
            let what = body.split("<status>").nth(1).and_then(|s| s.split('<').next()).unwrap_or("").to_string();
            report(&|r| {
                r.sent += 1;
                r.connected = true;
                r.error = None;
                r.last_status = Some(what.clone());
                r.last_at = Some(now_ms());
            });
        }
    }
}

// ---------- Les routes ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/mos", get(read).put(write))
        .route("/api/mos/running-orders", get(running_orders))
        .route("/api/mos/stat", post(stat))
        .route("/api/mos/device", get(device))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DeviceQ {
    /// L'adresse par laquelle la personne arrive sur l'appli qui demande (son `X-Forwarded-Host`) :
    /// les adresses des plugins HTML5 sont données pour elle.
    at: Option<String>,
}

/// Pour une rédaction de ce serveur (Strata Newsroom) : l'appareil MOS du Core (son MOS ID, ses
/// ports) et les plugins HTML5 des applis, à l'adresse où la personne les ouvre.
async fn device(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<DeviceQ>,
) -> ApiResult<Json<Value>> {
    app_or_admin(peer, &headers, user.is_some_and(|u| u.admin))?;
    let at = q.at.filter(|h| !h.is_empty() && h.len() <= 260 && !h.contains(|c: char| c.is_whitespace() || "/?#@".contains(c)));
    let s2 = s.clone();
    let plugins = blocking(move || {
        let cfg = s2.config.load();
        mos_apps(&s2)
            .into_iter()
            .filter_map(|(a, on)| {
                let p = a.manifest.mos.as_ref()?.plugin.clone()?;
                let url = format!("{}{p}", cfg.app_url_at(&a.manifest.id, a.manifest.port, at.as_deref()).trim_end_matches('/'));
                Some(json!({"id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "url": url, "running": on}))
            })
            .collect::<Vec<_>>()
    })
    .await?;
    let set = s.mos.settings();
    Ok(Json(json!({"enabled": set.enabled, "mosId": set.mos_id, "lowerPort": set.lower_port, "upperPort": set.upper_port, "plugins": plugins})))
}

/// Ce que montrent les réglages.
async fn view(s: &Shared, headers: &HeaderMap) -> ApiResult<Value> {
    let s2 = s.clone();
    let at = crate::auth::host(headers).map(str::to_string);
    let apps = blocking(move || {
        let apps = mos_apps(&s2);
        let counts = objects_by_app(&apps);
        let cfg = s2.config.load();
        apps.iter()
            .zip(counts)
            .map(|((a, _), objs)| {
                let plugin = a.manifest.mos.as_ref().and_then(|m| m.plugin.clone());
                let url = plugin.as_ref().map(|p| format!("{}{p}", cfg.app_url_at(&a.manifest.id, a.manifest.port, at.as_deref()).trim_end_matches('/')));
                json!({"id": a.manifest.id, "name": a.manifest.name, "objects": objs.map(|o| o.len()), "plugin": plugin, "url": url})
            })
            .collect::<Vec<_>>()
    })
    .await?;
    let st = s.mos.status();
    let state = if !st.listening {
        "off"
    } else if st.connections > 0 {
        "connected"
    } else {
        "listening"
    };
    let ros: Vec<Value> = s
        .mos
        .running_orders()
        .iter()
        .map(|r| json!({"id": r.id, "slug": r.slug, "stories": r.stories.len(), "items": r.items(), "updated": r.updated}))
        .collect();
    Ok(json!({
        "settings": s.mos.settings(),
        "status": {
            "state": state,
            "connections": st.connections,
            "lastMessage": st.last_message,
            "lastMessageAt": st.last_message_at,
            "error": st.error,
            "report": st.report,
        },
        "runningOrders": ros,
        "apps": apps,
    }))
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(view(&s, &headers).await?))
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap, Json(b): Json<MosSettings>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || s2.mos.set_settings(b)).await?.map_err(bad)?;
    apply(&s).await;
    tracing::info!("MOS settings changed by {}", me.username);
    Ok(Json(view(&s, &headers).await?))
}

fn app_or_admin(peer: SocketAddr, headers: &HeaderMap, admin: bool) -> ApiResult<()> {
    if guard::this_machine(peer, headers) || admin {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "only the apps of this server".into()))
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RosQ {
    rev: Option<u64>,
    /// L'attente longue, en secondes (25 au plus).
    wait: Option<u64>,
}

/// Les conducteurs, pour les applis. Avec `rev` égal au numéro actuel : attend un changement
/// (25 s au plus), sinon `{"rev", "unchanged": true}`.
async fn running_orders(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<RosQ>,
) -> ApiResult<Json<Value>> {
    app_or_admin(peer, &headers, user.is_some_and(|u| u.admin))?;
    if let Some(rev) = q.rev {
        let max = q.wait.map_or(LONG_POLL, |w| Duration::from_secs(w).min(LONG_POLL));
        if !s.mos.wait_change(rev, max).await {
            return Ok(Json(json!({"rev": rev, "unchanged": true})));
        }
    }
    // Le numéro lu avec les conducteurs (sous le même verrou que les changements).
    let (rev, ros) = {
        let ros = s.mos.ros.lock().unwrap();
        (s.mos.rev(), ros.values().cloned().collect::<Vec<_>>())
    };
    let set = s.mos.settings();
    Ok(Json(json!({"rev": rev, "enabled": set.enabled, "mosId": set.mos_id, "runningOrders": ros})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatBody {
    ro_id: String,
    story_id: String,
    item_id: String,
    #[serde(default)]
    obj_id: String,
    #[serde(default)]
    channel: String,
    status: String,
}

/// L'état d'un élément, d'une appli vers la rédaction : READY, NOT READY, PLAY ou STOP.
async fn stat(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(b): Json<StatBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let status = b.status.trim().to_ascii_uppercase();
    if !matches!(status.as_str(), "READY" | "NOT READY" | "PLAY" | "STOP") {
        return Err(bad("status is READY, NOT READY, PLAY or STOP"));
    }
    if b.ro_id.trim().is_empty() || b.item_id.trim().is_empty() {
        return Err(bad("roId and itemId are needed"));
    }
    // L'objet et la voie de l'élément s'ils ne sont pas donnés.
    let (mut obj, mut channel) = (b.obj_id, b.channel);
    if obj.is_empty() || channel.is_empty() {
        let ros = s.mos.ros.lock().unwrap();
        let found =
            ros.get(&b.ro_id).and_then(|ro| ro.stories.iter().find(|st| st.id == b.story_id)).and_then(|st| st.items.iter().find(|i| i.id == b.item_id));
        if let Some(i) = found {
            if obj.is_empty() {
                obj = i.obj_id.clone();
            }
            if channel.is_empty() {
                channel = i.channel.clone();
            }
        }
    }
    let queued = s.mos.queue_stat(proto::element_stat(&b.ro_id, &b.story_id, &b.item_id, &obj, &channel, &status));
    Ok((StatusCode::ACCEPTED, Json(json!({"queued": queued}))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("strata-mos-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn msg(body: &str) -> String {
        format!("<mos><mosID>strata.mos</mosID><ncsID>SAGA</ncsID><messageID>7</messageID>{body}</mos>")
    }

    #[test]
    fn mos_settings_are_checked() {
        let mut s = MosSettings::default();
        assert!(s.check().is_ok());
        s.upper_port = s.lower_port;
        assert!(s.check().is_err());
        let mut s = MosSettings { mos_id: "  ".into(), ..Default::default() };
        assert!(s.check().is_err());
        let mut s = MosSettings { lower_port: 0, ..Default::default() };
        assert!(s.check().is_err());
        let mut s = MosSettings { ncs_host: "a b".into(), ..Default::default() };
        assert!(s.check().is_err());
        let mut s = MosSettings { ncs_host: " saga.local ".into(), mos_id: " strata.mos ".into(), ..Default::default() };
        assert!(s.check().is_ok());
        assert_eq!((s.ncs_host.as_str(), s.mos_id.as_str()), ("saga.local", "strata.mos"));
    }

    #[test]
    fn mos_running_orders_are_kept_and_counted() {
        let d = dir();
        let mos = Mos::new(&d);
        let none = || Vec::new();
        let rev0 = mos.rev();
        let r = handle(&mos, &msg(&proto::tests_ro()), &none).unwrap();
        assert!(r.contains("<roAck><roID>RO-1</roID><roStatus>OK</roStatus></roAck>"), "{r}");
        assert!(r.starts_with("<mos><mosID>strata.mos</mosID><ncsID>SAGA</ncsID><messageID>7</messageID>"));
        assert_eq!(mos.rev(), rev0 + 1);
        let r = handle(&mos, &msg(r#"<roMetadataReplace><roID>RO-1</roID><roSlug>Late news</roSlug></roMetadataReplace>"#), &none).unwrap();
        assert!(r.contains("<roStatus>OK</roStatus>"));
        let r = handle(&mos, &msg(r#"<roElementAction operation="DELETE"><roID>RO-1</roID><element_target/><element_source><storyID>S2</storyID></element_source></roElementAction>"#), &none).unwrap();
        assert!(r.contains("<roStatus>OK</roStatus>"));
        assert_eq!(mos.rev(), rev0 + 3);
        // Une erreur ne change rien.
        let r = handle(&mos, &msg(r#"<roElementAction operation="SWAP"><roID>RO-1</roID><element_target/><element_source><storyID>S1</storyID></element_source></roElementAction>"#), &none).unwrap();
        assert!(r.contains("SWAP needs two story ids"), "{r}");
        assert_eq!(mos.rev(), rev0 + 3);
        let r = handle(&mos, &msg("<roMetadataReplace><roID>nope</roID></roMetadataReplace>"), &none).unwrap();
        assert!(r.contains("unknown running order nope"));
        // roReq : le conducteur, ses éléments tels que reçus.
        let r = handle(&mos, &msg("<roReq><roID>RO-1</roID></roReq>"), &none).unwrap();
        assert!(r.contains("<roList><roID>RO-1</roID><roSlug>Late news</roSlug>") && r.contains("<itemSlug>LT Ada</itemSlug>"), "{r}");
        assert!(roxmltree::Document::parse(&r).is_ok());
        assert!(handle(&mos, &msg("<roReqAll/>"), &none).unwrap().contains("<ro><roID>RO-1</roID>"));
        // Repris après un redémarrage.
        let again = Mos::new(&d);
        assert_eq!(again.rev(), rev0 + 3);
        let ros = again.running_orders();
        assert_eq!((ros[0].slug.as_str(), ros[0].stories.len()), ("Late news", 1));
        assert!(ros[0].updated > 0);
        // Les messages sans conducteur.
        assert!(handle(&mos, &msg("<heartbeat/>"), &none).unwrap().contains("<heartbeat><time>"));
        assert!(handle(&mos, &msg("<reqMachInfo/>"), &none).unwrap().contains("<mosRev>2.8.5</mosRev>"));
        assert!(handle(&mos, &msg("<roCtrl><roID>RO-1</roID></roCtrl>"), &none).unwrap().contains("<roStatus>OK</roStatus>"));
        assert!(handle(&mos, &msg("<roAck><roID>RO-1</roID></roAck>"), &none).is_none());
        assert!(handle(&mos, &msg("<fly/>"), &none).unwrap().contains("<status>NACK</status>"));
        assert!(handle(&mos, "<mos>broken", &none).is_none());
        assert_eq!(*mos.last_ncs.lock().unwrap(), "SAGA");
        assert_eq!(handle(&mos, &msg("<roDelete><roID>RO-1</roID></roDelete>"), &none).map(|r| r.contains("OK")), Some(true));
        assert!(Mos::new(&d).running_orders().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn mos_objects_of_the_apps() {
        let d = dir();
        let mos = Mos::new(&d);
        let objs = || {
            vec![
                AppObject { obj_id: "graphics/a".into(), obj_slug: "A".into(), ..Default::default() },
                AppObject { obj_id: "cut/b".into(), obj_slug: "B".into(), ..Default::default() },
            ]
        };
        let r = handle(&mos, &msg("<mosReqAll><pause>0</pause></mosReqAll>"), &objs).unwrap();
        assert!(r.contains("<mosListAll><mosObj><objID>graphics/a</objID>") && r.contains("<objID>cut/b</objID>"), "{r}");
        let r = handle(&mos, &msg("<mosReqObj><objID>cut/b</objID></mosReqObj>"), &objs).unwrap();
        assert!(r.contains("<mosObj><objID>cut/b</objID>") && !r.contains("mosListAll"));
        let r = handle(&mos, &msg("<mosReqObj><objID>zz</objID></mosReqObj>"), &objs).unwrap();
        assert!(r.contains("NACK"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn mos_long_poll_wakes_on_a_change() {
        let d = dir();
        let s = AppState::new(d.clone());
        let rev = s.mos.rev();
        // Pas le numéro actuel : tout de suite.
        assert!(s.mos.wait_change(rev + 5, Duration::from_secs(5)).await);
        // Rien ne change : au bout de l'attente.
        let t = std::time::Instant::now();
        assert!(!s.mos.wait_change(rev, Duration::from_millis(150)).await);
        assert!(t.elapsed() >= Duration::from_millis(140));
        // Un conducteur arrive pendant l'attente.
        let s2 = s.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = tokio::task::spawn_blocking(move || handle(&s2.mos, &msg("<roCreate><roID>R</roID></roCreate>"), &Vec::new)).await;
        });
        assert!(s.mos.wait_change(rev, Duration::from_secs(5)).await);
        assert_eq!(s.mos.rev(), rev + 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn mos_over_tcp_and_the_state_sent_back() {
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        // La rédaction : elle accuse chaque message reçu (en UTF-16).
        let ncs = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ncs_port = ncs.local_addr().unwrap().port();
        let (got_tx, mut got) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            let (mut c, _) = ncs.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = c.read(&mut tmp).await.unwrap();
                if n == 0 {
                    return;
                }
                buf.extend_from_slice(&tmp[..n]);
                for m in proto::take_messages(&mut buf, Encoding::Utf16Be) {
                    let _ = got_tx.send(m);
                    c.write_all(&proto::encode(&proto::wrap("x", "y", "1", &proto::ro_ack("R", "OK")), Encoding::Utf16Be)).await.unwrap();
                }
            }
        });
        let d = dir();
        let s = AppState::new(d.clone());
        let (lower, upper) = (free(), free());
        s.mos
            .set_settings(MosSettings { enabled: true, lower_port: lower, upper_port: upper, ncs_host: "127.0.0.1".into(), ncs_port, ..Default::default() })
            .unwrap();
        apply(&s).await;
        assert!(s.mos.status().listening, "{:?}", s.mos.status().error);
        // Un conducteur sur le port haut, en UTF-16 BE.
        let mut c = TcpStream::connect(("127.0.0.1", upper)).await.unwrap();
        c.write_all(&proto::encode(&msg(&proto::tests_ro()), Encoding::Utf16Be)).await.unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let reply = loop {
            let n = tokio::time::timeout(Duration::from_secs(5), c.read(&mut tmp)).await.unwrap().unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&tmp[..n]);
            if let Some(m) = proto::take_messages(&mut buf, Encoding::Utf16Be).pop() {
                break m;
            }
        };
        assert!(reply.contains("<roStatus>OK</roStatus>"), "{reply}");
        assert_eq!(s.mos.status().connections, 1);
        assert_eq!(s.mos.running_orders().len(), 1);
        // L'état d'un élément part vers la rédaction, avec l'objet et la voie du conducteur.
        assert!(s.mos.queue_stat(proto::element_stat("RO-1", "S1", "1", "x", "CG1", "PLAY")));
        let sent = tokio::time::timeout(Duration::from_secs(5), got.recv()).await.unwrap().unwrap();
        assert!(sent.contains("<ncsID>SAGA</ncsID>") && sent.contains("<status>PLAY</status>"), "{sent}");
        for _ in 0..50 {
            if s.mos.status().report.sent == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(s.mos.status().report.last_status.as_deref(), Some("PLAY"));
        // Coupé à chaud : plus d'écoute, plus de connexion.
        let off = MosSettings { enabled: false, ..s.mos.settings() };
        s.mos.set_settings(off).unwrap();
        apply(&s).await;
        assert!(!s.mos.status().listening);
        assert_eq!(s.mos.status().connections, 0);
        assert!(!s.mos.queue_stat("x".into()));
        assert!(TcpStream::connect(("127.0.0.1", upper)).await.is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
