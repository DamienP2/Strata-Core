//! Le service MOS (Réglages › Production › MOS) : le serveur est un appareil MOS 2.8.5 face à la
//! rédaction (NRCS : Strata Newsroom, Saga, iNews, ENPS, Octopus…).
//!
//! - Un appareil partagé, celui du Core, et un appareil dédié par plugin qui le veut : chaque plugin
//!   qui déclare `[mos]` est **partagé** (dans l'appareil du Core), **dédié** (son appareil à lui,
//!   pour une autre rédaction) ou **désactivé** (`mos/modes.json`). L'appareil du Core écoute dès
//!   qu'un plugin y est.
//! - Port bas (10540) : `heartbeat`, `reqMachInfo`, et les objets des plugins (`mosReqAll`,
//!   `mosReqObj`, `mosObjCreate`), lus chez chacun (`GET <objects>`).
//! - Port haut (10541) : les conducteurs (`roCreate`, `roReplace`, `roElementAction`…), gardés
//!   dans `<données>/mos/` ; les plugins les lisent (`GET /api/mos/running-orders`, en attente
//!   longue) et y prennent ce qui les concerne.
//! - Port de requête (10542, profil 3) : `mosReqObjList`, `mosReqSearchableSchema`.
//! - La rédaction de chaque appareil (sa « source ») : celle de ce serveur (Strata Newsroom, qui
//!   s'annonce par `POST /api/mos/ncs`), celle d'un serveur relié (connue par le battement du
//!   cluster : son adresse, son port haut, son NCS ID ; elle envoie ses conducteurs aux appareils
//!   qui la suivent, que son Core lui donne) ou une externe (adresse, port, NCS ID).
//! - Vers la rédaction : l'état des éléments (`roElementStat`) que les plugins donnent
//!   (`POST /api/mos/stat`), sur une connexion à son port haut. Le dernier état de chaque élément
//!   est gardé : redit tant qu'il n'est pas reçu, et redit en entier à une rédaction qui arrive ou
//!   qui renvoie son conducteur (`roCreate`).
//! - La position d'antenne (`roCtrl`, `roReadyToAir`) : gardée dans le conducteur (`air`,
//!   `ready`), pour les plugins.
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
    sync::{watch, Notify},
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
/// Une rédaction annoncée l'est pour ce temps (elle se redit toutes les 30 s).
const ANNOUNCE_TTL_MS: i64 = 120_000;
/// Les états d'éléments gardés, au plus.
const MAX_STATS: usize = 20_000;

// ---------- Les réglages ----------

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct MosSettings {
    /// L'appareil écoute : tenu par le Core selon les modes des plugins ([`apply`]).
    pub enabled: bool,
    /// Le MOS ID de l'appareil, donné à la rédaction.
    pub mos_id: String,
    /// Le NCS ID de la rédaction externe ; vide : celui qu'elle a donné en dernier.
    pub ncs_id: String,
    pub lower_port: u16,
    pub upper_port: u16,
    /// Le port de requête (profil 3).
    pub query_port: u16,
    /// La rédaction : `local` (Strata Newsroom de ce serveur), `cluster:<serveur>` (celle d'un
    /// serveur relié) ou `external` (`ncs_host`, `ncs_port`, `ncs_id`).
    pub source: String,
    /// Externe : où envoyer l'état des éléments (son port haut) ; seules ses connexions sont
    /// acceptées.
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
            query_port: 10542,
            source: "local".into(),
            ncs_host: String::new(),
            ncs_port: 10541,
        }
    }
}

/// La rédaction d'un appareil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    /// Strata Newsroom de ce serveur (elle s'annonce).
    Local,
    /// Strata Newsroom d'un serveur relié (son identifiant de cluster).
    Cluster(&'a str),
    /// Une rédaction externe (adresse, port, NCS ID des réglages).
    External,
}

impl MosSettings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("mos.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        Self::read(&Self::path(data_dir), Self::default())
    }

    /// Lit des réglages ; ceux d'avant le port de requête et la source sont complétés : le port
    /// qui suit le port haut, `external` s'ils nomment une rédaction, sinon `local`.
    fn read(path: &Path, default: MosSettings) -> Self {
        let Some(v) = strata_core::files::read_json::<Value>(path) else { return default };
        let Ok(mut s) = serde_json::from_value::<MosSettings>(v.clone()) else { return default };
        if v.get("queryPort").is_none() {
            s.query_port = s.upper_port.checked_add(1).filter(|p| *p != s.lower_port).unwrap_or(s.upper_port.saturating_sub(1));
        }
        if v.get("source").is_none() {
            s.source = if s.ncs_host.trim().is_empty() { "local".into() } else { "external".into() };
        }
        s
    }

    pub fn source(&self) -> Source<'_> {
        match self.source.as_str() {
            "external" => Source::External,
            s => match s.strip_prefix("cluster:") {
                Some(id) => Source::Cluster(id),
                None => Source::Local,
            },
        }
    }

    pub fn ports(&self) -> [u16; 3] {
        [self.lower_port, self.upper_port, self.query_port]
    }

    pub fn check(&mut self) -> Result<(), String> {
        self.mos_id = self.mos_id.trim().to_string();
        self.ncs_id = self.ncs_id.trim().to_string();
        self.ncs_host = self.ncs_host.trim().to_string();
        self.source = self.source.trim().to_string();
        let id_ok = |s: &str| s.len() <= 128 && s.chars().all(|c| c.is_ascii_graphic());
        if self.mos_id.is_empty() || !id_ok(&self.mos_id) {
            return Err("the MOS ID is 1 to 128 letters, digits and signs, without spaces".into());
        }
        if !id_ok(&self.ncs_id) {
            return Err("the NCS ID is letters, digits and signs, without spaces".into());
        }
        if self.ports().contains(&0) || self.ncs_port == 0 {
            return Err("ports are 1 to 65535".into());
        }
        let [l, u, q] = self.ports();
        if l == u || l == q || u == q {
            return Err("the lower, upper and query ports must differ".into());
        }
        if self.ncs_host.len() > 253 || self.ncs_host.contains(|c: char| c.is_whitespace() || "/?#@".contains(c)) {
            return Err(format!("not an address: {}", self.ncs_host));
        }
        match self.source() {
            Source::Local => self.source = "local".into(),
            Source::Cluster(id) if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric()) => {
                return Err("unknown newsroom system".into());
            }
            Source::Cluster(_) => {}
            Source::External if self.ncs_host.is_empty() => return Err("give the address of the newsroom system".into()),
            Source::External => {}
        }
        Ok(())
    }
}

/// Ce qu'un plugin fait en MOS.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Dans l'appareil du Core.
    Shared,
    /// Son appareil à lui.
    Dedicated,
    Off,
}

/// Les modes des plugins (`mos/modes.json`) ; `default` : celui d'un plugin qui n'y est pas.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
struct Modes {
    default: Option<Mode>,
    apps: BTreeMap<String, Mode>,
}

impl Modes {
    fn of(&self, app: &str) -> Mode {
        self.apps.get(app).copied().or(self.default).unwrap_or(Mode::Shared)
    }

    /// Les modes, repris de l'ancien modèle s'ils n'ont jamais été enregistrés : dans le MOS du
    /// Core (`mos/apps.json`) et lui allumé : partagé ; sinon son appareil propre allumé : dédié ;
    /// sinon désactivé. Un serveur neuf : partagé.
    fn load(data_dir: &Path) -> Modes {
        let dir = data_dir.join("mos");
        if let Some(m) = strata_core::files::read_json::<Modes>(&dir.join("modes.json")) {
            return m;
        }
        let core_file = MosSettings::path(data_dir);
        let fresh = !core_file.exists() && !dir.exists();
        let mut m = Modes::default();
        if !fresh {
            let core_on = MosSettings::load(data_dir).enabled;
            let in_core: BTreeMap<String, bool> = strata_core::files::read_json(&dir.join("apps.json")).unwrap_or_default();
            m.default = Some(if core_on { Mode::Shared } else { Mode::Off });
            let mut ids: Vec<String> = in_core.keys().cloned().collect();
            if let Ok(rd) = std::fs::read_dir(dir.join("apps")) {
                ids.extend(rd.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().to_str().map(str::to_string)));
            }
            for id in ids {
                let own_on = MosSettings::read(&dir.join("apps").join(&id).join("mos.json"), MosSettings::default()).enabled;
                let mode = if in_core.get(&id).copied().unwrap_or(true) && core_on {
                    Mode::Shared
                } else if own_on {
                    Mode::Dedicated
                } else {
                    Mode::Off
                };
                m.apps.insert(id, mode);
            }
        }
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = strata_core::files::write_json(&dir.join("modes.json"), &m, false) {
            tracing::warn!("MOS : impossible d'enregistrer les modes des plugins : {e}");
        }
        m
    }
}

// ---------- Les serveurs reliés ----------

/// Ce qu'un serveur dit de son MOS aux serveurs reliés (dans le battement du cluster).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerMos {
    /// Sa Newsroom, si elle s'est annoncée : son NCS ID et son port haut.
    pub newsroom: Option<PeerNewsroom>,
    /// Ses appareils qui écoutent (le Core, les dédiés).
    pub devices: Vec<PeerDevice>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerNewsroom {
    pub ncs_id: String,
    pub port: u16,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerDevice {
    /// « Strata Core », ou le nom du plugin (appareil dédié).
    pub name: String,
    pub mos_id: String,
    pub lower_port: u16,
    pub upper_port: u16,
    pub query_port: u16,
    /// Sa rédaction (`local`, `cluster:<serveur>`, `external`).
    pub source: String,
    /// Suivant la Newsroom d'un serveur relié : ses plugins HTML5, à leur adresse (avec la clé que
    /// le plugin donne au Core).
    pub plugins: Vec<PeerPlugin>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerPlugin {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub url: String,
}

/// Un serveur relié et son MOS.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// Le nom (ou l'adresse) par lequel il est joint.
    pub host: String,
    pub mos: PeerMos,
}

/// Les serveurs reliés vus en dernier (gardés 10 s : le battement les redit toutes les 3 s).
#[derive(Default)]
struct Peers {
    at: Option<std::time::Instant>,
    list: Vec<Peer>,
}

const PEERS_FOR: Duration = Duration::from_secs(10);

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
    /// La dernière adresse refusée (pas la rédaction des réglages).
    pub refused: Option<String>,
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
    /// Les états pas encore reçus par la rédaction.
    pub pending: usize,
}

/// La rédaction de ce serveur qui s'est annoncée : son NCS ID, son port haut, quand.
#[derive(Debug, Clone)]
struct Announced {
    ncs_id: String,
    port: u16,
    at: i64,
}

/// Le dernier état d'un élément (conducteur, sujet, élément).
#[derive(Debug, Clone)]
struct Stat {
    obj: String,
    channel: String,
    status: String,
    /// La rédaction l'a reçu.
    sent: bool,
    /// L'ordre où il a été donné.
    seq: u64,
}

type StatKey = (String, String, String);

#[derive(Default)]
struct Stats {
    seq: u64,
    by_item: BTreeMap<StatKey, Stat>,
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
    /// Le dernier état de chaque élément, à dire à la rédaction.
    stats: Mutex<Stats>,
    /// Réveille l'envoi (un état donné, une rédaction annoncée).
    wake: Arc<Notify>,
    announced: Mutex<Option<Announced>>,
    /// Le NCS ID et le codage que la rédaction a utilisés en dernier.
    last_ncs: Mutex<String>,
    last_enc: Mutex<Option<Encoding>>,
    /// `None` : l'appareil du Core ; `Some(plugin)` : l'appareil dédié d'un plugin.
    scope: Option<String>,
    /// Du Core : `<données>`, où sont les appareils des plugins (`mos/apps/<plugin>/`).
    data_dir: PathBuf,
    /// Du Core : les appareils des plugins, lus à la demande.
    apps: Mutex<BTreeMap<String, Arc<Mos>>>,
    /// Du Core : les modes des plugins.
    modes: Mutex<Modes>,
    /// Les serveurs reliés (partagés par tous les appareils).
    peers: Arc<Mutex<Peers>>,
    /// Du Core : la clé que chaque plugin donne pour son plugin HTML5 (relue toutes les minutes).
    keys: Mutex<BTreeMap<String, (std::time::Instant, Option<String>)>>,
    /// Du Core : ce que ce serveur dit de son MOS aux serveurs reliés (gardé un instant).
    own_peer: Mutex<Option<(std::time::Instant, PeerMos)>>,
    /// Du Core : les appareils allumés au dernier [`apply`].
    plan: Mutex<Option<Vec<(String, bool)>>>,
}

impl Mos {
    pub fn new(data_dir: &Path) -> Self {
        let modes = Modes::load(data_dir);
        let mut m = Mos::at(MosSettings::path(data_dir), data_dir.join("mos").join("running-orders.json"), None, MosSettings::default(), Arc::default());
        m.data_dir = data_dir.to_path_buf();
        m.modes = Mutex::new(modes);
        m
    }

    fn at(settings_path: PathBuf, path: PathBuf, scope: Option<String>, default: MosSettings, peers: Arc<Mutex<Peers>>) -> Self {
        let saved: Saved = strata_core::files::read_json(&path).unwrap_or_default();
        Mos {
            settings: Mutex::new(MosSettings::read(&settings_path, default)),
            settings_path,
            path,
            ros: Mutex::new(saved.running_orders.into_iter().map(|r| (r.id.clone(), r)).collect()),
            rev: watch::Sender::new(saved.rev),
            status: Mutex::default(),
            tasks: Mutex::default(),
            applying: tokio::sync::Mutex::new(()),
            stats: Mutex::default(),
            wake: Arc::default(),
            announced: Mutex::default(),
            last_ncs: Mutex::default(),
            last_enc: Mutex::default(),
            scope,
            data_dir: PathBuf::new(),
            apps: Mutex::default(),
            modes: Mutex::default(),
            peers,
            keys: Mutex::default(),
            own_peer: Mutex::default(),
            plan: Mutex::default(),
        }
    }

    /// L'appareil dédié d'un plugin (du Core), créé à la demande : MOS ID `strata.<plugin>`, ports
    /// 10640 à 10642.
    pub fn app(&self, id: &str) -> Arc<Mos> {
        let mut apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        apps.entry(id.to_string())
            .or_insert_with(|| {
                let dir = self.data_dir.join("mos").join("apps").join(id);
                let default = MosSettings { mos_id: format!("strata.{id}"), lower_port: 10640, upper_port: 10641, query_port: 10642, ..MosSettings::default() };
                Arc::new(Mos::at(dir.join("mos.json"), dir.join("running-orders.json"), Some(id.to_string()), default, self.peers.clone()))
            })
            .clone()
    }

    /// Le mode MOS d'un plugin.
    pub fn mode(&self, app: &str) -> Mode {
        self.modes.lock().unwrap_or_else(|e| e.into_inner()).of(app)
    }

    /// Change les modes de plugins (et les enregistre).
    pub fn set_modes(&self, changes: &BTreeMap<String, Mode>) -> Result<(), String> {
        let mut m = self.modes.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = m.clone();
        next.apps.extend(changes.iter().map(|(k, v)| (k.clone(), *v)));
        if next == *m {
            return Ok(());
        }
        let dir = self.data_dir.join("mos");
        let _ = std::fs::create_dir_all(&dir);
        strata_core::files::write_json(&dir.join("modes.json"), &next, false).map_err(|e| format!("cannot save the MOS settings: {e}"))?;
        *m = next;
        drop(m);
        self.rev.send_modify(|r| *r += 1);
        Ok(())
    }

    /// Cet appareil sert-il le plugin (ses objets, ses places) ?
    fn serves(&self, app: &str) -> bool {
        match &self.scope {
            None => self.mode(app) == Mode::Shared,
            Some(own) => own == app,
        }
    }

    /// Les serveurs reliés vus il y a moins de 10 s.
    pub fn peers(&self) -> Vec<Peer> {
        let p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        if p.at.is_some_and(|t| t.elapsed() < PEERS_FOR) {
            p.list.clone()
        } else {
            Vec::new()
        }
    }

    /// Ce que le cluster dit des autres serveurs (le battement, toutes les 3 s).
    pub fn set_peers(&self, list: Vec<Peer>) {
        let mut p = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        p.at = Some(std::time::Instant::now());
        p.list = list;
    }

    /// Allume ou coupe l'appareil (selon les modes) ; enregistré s'il change.
    fn set_enabled(&self, on: bool) {
        let mut set = self.settings();
        if set.enabled == on {
            return;
        }
        set.enabled = on;
        if let Some(d) = self.settings_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = strata_core::files::write_json(&self.settings_path, &set, false) {
            tracing::warn!("MOS : impossible d'enregistrer les réglages : {e}");
        }
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = set;
        self.rev.send_modify(|r| *r += 1);
    }

    /// La Newsroom de ce serveur qui s'est annoncée il y a moins de 2 min : (NCS ID, port haut).
    pub fn announced(&self) -> Option<(String, u16)> {
        self.announced.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|a| now_ms() - a.at <= ANNOUNCE_TTL_MS).map(|a| (a.ncs_id.clone(), a.port))
    }

    pub fn settings(&self) -> MosSettings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Enregistre et prend de nouveaux réglages (sans relancer l'écoute : [`apply`]). Allumé ou
    /// non, c'est le Core qui le tient.
    pub fn set_settings(&self, mut s: MosSettings) -> Result<MosSettings, String> {
        s.check()?;
        s.enabled = self.settings().enabled;
        if let Some(d) = self.settings_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        strata_core::files::write_json(&self.settings_path, &s, false).map_err(|e| format!("cannot save the MOS settings: {e}"))?;
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = s.clone();
        self.rev.send_modify(|r| *r += 1);
        Ok(s)
    }

    pub fn rev(&self) -> u64 {
        *self.rev.borrow()
    }

    pub fn running_orders(&self) -> Vec<RunningOrder> {
        self.ros.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_status(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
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
                tracing::warn!("MOS : impossible d'enregistrer les conducteurs : {e}");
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
        tracing::info!("MOS : conducteur {} ({} sujets)", ro.id, ro.stories.len());
        // Un conducteur renvoyé garde sa position d'antenne.
        self.change(|ros| {
            if let Some(old) = ros.get(&ro.id) {
                ro.ready = old.ready;
                if ro.stories.iter().any(|s| s.id == old.air) {
                    ro.air = old.air.clone();
                }
            }
            ros.insert(ro.id.clone(), ro);
            (true, "OK".into())
        })
    }

    fn update_ro(&self, ro_id: &str, f: impl FnOnce(&mut RunningOrder) -> Result<(), String>) -> String {
        self.change(|ros| {
            let Some(ro) = ros.get_mut(ro_id) else { return (false, format!("unknown running order {ro_id}")) };
            let mut copy = ro.clone();
            match f(&mut copy) {
                Ok(()) if copy == *ro => (false, "OK".into()),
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

    /// Garde l'état d'un élément pour la rédaction : faux s'il est déjà celui qu'elle a reçu.
    pub fn put_stat(&self, key: StatKey, obj: String, channel: String, status: String) -> bool {
        let mut st = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        if st.by_item.get(&key).is_some_and(|x| x.status == status && x.sent) {
            return false;
        }
        if st.by_item.len() >= MAX_STATS && !st.by_item.contains_key(&key) {
            // Plein : les plus anciens déjà reçus partent.
            let mut old: Vec<(u64, StatKey)> = st.by_item.iter().filter(|(_, x)| x.sent).map(|(k, x)| (x.seq, k.clone())).collect();
            old.sort();
            for (_, k) in old.into_iter().take(MAX_STATS / 10) {
                st.by_item.remove(&k);
            }
        }
        st.seq += 1;
        let seq = st.seq;
        st.by_item.insert(key, Stat { obj, channel, status, sent: false, seq });
        drop(st);
        self.wake.notify_one();
        true
    }

    /// Le plus ancien état pas encore reçu, et combien attendent.
    fn next_stat(&self) -> (Option<(StatKey, Stat)>, usize) {
        let st = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        let mut n = 0;
        let mut first: Option<(&StatKey, &Stat)> = None;
        for (k, x) in st.by_item.iter().filter(|(_, x)| !x.sent) {
            n += 1;
            if first.is_none_or(|(_, f)| x.seq < f.seq) {
                first = Some((k, x));
            }
        }
        (first.map(|(k, x)| (k.clone(), x.clone())), n)
    }

    /// La rédaction a reçu cet état (s'il n'a pas changé depuis).
    fn stat_sent(&self, key: &StatKey, seq: u64) {
        if let Some(x) = self.stats.lock().unwrap_or_else(|e| e.into_inner()).by_item.get_mut(key).filter(|x| x.seq == seq) {
            x.sent = true;
        }
    }

    /// Tout redire à la rédaction : les états d'un conducteur (`Some`), ou tous.
    fn replay_stats(&self, ro_id: Option<&str>) {
        let mut st = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        for (_, x) in st.by_item.iter_mut().filter(|(k, _)| ro_id.is_none_or(|r| k.0 == r)) {
            x.sent = false;
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Oublie les états des éléments qui ne sont plus dans leur conducteur.
    fn prune_stats(&self) {
        let ros = self.ros.lock().unwrap_or_else(|e| e.into_inner());
        self.stats
            .lock()
            .unwrap()
            .by_item
            .retain(|(ro, story, item), _| ros.get(ro).is_some_and(|r| r.stories.iter().any(|s| &s.id == story && s.items.iter().any(|i| &i.id == item))));
    }

    /// Une rédaction de ce serveur s'annonce : vrai si c'est à elle que l'état est envoyé.
    pub fn announce(&self, ncs_id: String, port: u16) -> bool {
        let now = now_ms();
        let mut a = self.announced.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = a.as_ref().is_none_or(|x| x.port != port || x.ncs_id != ncs_id || now - x.at > ANNOUNCE_TTL_MS);
        *a = Some(Announced { ncs_id, port, at: now });
        drop(a);
        let used = self.settings().source() == Source::Local;
        if fresh && used {
            // Elle vient d'arriver (ou de revenir) : tout lui est redit.
            self.replay_stats(None);
        }
        used
    }

    /// Où envoyer l'état : (hôte, port, NCS ID), selon la source. Externe : la rédaction des
    /// réglages ; ce serveur : la Newsroom annoncée ; un serveur relié : sa Newsroom, telle que le
    /// cluster la dit.
    fn report_target(&self) -> Option<(String, u16, String)> {
        let set = self.settings();
        let last = || self.last_ncs.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let pick = |given: String| {
            if !set.ncs_id.is_empty() {
                set.ncs_id.clone()
            } else if !given.is_empty() {
                given
            } else {
                last()
            }
        };
        match set.source() {
            Source::External => {
                if set.ncs_host.is_empty() {
                    return None;
                }
                Some((set.ncs_host.clone(), set.ncs_port, pick(String::new())))
            }
            Source::Local => {
                let (ncs, port) = self.announced()?;
                Some(("127.0.0.1".into(), port, pick(ncs)))
            }
            Source::Cluster(id) => {
                let p = self.peers().into_iter().find(|p| p.id == id && !p.host.is_empty())?;
                let n = p.mos.newsroom?;
                let ncs = if n.ncs_id.is_empty() { last() } else { n.ncs_id };
                Some((p.host, n.port, ncs))
            }
        }
    }

    /// D'où la rédaction peut se connecter (aucun mot de passe en MOS) : `Some(hôte)`, de lui seul (et de cette machine) ; `Some("")` : de cette machine seule.
    fn allowed_host(&self) -> Option<String> {
        let set = self.settings();
        match set.source() {
            Source::Local => Some(String::new()),
            Source::External => Some(set.ncs_host),
            Source::Cluster(id) => Some(self.peers().into_iter().find(|p| p.id == id).map(|p| p.host).unwrap_or_default()),
        }
    }
}

// ---------- Les messages reçus ----------

/// Traite un message de la rédaction ; rend la réponse à envoyer sur la même connexion.
/// Bloquant (enregistre, lit les objets des applis).
pub fn handle(mos: &Mos, xml: &str, objects: &dyn Fn() -> Vec<AppObject>) -> Option<String> {
    handle_with(mos, xml, objects, &|_| Err("no app takes this".into()))
}

/// Comme `handle`, avec ce qui demande une place à une appli (`mosObjCreate`, `mosReqObjAction`).
pub fn handle_with(mos: &Mos, xml: &str, objects: &dyn Fn() -> Vec<AppObject>, ask: &dyn Fn(objects::Ask) -> Result<AppObject, String>) -> Option<String> {
    let set = mos.settings();
    let doc = match roxmltree::Document::parse(xml) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("MOS : XML invalide : {e}");
            return None;
        }
    };
    let root = doc.root_element();
    let ncs_id = text(root, "ncsID");
    if !ncs_id.is_empty() {
        *mos.last_ncs.lock().unwrap_or_else(|e| e.into_inner()) = ncs_id.clone();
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
        "mosReqAll" => objects::list_all(&objects()),
        // Profil 3 (port de requête) : une recherche dans les objets, et ce qui s'y cherche.
        "mosReqObjList" => objects::obj_list(&proto::parse_query(cmd), &objects()),
        "mosReqSearchableSchema" => objects::searchable_schema(cmd.attribute("username").unwrap_or_default()),
        "mosReqObj" => {
            let id = text(cmd, "objID");
            match objects().into_iter().find(|o| o.obj_id == id) {
                Some(o) => objects::mos_obj(&o),
                None => proto::mos_nack(&id, "unknown object"),
            }
        }
        "mosObjCreate" | "mosReqObjAction" => {
            let a = proto::parse_ask(cmd);
            let id = a.obj_id.clone();
            match ask(a) {
                Ok(o) => proto::mos_ack(if o.obj_id.is_empty() { &id } else { &o.obj_id }),
                Err(e) => proto::mos_nack(&id, &e),
            }
        }
        "roCreate" | "roReplace" => {
            let ro = proto::parse_ro(cmd);
            let id = ro.id.clone();
            let st = mos.store_ro(ro);
            mos.prune_stats();
            if name == "roCreate" {
                // Une rédaction qui (re)crée son conducteur ne sait plus l'état de ses éléments.
                mos.replay_stats(Some(&id));
            }
            proto::ro_ack(&id, &st)
        }
        "roMetadataReplace" => {
            let slug = text(cmd, "roSlug");
            let (room, channels) = proto::parse_room(cmd);
            proto::ro_ack(
                &ro_id,
                &mos.update_ro(&ro_id, |ro| {
                    ro.slug = slug;
                    ro.room = room;
                    ro.channels = channels;
                    Ok(())
                }),
            )
        }
        "roElementAction" => {
            let st = mos.update_ro(&ro_id, |ro| {
                ro.element_action(cmd)?;
                if !ro.stories.iter().any(|s| s.id == ro.air) {
                    ro.air.clear();
                }
                Ok(())
            });
            mos.prune_stats();
            proto::ro_ack(&ro_id, &st)
        }
        "roDelete" => {
            let st = mos.delete_ro(&ro_id);
            mos.prune_stats();
            proto::ro_ack(&ro_id, &st)
        }
        // La position d'antenne : le sujet lancé (EXECUTE), arrêté (STOP).
        "roCtrl" => {
            let story = text(cmd, "storyID");
            let command = text(cmd, "command").to_ascii_uppercase();
            proto::ro_ack(
                &ro_id,
                &mos.update_ro(&ro_id, |ro| {
                    match command.as_str() {
                        "EXECUTE" if story.is_empty() || ro.stories.iter().any(|s| s.id == story) => ro.air = story,
                        "EXECUTE" => return Err(format!("unknown story {story}")),
                        "STOP" if story.is_empty() || ro.air == story => ro.air.clear(),
                        _ => {}
                    }
                    Ok(())
                }),
            )
        }
        "roReadyToAir" => {
            let ready = text(cmd, "roAir").eq_ignore_ascii_case("READY");
            proto::ro_ack(
                &ro_id,
                &mos.update_ro(&ro_id, |ro| {
                    ro.ready = ready;
                    Ok(())
                }),
            )
        }
        "roReq" => match mos.ros.lock().unwrap_or_else(|e| e.into_inner()).get(&ro_id) {
            Some(ro) => proto::ro_list(ro),
            None => proto::ro_ack(&ro_id, &format!("unknown running order {ro_id}")),
        },
        "roReqAll" => proto::ro_list_all(mos.ros.lock().unwrap_or_else(|e| e.into_inner()).values()),
        // Reçus ; rien à faire pour le Core (les applis jouent).
        "roItemCue" | "roStorySend" => proto::ro_ack(&ro_id, "OK"),
        "mosAck" | "roAck" => return None,
        other => {
            tracing::info!("MOS : {other} non pris en charge");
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

/// Les canaux de chaque appli en marche, lus en parallèle.
fn channels_by_app(apps: &[(crate::apps::Installed, bool)]) -> Vec<Vec<objects::Channel>> {
    std::thread::scope(|sc| {
        let jobs: Vec<_> = apps
            .iter()
            .map(|(a, on)| {
                let path = a.manifest.mos.as_ref().and_then(|m| m.channels.clone()).filter(|_| *on);
                let port = a.manifest.port;
                sc.spawn(move || path.map(|p| objects::fetch_channels(port, &p)).unwrap_or_default())
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
    })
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

/// Les objets des applis en marche que sert l'appareil.
pub fn app_objects(s: &AppState, dev: &Mos) -> Vec<AppObject> {
    let apps: Vec<_> = mos_apps(s).into_iter().filter(|(a, on)| *on && dev.serves(&a.manifest.id)).collect();
    objects_by_app(&apps).into_iter().flatten().flatten().collect()
}

/// Demande une place à l'appli voulue : celle nommée, celle de l'objet (`<appli>:…`), sinon la
/// première en marche qui en réserve.
pub fn app_ask(s: &AppState, dev: &Mos, a: objects::Ask) -> Result<AppObject, String> {
    let of_obj = a.obj_id.split_once(':').map(|(app, _)| app.to_string()).unwrap_or_default();
    let want = if a.connector.is_empty() { of_obj } else { a.connector.clone() };
    let apps = mos_apps(s);
    let (app, path) = apps
        .iter()
        .filter(|(x, on)| *on && dev.serves(&x.manifest.id) && (want.is_empty() || x.manifest.id == want))
        .find_map(|(x, _)| x.manifest.mos.as_ref().and_then(|m| m.create.clone()).map(|p| (x, p)))
        .ok_or("no app takes this")?;
    objects::ask(app.manifest.port, &path, &a)
}

// ---------- L'écoute ----------

/// Une connexion comptée tant qu'elle vit (même arrêtée de force), dans son tour d'écoute.
struct Counted(Weak<Mos>, u64);

impl Drop for Counted {
    fn drop(&mut self) {
        if let Some(dev) = self.0.upgrade() {
            dev.set_status(|st| {
                if st.generation == self.1 {
                    st.connections = st.connections.saturating_sub(1);
                }
            });
        }
    }
}

/// Les appareils qui doivent écouter : `(None, …)` le Core (un plugin y est), puis chaque plugin
/// (`Some(id)`) : dédié et actif.
fn plan(s: &AppState) -> Vec<(Option<String>, bool)> {
    let ids: Vec<String> = mos_apps(s).into_iter().map(|(a, _)| a.manifest.id).collect();
    let core_on = ids.iter().any(|id| s.mos.mode(id) == Mode::Shared);
    let known: Vec<String> = s.mos.apps.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
    let mut out = vec![(None, core_on)];
    for id in ids.iter().chain(known.iter().filter(|k| !ids.contains(k))) {
        out.push((Some(id.clone()), ids.contains(id) && s.mos.mode(id) == Mode::Dedicated));
    }
    out
}

/// (Re)lance l'écoute des appareils (celui du Core, les dédiés) et l'envoi vers les rédactions
/// selon les modes et les réglages.
pub async fn apply(s: &Shared) {
    let want = {
        let s2 = s.clone();
        blocking(move || plan(&s2)).await.unwrap_or_default()
    };
    *s.mos.plan.lock().unwrap_or_else(|e| e.into_inner()) = Some(want.iter().map(|(id, on)| (id.clone().unwrap_or_default(), *on)).collect());
    // Les ports pris, d'abord par le Core : un appareil dédié sur les mêmes reste coupé.
    let mut taken: Vec<u16> = Vec::new();
    for (id, on) in want {
        let dev = match &id {
            None => s.mos.clone(),
            Some(id) => s.mos.app(id),
        };
        dev.set_enabled(on);
        let set = dev.settings();
        let free = set.ports().iter().all(|p| !taken.contains(p));
        if on && free {
            taken.extend(set.ports());
        }
        apply_dev(s, &dev, free).await;
        if on && !free {
            dev.set_status(|st| st.error = Some("these ports are already used by another MOS device".into()));
        }
    }
}

/// Tient l'écoute en accord avec les plugins actifs (un plugin installé, arrêté, retiré…).
pub fn start(s: &Shared) {
    let weak = Arc::downgrade(s);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let Some(s) = weak.upgrade() else { return };
            let s2 = s.clone();
            let Ok(want) = blocking(move || plan(&s2)).await else { continue };
            let want: Vec<(String, bool)> = want.into_iter().map(|(id, on)| (id.unwrap_or_default(), on)).collect();
            let same = s.mos.plan.lock().unwrap_or_else(|e| e.into_inner()).as_ref() == Some(&want);
            if !same {
                apply(&s).await;
            }
        }
    });
}

async fn apply_dev(s: &Shared, dev: &Arc<Mos>, allowed: bool) {
    let _one = dev.applying.lock().await;
    let old: Vec<JoinHandle<()>> = std::mem::take(&mut *dev.tasks.lock().unwrap_or_else(|e| e.into_inner()));
    for t in old {
        // Fini avant de rouvrir les ports (ses connexions avec).
        t.abort();
        let _ = t.await;
    }
    let set = dev.settings();
    dev.set_status(|st| *st = Status { generation: st.generation + 1, ..Status::default() });
    if !set.enabled || !allowed {
        return;
    }
    let mut tasks = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for port in set.ports() {
        match TcpListener::bind(("0.0.0.0", port)).await {
            Ok(l) => {
                tracing::info!("appareil MOS {} sur TCP {port}", set.mos_id);
                tasks.push(tokio::spawn(accept_loop(Arc::downgrade(s), Arc::downgrade(dev), l)));
            }
            Err(e) => {
                tracing::warn!("MOS : impossible d'écouter sur le port TCP {port} : {e}");
                errors.push(format!("cannot listen on TCP port {port}: {e}"));
            }
        }
    }
    tasks.push(tokio::spawn(send_loop(Arc::downgrade(dev))));
    let target = dev.report_target();
    dev.set_status(|st| {
        st.listening = errors.len() < set.ports().len();
        st.error = (!errors.is_empty()).then(|| errors.join("; "));
        st.report.host = target.map(|(h, p, _)| format!("{h}:{p}"));
    });
    *dev.tasks.lock().unwrap_or_else(|e| e.into_inner()) = tasks;
}

async fn accept_loop(weak: Weak<AppState>, wdev: Weak<Mos>, listener: TcpListener) {
    // Les connexions : arrêtées avec l'écoute.
    let mut conns = JoinSet::new();
    loop {
        let Ok((sock, peer)) = listener.accept().await else {
            // Plus de descripteurs… : sans tourner à vide.
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        while conns.try_join_next().is_some() {}
        let Some(dev) = wdev.upgrade() else { return };
        let host = dev.allowed_host();
        // Cette machine, par sa propre adresse.
        let own = sock.local_addr().is_ok_and(|a| a.ip() == peer.ip());
        if !own && !from_ncs(host.as_deref(), peer.ip()).await {
            tracing::warn!("MOS : {peer} refusé (pas la rédaction des réglages)");
            dev.set_status(|st| st.refused = Some(peer.ip().to_canonical().to_string()));
            continue;
        }
        if dev.status().connections >= MAX_CONNECTIONS {
            tracing::warn!("MOS : {peer} refusé (trop de connexions)");
            continue;
        }
        tracing::info!("MOS : rédaction {peer} connectée");
        let generation = {
            let mut st = dev.status.lock().unwrap_or_else(|e| e.into_inner());
            st.connections += 1;
            st.generation
        };
        drop(dev);
        let guard = Counted(wdev.clone(), generation);
        keepalive(&sock);
        let (weak, wdev) = (weak.clone(), wdev.clone());
        conns.spawn(async move {
            let _guard = guard;
            if let Err(e) = connection(weak, wdev, sock).await {
                tracing::debug!("MOS: connection {peer} closed: {e}");
            }
        });
    }
}

/// Une rédaction partie sans le dire (câble, pare-feu) est vue en une minute : sa connexion resterait
/// comptée, et les suivantes finiraient refusées.
fn keepalive(sock: &TcpStream) {
    use std::os::fd::AsRawFd;
    let set = |level, name, v: libc::c_int| {
        // SAFETY: an int option on a socket we own; the pointer is valid for the call.
        unsafe { libc::setsockopt(sock.as_raw_fd(), level, name, (&v as *const libc::c_int).cast(), size_of::<libc::c_int>() as libc::socklen_t) };
    };
    set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 30);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 10);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 3);
}

/// `ip` est-elle la rédaction que `host` nomme (`None` : toutes ; « » : aucune), ou cette machine ?
async fn from_ncs(host: Option<&str>, ip: std::net::IpAddr) -> bool {
    let Some(host) = host.map(str::trim) else { return true };
    if ip.is_loopback() || ip.to_canonical().is_loopback() {
        return true;
    }
    if host.is_empty() {
        return false;
    }
    let ip = ip.to_canonical();
    match tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host, 0))).await {
        Ok(Ok(mut addrs)) => addrs.any(|a| a.ip().to_canonical() == ip),
        _ => host.parse::<std::net::IpAddr>().is_ok_and(|h| h.to_canonical() == ip),
    }
}

async fn connection(weak: Weak<AppState>, wdev: Weak<Mos>, mut sock: TcpStream) -> std::io::Result<()> {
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
            let (Some(s), Some(dev)) = (weak.upgrade(), wdev.upgrade()) else { return Ok(()) };
            *dev.last_enc.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            let reply = tokio::task::spawn_blocking(move || handle_with(&dev, &msg, &|| app_objects(&s, &dev), &|a| app_ask(&s, &dev, a))).await.ok().flatten();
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

/// Envoie `bytes` à la rédaction et rend son accusé : sur la connexion gardée, puis sur une
/// nouvelle (une connexion perdue est rouverte).
async fn send_one(conn: &mut Option<TcpStream>, host: &str, port: u16, bytes: &[u8]) -> Result<String, String> {
    let wait = Duration::from_secs(5);
    let mut why = String::from("no answer");
    for _ in 0..2 {
        if conn.is_none() {
            match tokio::time::timeout(wait, TcpStream::connect((host, port))).await {
                Ok(Ok(c)) => *conn = Some(c),
                Ok(Err(e)) => return Err(format!("cannot reach {host}:{port}: {e}")),
                Err(_) => return Err(format!("{host}:{port} does not answer")),
            }
        }
        let Some(sock) = conn.as_mut() else { break };
        let answer = async {
            sock.write_all(bytes).await?;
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
            Ok(Ok(reply)) => return Ok(reply),
            Ok(Err(e)) => why = format!("{host}:{port}: {e}"),
            Err(_) => why = format!("{host}:{port}: no answer"),
        }
        *conn = None;
    }
    Err(why)
}

/// Dit à la rédaction l'état des éléments, du plus ancien au plus récent : chaque état est
/// gardé tant qu'elle ne l'a pas reçu, et redit plus tard si elle ne répond pas.
async fn send_loop(weak: Weak<Mos>) {
    let mut conn: Option<TcpStream> = None;
    let mut at: Option<(String, u16)> = None;
    let mut id: u64 = 1;
    // La rédaction vue au tour d'avant : une autre (ou une qui revient) se fait tout redire.
    let mut known: Option<(String, u16)> = None;
    loop {
        let Some(s) = weak.upgrade() else { return };
        let wake = s.wake.clone();
        let target = s.report_target();
        let now = target.as_ref().map(|(h, p, _)| (h.clone(), *p));
        if now.is_some() && now != known {
            s.replay_stats(None);
        }
        known = now;
        let (next, pending) = s.next_stat();
        s.set_status(|st| {
            st.report.pending = pending;
            st.report.host = target.as_ref().map(|(h, p, _)| format!("{h}:{p}"));
            if target.is_none() {
                st.report.connected = false;
            }
        });
        let (Some((key, stat)), Some((host, port, ncs))) = (next, target) else {
            drop(s);
            tokio::select! {
                _ = wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
            continue;
        };
        if at.as_ref().is_some_and(|(h, p)| h != &host || *p != port) {
            conn = None;
        }
        at = Some((host.clone(), port));
        let enc = s.last_enc.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(Encoding::Utf16Be);
        let mos_id = s.settings().mos_id;
        drop(s);
        let body = proto::element_stat(&key.0, &key.1, &key.2, &stat.obj, &stat.channel, &stat.status);
        let bytes = proto::encode(&proto::wrap(&mos_id, &ncs, &id.to_string(), &body), enc);
        id += 1;
        let r = send_one(&mut conn, &host, port, &bytes).await;
        let Some(s) = weak.upgrade() else { return };
        match r {
            Ok(reply) => {
                if reply.contains("NACK") {
                    tracing::warn!("MOS : la rédaction a refusé un état : {reply}");
                }
                s.stat_sent(&key, stat.seq);
                s.set_status(|st| {
                    let r = &mut st.report;
                    r.sent += 1;
                    r.connected = true;
                    r.error = None;
                    r.last_status = Some(stat.status.clone());
                    r.last_at = Some(now_ms());
                });
            }
            Err(why) => {
                s.set_status(|st| {
                    st.report.connected = false;
                    st.report.error = Some(why.clone());
                });
                drop(s);
                // Plus tard : la rédaction n'est pas là.
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }
    }
}

// ---------- Les routes ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/mos", get(read).put(write))
        .route("/api/mos/running-orders", get(running_orders))
        .route("/api/mos/stat", post(stat))
        .route("/api/mos/ncs", post(announce))
        .route("/api/mos/device", get(device))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DeviceQ {
    /// L'adresse par laquelle la personne arrive sur l'appli qui demande (son `X-Forwarded-Host`) :
    /// les adresses des plugins HTML5 sont données pour elle.
    at: Option<String>,
}

/// La clé du plugin HTML5 d'un plugin (`[mos] key`), relue toutes les minutes.
fn plugin_key(s: &AppState, a: &crate::apps::Installed, on: bool) -> Option<String> {
    let path = a.manifest.mos.as_ref()?.key.clone().filter(|_| on)?;
    let id = &a.manifest.id;
    if let Some((t, k)) = s.mos.keys.lock().unwrap_or_else(|e| e.into_inner()).get(id) {
        if t.elapsed() < Duration::from_secs(60) {
            return k.clone();
        }
    }
    let k = objects::fetch_key(a.manifest.port, &path);
    s.mos.keys.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), (std::time::Instant::now(), k.clone()));
    k
}

/// L'adresse du plugin HTML5 d'un plugin vue de `at`, avec le MOS ID de son appareil et sa clé.
fn plugin_url(cfg: &crate::config::ServerConfig, a: &crate::apps::Installed, at: Option<&str>, mos_id: Option<&str>, key: Option<&str>) -> Option<String> {
    let p = a.manifest.mos.as_ref()?.plugin.clone()?;
    let mut url = format!("{}{p}", cfg.app_url_at(&a.manifest.id, a.manifest.port, at).trim_end_matches('/'));
    for (k, v) in [("mosID", mos_id), ("key", key)] {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&format!("{k}={}", crate::sso::enc(v)));
        }
    }
    Some(url)
}

/// Pour la Newsroom de ce serveur : l'appareil MOS du Core (son MOS ID, ses ports ; allumé s'il la
/// suit), les plugins HTML5 à l'adresse où la personne les ouvre, et les autres appareils qui la
/// suivent (`followers` : les dédiés de ce serveur, ceux des serveurs reliés), à qui elle envoie
/// aussi ses conducteurs.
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
    let set = s.mos.settings();
    let follows = set.source() == Source::Local;
    let (plugins, connectors, followers) = blocking(move || {
        let cfg = s2.config.load();
        // Tous les plugins MOS : leurs voies (players, recorders…) se choisissent dans les régies
        // même quand le plugin a son appareil ; ses objets et son plugin HTML5, par le Core partagé.
        let apps = mos_apps(&s2);
        let channels = channels_by_app(&apps);
        let mut plugins = Vec::new();
        let mut connectors = Vec::new();
        let mut followers = Vec::new();
        for ((a, on), channels) in apps.iter().zip(channels) {
            let Some(m) = a.manifest.mos.as_ref() else { continue };
            let mode = s2.mos.mode(&a.manifest.id);
            let here = mode == Mode::Shared;
            let base = cfg.app_url_at(&a.manifest.id, a.manifest.port, at.as_deref()).trim_end_matches('/').to_string();
            let url = plugin_url(&cfg, a, at.as_deref(), None, None).filter(|_| here);
            if let Some(url) = url.as_ref().filter(|_| follows) {
                plugins.push(json!({"id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "url": url, "running": on}));
            }
            connectors.push(json!({"id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "kind": m.kind, "running": on,
                "base": base, "url": url, "objects": here && !m.objects.is_empty(), "create": here && m.create.is_some(), "channels": channels}));
            // Son appareil dédié, s'il suit la Newsroom de ce serveur.
            let dev = s2.mos.app(&a.manifest.id);
            let ds = dev.settings();
            if mode == Mode::Dedicated && ds.enabled && ds.source() == Source::Local {
                let p = plugin_url(&cfg, a, at.as_deref(), Some(&ds.mos_id), None)
                    .map(|url| json!({"id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "url": url, "running": on}));
                followers.push(json!({"name": a.manifest.name, "mosId": ds.mos_id, "host": "127.0.0.1", "lowerPort": ds.lower_port,
                    "upperPort": ds.upper_port, "plugins": p.into_iter().collect::<Vec<_>>()}));
            }
        }
        // Les appareils des serveurs reliés qui la suivent.
        let me = format!("cluster:{}", s2.cluster.id);
        for p in s2.mos.peers() {
            for d in p.mos.devices.iter().filter(|d| d.source == me && !p.host.is_empty()) {
                let plugins: Vec<Value> =
                    d.plugins.iter().map(|x| json!({"id": x.id, "name": x.name, "icon": x.icon, "url": x.url, "running": true})).collect();
                followers.push(json!({"name": format!("{} · {}", d.name, p.name), "mosId": d.mos_id, "host": p.host, "lowerPort": d.lower_port,
                    "upperPort": d.upper_port, "server": p.id, "serverName": p.name, "plugins": plugins}));
            }
        }
        (plugins, connectors, followers)
    })
    .await?;
    Ok(Json(json!({"enabled": set.enabled && follows, "mosId": set.mos_id, "lowerPort": set.lower_port, "upperPort": set.upper_port,
        "queryPort": set.query_port, "plugins": plugins, "connectors": connectors, "followers": followers})))
}

/// Ce que ce serveur dit de son MOS aux serveurs reliés (le battement) : sa Newsroom annoncée, ses
/// appareils qui écoutent, et pour ceux qui suivent la Newsroom d'un serveur relié, leurs plugins
/// HTML5 avec leur clé. Bloquant ; gardé 2 s.
pub fn peer_mos(s: &AppState) -> PeerMos {
    if let Some((t, p)) = s.mos.own_peer.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if t.elapsed() < Duration::from_secs(2) {
            return p.clone();
        }
    }
    let cfg = s.config.load();
    let host = crate::cluster::member_host(s);
    let apps = mos_apps(s);
    let plugins_of = |list: &[&(crate::apps::Installed, bool)], set: &MosSettings| -> Vec<PeerPlugin> {
        if !matches!(set.source(), Source::Cluster(_)) {
            return Vec::new();
        }
        list.iter()
            .filter(|(_, on)| *on)
            .filter_map(|(a, on)| {
                let key = plugin_key(s, a, *on);
                let url = plugin_url(&cfg, a, host.as_deref(), Some(&set.mos_id), key.as_deref())?;
                Some(PeerPlugin { id: a.manifest.id.clone(), name: a.manifest.name.clone(), icon: a.manifest.icon.clone(), url })
            })
            .collect()
    };
    let device = |name: &str, set: &MosSettings, plugins: Vec<PeerPlugin>| PeerDevice {
        name: name.to_string(),
        mos_id: set.mos_id.clone(),
        lower_port: set.lower_port,
        upper_port: set.upper_port,
        query_port: set.query_port,
        source: set.source.clone(),
        plugins,
    };
    let mut devices = Vec::new();
    let core = s.mos.settings();
    if core.enabled {
        let shared: Vec<_> = apps.iter().filter(|(a, _)| s.mos.mode(&a.manifest.id) == Mode::Shared).collect();
        devices.push(device("Strata Core", &core, plugins_of(&shared, &core)));
    }
    for x in apps.iter().filter(|(a, _)| s.mos.mode(&a.manifest.id) == Mode::Dedicated) {
        let set = s.mos.app(&x.0.manifest.id).settings();
        if set.enabled {
            devices.push(device(&x.0.manifest.name, &set, plugins_of(&[x], &set)));
        }
    }
    let p = PeerMos { newsroom: s.mos.announced().map(|(ncs_id, port)| PeerNewsroom { ncs_id, port }), devices };
    *s.mos.own_peer.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), p.clone()));
    p
}

/// La rédaction d'un appareil, pour comparer : ce serveur (son identifiant), un serveur relié, ou
/// une externe (son adresse).
fn newsroom_of(server: &str, set: &MosSettings) -> String {
    match set.source() {
        Source::Local => server.to_string(),
        Source::Cluster(id) => id.to_string(),
        Source::External => format!("@{}", set.ncs_host.to_ascii_lowercase()),
    }
}

/// Un autre appareil (de ce serveur ou d'un serveur relié) donne-t-il le même MOS ID à la même
/// rédaction ? Son nom.
fn mos_id_taken(s: &AppState, me: Option<&str>, set: &MosSettings) -> Option<String> {
    let here = s.cluster.id.as_str();
    let mine = newsroom_of(here, set);
    let core = s.mos.settings();
    if me.is_some() && core.enabled && core.mos_id == set.mos_id && newsroom_of(here, &core) == mine {
        return Some("Strata Core".into());
    }
    for (a, _) in mos_apps(s) {
        let id = a.manifest.id.as_str();
        if Some(id) == me || s.mos.mode(id) != Mode::Dedicated {
            continue;
        }
        let o = s.mos.app(id).settings();
        if o.enabled && o.mos_id == set.mos_id && newsroom_of(here, &o) == mine {
            return Some(a.manifest.name);
        }
    }
    for p in s.mos.peers() {
        for d in &p.mos.devices {
            let theirs = MosSettings { source: d.source.clone(), ..MosSettings::default() };
            if d.mos_id == set.mos_id && !matches!(theirs.source(), Source::External) && newsroom_of(&p.id, &theirs) == mine {
                return Some(format!("{} · {}", d.name, p.name));
            }
        }
    }
    None
}

/// off, listening ou connected.
fn dev_state(dev: &Mos) -> &'static str {
    let st = dev.status();
    if !st.listening {
        "off"
    } else if st.connections > 0 {
        "connected"
    } else {
        "listening"
    }
}

/// L'état d'un appareil, pour les réglages.
fn dev_status(s: &AppState, dev: &Mos) -> Value {
    let st = dev.status();
    let set = dev.settings();
    let taken = set.enabled.then(|| mos_id_taken(s, dev.scope.as_deref(), &set)).flatten();
    json!({"state": dev_state(dev), "connections": st.connections, "lastMessage": st.last_message, "lastMessageAt": st.last_message_at,
        "error": st.error, "report": st.report, "taken": taken, "refused": st.refused})
}

/// Ce que montrent les réglages (aussi pour le maître : Exploitation › Postes).
pub(crate) async fn view(s: &Shared, headers: &HeaderMap) -> ApiResult<Value> {
    let s2 = s.clone();
    let at = crate::auth::host(headers).map(str::to_string);
    let (apps, placed, core) = blocking(move || {
        let apps = mos_apps(&s2);
        let counts = objects_by_app(&apps);
        let channels = channels_by_app(&apps);
        let cfg = s2.config.load();
        let apps = apps
            .iter()
            .zip(counts)
            .zip(channels)
            .map(|(((a, on), objs), channels)| {
                let m = a.manifest.mos.as_ref();
                let mode = s2.mos.mode(&a.manifest.id);
                let dev = s2.mos.app(&a.manifest.id);
                let set = dev.settings();
                let key = plugin_key(&s2, a, *on);
                let url = plugin_url(&cfg, a, at.as_deref(), (mode == Mode::Dedicated).then_some(set.mos_id.as_str()), key.as_deref());
                json!({"id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon, "kind": m.map(|m| m.kind.clone()), "running": on,
                    "objects": objs.map(|o| o.len()), "channels": channels, "plugin": m.and_then(|m| m.plugin.clone()), "url": url,
                    "mode": mode, "settings": set, "status": dev_status(&s2, &dev)})
            })
            .collect::<Vec<_>>();
        // Les plugins en marche qui décrivent des réglages : certaines sections se montrent ici.
        let running = s2.supervisor.running();
        let placed: Vec<String> = s2
            .apps
            .list()
            .into_iter()
            .filter(|a| a.active && a.manifest.settings.is_some() && (a.manifest.run.is_none() || running.contains(&a.manifest.id)))
            .map(|a| a.manifest.id)
            .collect();
        (apps, placed, dev_status(&s2, &s2.mos))
    })
    .await?;
    let ros: Vec<Value> = s
        .mos
        .running_orders()
        .iter()
        .map(|r| json!({"id": r.id, "slug": r.slug, "room": r.room, "stories": r.stories.len(), "items": r.items(), "updated": r.updated}))
        .collect();
    // Les rédactions des serveurs reliés.
    let sources: Vec<Value> = s
        .mos
        .peers()
        .into_iter()
        .filter(|p| p.mos.newsroom.is_some())
        .map(|p| json!({"id": format!("cluster:{}", p.id), "name": p.name, "host": p.host}))
        .collect();
    Ok(json!({
        "settings": s.mos.settings(),
        "status": core,
        "newsroom": s.mos.announced().is_some(),
        "sources": sources,
        "runningOrders": ros,
        "apps": apps,
        "settingsOf": placed,
    }))
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(view(&s, &headers).await?))
}

/// Un plugin dans les réglages : son mode, et les réglages de son appareil dédié.
#[derive(Deserialize)]
struct AppBody {
    mode: Mode,
    settings: Option<MosSettings>,
}

#[derive(Deserialize)]
struct WriteBody {
    settings: MosSettings,
    #[serde(default)]
    apps: BTreeMap<String, AppBody>,
}

/// Des appareils qui écoutent ensemble : aucun port en commun.
fn ports_clash(devs: &[(String, [u16; 3])]) -> Result<(), String> {
    for (i, (a, pa)) in devs.iter().enumerate() {
        for (b, pb) in &devs[i + 1..] {
            if let Some(p) = pa.iter().find(|p| pb.contains(p)) {
                return Err(format!("port {p} is used by the MOS devices of {a} and {b}"));
            }
        }
    }
    Ok(())
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap, Json(b): Json<WriteBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    blocking(move || -> Result<(), String> {
        let mut core = b.settings;
        core.check()?;
        let mut modes = BTreeMap::new();
        let mut sets = Vec::new();
        let mut devs = Vec::new();
        let mut shared = false;
        for (a, _) in mos_apps(&s2) {
            let id = a.manifest.id.clone();
            let mode = b.apps.get(&id).map_or_else(|| s2.mos.mode(&id), |x| x.mode);
            let mut set = b.apps.get(&id).and_then(|x| x.settings.clone()).unwrap_or_else(|| s2.mos.app(&id).settings());
            if mode == Mode::Dedicated {
                set.check().map_err(|e| format!("{}: {e}", a.manifest.name))?;
                devs.push((a.manifest.name.clone(), set.ports()));
            }
            shared |= mode == Mode::Shared;
            if let Some(x) = b.apps.get(&id) {
                modes.insert(id.clone(), x.mode);
                if x.settings.is_some() {
                    sets.push((id, set));
                }
            }
        }
        if shared {
            devs.insert(0, ("Strata Core".into(), core.ports()));
        }
        ports_clash(&devs)?;
        s2.mos.set_settings(core)?;
        for (id, set) in sets {
            s2.mos.app(&id).set_settings(set)?;
        }
        s2.mos.set_modes(&modes)
    })
    .await?
    .map_err(bad)?;
    apply(&s).await;
    tracing::info!("réglages MOS changés par {}", me.username);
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

/// Les conducteurs, pour les plugins. Avec `rev` égal au numéro actuel : attend un changement
/// (25 s au plus), sinon `{"rev", "unchanged": true}`.
async fn running_orders(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Query(q): Query<RosQ>,
) -> ApiResult<Json<Value>> {
    app_or_admin(peer, &headers, user.is_some_and(|u| u.admin))?;
    // Le plugin qui demande : son appareil dédié en plus.
    let own = crate::sources::app_of(&headers)
        .filter(|a| s.mos.apps.lock().unwrap_or_else(|e| e.into_inner()).contains_key(a) || app_has_mos(&s, a))
        .map(|a| s.mos.app(&a));
    if let Some(rev) = q.rev {
        let max = q.wait.map_or(LONG_POLL, |w| Duration::from_secs(w).min(LONG_POLL));
        if !wait_any(&s.mos, own.as_deref(), rev, max).await {
            return Ok(Json(json!({"rev": rev, "unchanged": true})));
        }
    }
    Ok(Json(for_app(&s.mos, own.as_deref())))
}

fn app_has_mos(s: &AppState, app: &str) -> bool {
    s.apps.list().into_iter().any(|a| a.manifest.id == app && a.manifest.mos.is_some())
}

/// Le numéro vu par un plugin : celui du Core plus celui de son appareil.
fn rev_of(core: &Mos, own: Option<&Mos>) -> u64 {
    core.rev() + own.map_or(0, |o| o.rev())
}

/// Attend un changement du Core ou de l'appareil du plugin.
async fn wait_any(core: &Mos, own: Option<&Mos>, rev: u64, max: Duration) -> bool {
    let mut a = core.rev.subscribe();
    let mut b = own.map(|o| o.rev.subscribe());
    let now = |a: &mut watch::Receiver<u64>, b: &mut Option<watch::Receiver<u64>>| *a.borrow_and_update() + b.as_mut().map_or(0, |b| *b.borrow_and_update());
    if now(&mut a, &mut b) != rev {
        return true;
    }
    let wait = async {
        loop {
            match b.as_mut() {
                Some(rb) => tokio::select! { r = a.changed() => r.ok()?, r = rb.changed() => r.ok()? },
                None => a.changed().await.ok()?,
            }
            if now(&mut a, &mut b) != rev {
                return Some(());
            }
        }
    };
    matches!(tokio::time::timeout(max, wait).await, Ok(Some(())))
}

/// Les conducteurs pour un plugin, selon son mode : partagé, ceux du Core ; dédié, ceux de son
/// appareil (`@<plugin>/<roID>`, ses éléments donnés au MOS ID du Core, celui que le plugin
/// cherche) ; désactivé, aucun. Sans plugin (un admin) : ceux du Core.
fn for_app(core: &Mos, own: Option<&Mos>) -> Value {
    let set = core.settings();
    let app = own.and_then(|o| o.scope.clone());
    let mode = app.as_deref().map_or(Mode::Shared, |a| core.mode(a));
    let rev = rev_of(core, own);
    let (ros, enabled) = match (mode, own, app) {
        (Mode::Shared, _, _) => (core.running_orders(), set.enabled),
        (Mode::Dedicated, Some(o), Some(app)) => {
            let oset = o.settings();
            let mut ros = o.running_orders();
            for ro in &mut ros {
                ro.id = format!("@{app}/{}", ro.id);
                for st in &mut ro.stories {
                    for i in st.items.iter_mut().filter(|i| i.mos_id == oset.mos_id) {
                        i.mos_id = set.mos_id.clone();
                    }
                }
            }
            (ros, oset.enabled)
        }
        _ => (Vec::new(), false),
    };
    json!({"rev": rev, "enabled": enabled, "mosId": set.mos_id, "runningOrders": ros})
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
    // Un conducteur de l'appareil propre d'une appli : `@<appli>/<roID>`.
    let (dev, ro_id) = match b.ro_id.strip_prefix('@').and_then(|r| r.split_once('/')) {
        Some((app, ro)) if s.mos.apps.lock().unwrap_or_else(|e| e.into_inner()).contains_key(app) => (s.mos.app(app), ro.to_string()),
        _ => (s.mos.clone(), b.ro_id.clone()),
    };
    // L'objet et la voie de l'élément s'ils ne sont pas donnés.
    let (mut obj, mut channel) = (b.obj_id, b.channel);
    if obj.is_empty() || channel.is_empty() {
        let ros = dev.ros.lock().unwrap_or_else(|e| e.into_inner());
        let found = ros.get(&ro_id).and_then(|ro| ro.stories.iter().find(|st| st.id == b.story_id)).and_then(|st| st.items.iter().find(|i| i.id == b.item_id));
        if let Some(i) = found {
            if obj.is_empty() {
                obj = i.obj_id.clone();
            }
            if channel.is_empty() {
                channel = i.channel.clone();
            }
        }
    }
    // Gardé jusqu'à ce que la rédaction l'ait reçu ; le même état, déjà reçu, n'est pas redit.
    let queued = dev.put_stat((ro_id, b.story_id, b.item_id), obj, channel, status);
    Ok((StatusCode::ACCEPTED, Json(json!({"queued": queued}))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnnounceBody {
    #[serde(default)]
    ncs_id: String,
    upper_port: u16,
}

/// Une rédaction de ce serveur (Strata Newsroom) dit où elle écoute : l'état des éléments lui
/// est envoyé si les réglages ne nomment pas une autre rédaction. À redire toutes les 30 s.
async fn announce(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(b): Json<AnnounceBody>,
) -> ApiResult<Json<Value>> {
    if !guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let ncs_id = b.ncs_id.trim().to_string();
    if b.upper_port == 0 || ncs_id.len() > 128 || !ncs_id.chars().all(|c| c.is_ascii_graphic()) {
        return Err(bad("ncsId (letters, digits and signs) and upperPort (1 to 65535) are needed"));
    }
    Ok(Json(json!({"reporting": s.mos.announce(ncs_id, b.upper_port)})))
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
    fn mos_air_position_and_announced_newsroom() {
        let d = dir();
        let mos = Mos::new(&d);
        let none = Vec::new;
        handle(&mos, &msg(&proto::tests_ro()), &none).unwrap();
        // roCtrl EXECUTE : le sujet à l'antenne ; un sujet inconnu est refusé.
        let ctrl =
            |story: &str, cmd: &str| msg(&format!("<roCtrl><roID>RO-1</roID><storyID>{story}</storyID><itemID></itemID><command>{cmd}</command></roCtrl>"));
        assert!(handle(&mos, &ctrl("S1", "EXECUTE"), &none).unwrap().contains("<roStatus>OK</roStatus>"));
        assert_eq!(mos.running_orders()[0].air, "S1");
        assert!(!handle(&mos, &ctrl("nope", "EXECUTE"), &none).unwrap().contains("<roStatus>OK</roStatus>"));
        handle(&mos, &msg("<roReadyToAir><roID>RO-1</roID><roAir>READY</roAir></roReadyToAir>"), &none).unwrap();
        assert!(mos.running_orders()[0].ready);
        // Un conducteur renvoyé garde sa position.
        handle(&mos, &msg(&proto::tests_ro().replace("roCreate", "roReplace")), &none).unwrap();
        let ro = &mos.running_orders()[0];
        assert!(ro.air == "S1" && ro.ready);
        handle(&mos, &ctrl("S1", "STOP"), &none).unwrap();
        assert_eq!(mos.running_orders()[0].air, "");
        // Sans rédaction dans les réglages : celle qui s'annonce reçoit l'état, tout lui est redit.
        assert!(mos.report_target().is_none());
        assert!(mos.put_stat(("RO-1".into(), "S1".into(), "1".into()), "x".into(), "CG1".into(), "READY".into()));
        mos.stat_sent(&("RO-1".into(), "S1".into(), "1".into()), 1);
        assert_eq!(mos.next_stat().1, 0);
        assert!(mos.announce("strata.newsroom".into(), 10641));
        assert_eq!(mos.report_target(), Some(("127.0.0.1".into(), 10641, "strata.newsroom".into())));
        assert_eq!(mos.next_stat().1, 1, "replayed to the newsroom that arrives");
        // L'état d'un élément retiré du conducteur est oublié.
        handle(&mos, &msg("<roDelete><roID>RO-1</roID></roDelete>"), &none).unwrap();
        assert_eq!(mos.next_stat().1, 0);
        let _ = std::fs::remove_dir_all(d);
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
        // La régie du conducteur et ses canaux.
        let room = r#"<mosExternalMetadata><mosScope>PLAYLIST</mosScope><mosSchema>urn:strata:room</mosSchema><mosPayload><room name="Régie A"><channel connector="graphics" id="pgm-a"/><channel connector="restream" id="p1"/><channel connector="restream" id="p2"/></room></mosPayload></mosExternalMetadata>"#;
        let r = handle(&mos, &msg(&format!("<roMetadataReplace><roID>RO-1</roID><roSlug>Late news</roSlug>{room}</roMetadataReplace>")), &none).unwrap();
        assert!(r.contains("<roStatus>OK</roStatus>"));
        let ro = &mos.running_orders()[0];
        assert_eq!((ro.room.as_str(), ro.channels["graphics"].as_slice(), ro.channels["restream"].len()), ("Régie A", &["pgm-a".to_string()][..], 2));
        handle(&mos, &msg("<roMetadataReplace><roID>RO-1</roID><roSlug>Late news</roSlug></roMetadataReplace>"), &none).unwrap();
        assert!(mos.running_orders()[0].room.is_empty() && mos.running_orders()[0].channels.is_empty());
        let r = handle(&mos, &msg("<roMetadataReplace><roID>nope</roID></roMetadataReplace>"), &none).unwrap();
        assert!(r.contains("unknown running order nope"));
        // roReq : le conducteur, ses éléments tels que reçus.
        let r = handle(&mos, &msg("<roReq><roID>RO-1</roID></roReq>"), &none).unwrap();
        assert!(r.contains("<roList><roID>RO-1</roID><roSlug>Late news</roSlug>") && r.contains("<itemSlug>LT Ada</itemSlug>"), "{r}");
        assert!(roxmltree::Document::parse(&r).is_ok());
        assert!(handle(&mos, &msg("<roReqAll/>"), &none).unwrap().contains("<ro><roID>RO-1</roID>"));
        // Repris après un redémarrage.
        let again = Mos::new(&d);
        assert_eq!(again.rev(), rev0 + 5);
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
        assert_eq!(*mos.last_ncs.lock().unwrap_or_else(|e| e.into_inner()), "SAGA");
        assert_eq!(handle(&mos, &msg("<roDelete><roID>RO-1</roID></roDelete>"), &none).map(|r| r.contains("OK")), Some(true));
        assert!(Mos::new(&d).running_orders().is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn mos_a_place_is_asked_to_an_app() {
        let mos = Mos::new(&dir());
        let none = || Vec::new();
        let asked = std::sync::Mutex::new(Vec::new());
        let ask = |a: objects::Ask| {
            asked.lock().unwrap_or_else(|e| e.into_inner()).push(a.clone());
            if a.op == "delete" {
                return Ok(AppObject::default());
            }
            Ok(AppObject { obj_id: "livecut:p1".into(), ..AppObject::default() })
        };
        let create = msg("<mosObjCreate><objSlug>GREVE SNCF sujet</objSlug><objGroup>JT 20H</objGroup><objType>VIDEO</objType><objTB>25</objTB><objDur>2625</objDur><createdBy>Damien</createdBy><description>1:45</description><mosExternalMetadata><mosScope>OBJECT</mosScope><mosSchema>urn:strata:connector</mosSchema><mosPayload><connector id=\"livecut\"/></mosPayload></mosExternalMetadata></mosObjCreate>");
        let r = handle_with(&mos, &create, &none, &ask).unwrap();
        assert!(r.contains("<objID>livecut:p1</objID>") && r.contains("<status>ACK</status>"), "{r}");
        let del = msg("<mosReqObjAction operation=\"DELETE\" objID=\"livecut:p1\"></mosReqObjAction>");
        assert!(handle_with(&mos, &del, &none, &ask).unwrap().contains("<objID>livecut:p1</objID><objRev>1</objRev><status>ACK</status>"));
        let a = asked.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            (a[0].op.as_str(), a[0].connector.as_str(), a[0].obj_slug.as_str(), a[0].obj_dur, a[0].created_by.as_str()),
            ("new", "livecut", "GREVE SNCF sujet", 2625, "Damien")
        );
        assert_eq!((a[1].op.as_str(), a[1].obj_id.as_str()), ("delete", "livecut:p1"));
        // Sans appli : refusé.
        assert!(handle(&mos, &create, &none).unwrap().contains("<status>NACK</status>"));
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

    #[test]
    fn mos_modes_follow_a_plugin() {
        let d = dir();
        let core = Mos::new(&d);
        core.set_enabled(true);
        let own = core.app("graphics");
        own.set_settings(MosSettings { mos_id: "gfx.other".into(), ..own.settings() }).unwrap();
        own.set_enabled(true);
        handle(&own, &msg(&proto::tests_ro()).replace("strata.mos", "gfx.other"), &Vec::new).unwrap();
        handle(&core, &msg(&proto::tests_ro()), &Vec::new).unwrap();
        // Partagé (sans réglage) : les conducteurs du Core.
        assert_eq!(core.mode("graphics"), Mode::Shared);
        let v = for_app(&core, Some(&own));
        assert_eq!(v["runningOrders"].as_array().unwrap().len(), 1);
        assert_eq!(v["runningOrders"][0]["id"], "RO-1");
        assert!(v["enabled"].as_bool().unwrap());
        // Dédié : ceux de son appareil, sous le MOS ID du Core.
        let rev = for_app(&core, Some(&own))["rev"].as_u64().unwrap();
        core.set_modes(&BTreeMap::from([("graphics".to_string(), Mode::Dedicated)])).unwrap();
        let v = for_app(&core, Some(&own));
        assert!(v["rev"].as_u64().unwrap() > rev, "a plugin waiting is woken");
        let ros = v["runningOrders"].as_array().unwrap();
        assert_eq!((ros.len(), ros[0]["id"].as_str()), (1, Some("@graphics/RO-1")));
        assert_eq!(ros[0]["stories"][0]["items"][0]["mosId"], "strata.mos");
        // Désactivé : rien.
        core.set_modes(&BTreeMap::from([("graphics".to_string(), Mode::Off)])).unwrap();
        let v = for_app(&core, Some(&own));
        assert!(v["runningOrders"].as_array().unwrap().is_empty() && !v["enabled"].as_bool().unwrap());
        // Sans plugin (un admin) : ceux du Core ; gardé après un redémarrage.
        assert_eq!(for_app(&core, None)["runningOrders"].as_array().unwrap().len(), 1);
        assert_eq!(Mos::new(&d).mode("graphics"), Mode::Off);
        assert_eq!(Mos::new(&d).mode("restream"), Mode::Shared);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn mos_modes_taken_from_the_old_settings() {
        let w = |d: &Path, p: &str, v: Value| {
            let f = d.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, v.to_string()).unwrap();
        };
        // Un serveur neuf : partagé.
        let d = dir();
        assert_eq!(Mos::new(&d).mode("graphics"), Mode::Shared);
        assert!(d.join("mos/modes.json").exists());
        let _ = std::fs::remove_dir_all(d);
        // Le Core allumé : dans son MOS → partagé ; sorti, son appareil allumé → dédié ; sinon coupé.
        let d = dir();
        w(&d, "mos.json", json!({"enabled": true, "mosId": "strata.mos", "lowerPort": 10540, "upperPort": 10541, "ncsHost": "saga.local"}));
        w(&d, "mos/apps.json", json!({"livecut": false, "air": false}));
        w(&d, "mos/apps/livecut/mos.json", json!({"enabled": true, "mosId": "strata.livecut", "lowerPort": 10640, "upperPort": 10641}));
        w(&d, "mos/apps/air/mos.json", json!({"enabled": false}));
        let m = Mos::new(&d);
        assert_eq!((m.mode("graphics"), m.mode("livecut"), m.mode("air")), (Mode::Shared, Mode::Dedicated, Mode::Off));
        // Les réglages d'avant : le port de requête suit le port haut ; une rédaction nommée est externe.
        let set = m.settings();
        assert_eq!((set.query_port, set.source.as_str(), set.ncs_host.as_str()), (10542, "external", "saga.local"));
        assert_eq!(m.app("livecut").settings().query_port, 10642);
        assert_eq!(m.app("livecut").settings().source, "local");
        // Gardés : les anciens fichiers ne comptent plus.
        w(&d, "mos/apps.json", json!({}));
        assert_eq!(Mos::new(&d).mode("livecut"), Mode::Dedicated);
        let _ = std::fs::remove_dir_all(d);
        // Le Core coupé : rien n'était servi, sauf un appareil propre allumé.
        let d = dir();
        w(&d, "mos.json", json!({"enabled": false}));
        w(&d, "mos/apps/restream/mos.json", json!({"enabled": true}));
        let m = Mos::new(&d);
        assert_eq!((m.mode("graphics"), m.mode("restream")), (Mode::Off, Mode::Dedicated));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn mos_newsroom_by_source() {
        let d = dir();
        let core = Mos::new(&d);
        // Externe : celle des réglages, seules ses connexions.
        core.set_settings(MosSettings { source: "external".into(), ncs_host: "10.0.4.20".into(), ncs_id: "SAGA".into(), ..core.settings() }).unwrap();
        assert_eq!(core.report_target(), Some(("10.0.4.20".into(), 10541, "SAGA".into())));
        assert_eq!(core.allowed_host().as_deref(), Some("10.0.4.20"));
        assert!(core.set_settings(MosSettings { ncs_host: String::new(), ..core.settings() }).is_err(), "an address is needed");
        // Ce serveur : la Newsroom annoncée ; de partout, comme avant.
        core.set_settings(MosSettings { source: "local".into(), ncs_id: String::new(), ..core.settings() }).unwrap();
        assert!(core.report_target().is_none());
        assert!(core.announce("strata.newsroom".into(), 10551));
        assert_eq!(core.report_target(), Some(("127.0.0.1".into(), 10551, "strata.newsroom".into())));
        assert_eq!(core.allowed_host().as_deref(), Some(""), "the newsroom of this server");
        // Un serveur relié : sa Newsroom telle que le cluster la dit (l'annonce d'ici ne compte plus).
        core.set_settings(MosSettings { source: "cluster:ab12".into(), ..core.settings() }).unwrap();
        assert!(!core.announce("strata.newsroom".into(), 10551));
        assert!(core.report_target().is_none());
        assert_eq!(core.allowed_host().as_deref(), Some(""), "nobody but this machine until it is known");
        let peer = |nr: Option<PeerNewsroom>| Peer {
            id: "ab12".into(),
            name: "srv-redac".into(),
            host: "srv-redac.regie.fr".into(),
            mos: PeerMos { newsroom: nr, devices: Vec::new() },
        };
        core.set_peers(vec![peer(Some(PeerNewsroom { ncs_id: "nr2".into(), port: 10561 }))]);
        assert_eq!(core.report_target(), Some(("srv-redac.regie.fr".into(), 10561, "nr2".into())));
        assert_eq!(core.allowed_host().as_deref(), Some("srv-redac.regie.fr"));
        // Un appareil dédié voit les mêmes serveurs.
        let own = core.app("graphics");
        own.set_settings(MosSettings { source: "cluster:ab12".into(), ..own.settings() }).unwrap();
        assert_eq!(own.report_target().map(|t| t.1), Some(10561));
        // Sa Newsroom arrêtée : plus rien à envoyer.
        core.set_peers(vec![peer(None)]);
        assert!(core.report_target().is_none());
        let mut bad = MosSettings { source: "cluster:".into(), ..Default::default() };
        assert!(bad.check().is_err());
        let mut bad = MosSettings { source: "cluster:a/b".into(), ..Default::default() };
        assert!(bad.check().is_err());
        let mut odd = MosSettings { source: "whatever".into(), ..Default::default() };
        assert!(odd.check().is_ok() && odd.source == "local");
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn mos_connections_by_source() {
        let lan: std::net::IpAddr = "10.0.4.20".parse().unwrap();
        let other: std::net::IpAddr = "10.0.4.21".parse().unwrap();
        assert!(from_ncs(None, other).await);
        assert!(from_ncs(Some("10.0.4.20"), lan).await);
        assert!(!from_ncs(Some("10.0.4.20"), other).await);
        assert!(!from_ncs(Some(""), lan).await);
        assert!(from_ncs(Some(""), "127.0.0.1".parse().unwrap()).await);
    }

    #[test]
    fn mos_profiles_and_queries() {
        let mos = Mos::new(&dir());
        let r = handle(&mos, &msg("<reqMachInfo/>"), &Vec::new).unwrap();
        for (n, on) in [(0, "YES"), (1, "YES"), (2, "YES"), (3, "YES"), (4, "YES"), (5, "YES"), (6, "NO"), (7, "NO")] {
            assert!(r.contains(&format!("<mosProfile number=\"{n}\">{on}</mosProfile>")), "profile {n}: {r}");
        }
        let objs = || {
            (0..30)
                .map(|i| AppObject {
                    obj_id: format!("graphics:p/t{i}"),
                    obj_slug: format!("{} {i}", if i % 2 == 0 { "Lower third" } else { "Full" }),
                    ..Default::default()
                })
                .collect::<Vec<_>>()
        };
        let q = |search: &str, start: &str, end: &str| {
            msg(&format!("<mosReqObjList username=\"jo\"><queryID>Q1</queryID><listReturnStart>{start}</listReturnStart><listReturnEnd>{end}</listReturnEnd><generalSearch>{search}</generalSearch><mosSchema>{}</mosSchema></mosReqObjList>", objects::SEARCH_SCHEMA))
        };
        let r = handle(&mos, &q("lower THIRD", "1", "10"), &objs).unwrap();
        let doc = roxmltree::Document::parse(&r).unwrap();
        let list = doc.descendants().find(|n| n.has_tag_name("mosObjList")).expect("mosObjList");
        assert_eq!(list.attribute("username"), Some("jo"));
        assert_eq!(
            (text(list, "queryID"), text(list, "listReturnStart"), text(list, "listReturnEnd"), text(list, "listReturnTotal")),
            ("Q1".into(), "1".into(), "10".into(), "15".into())
        );
        assert_eq!(list.descendants().filter(|n| n.has_tag_name("mosObj")).count(), 10);
        let r = handle(&mos, &q("lower", "11", ""), &objs).unwrap();
        assert!(r.contains("<listReturnStart>11</listReturnStart><listReturnEnd>15</listReturnEnd>"), "{r}");
        let r = handle(&mos, &q("nothing", "", ""), &objs).unwrap();
        assert!(r.contains("<listReturnTotal>0</listReturnTotal>") && r.contains("<listReturnStatus>"), "{r}");
        let r = handle(&mos, &msg("<mosReqSearchableSchema username=\"jo\"/>"), &objs).unwrap();
        assert!(r.contains(&format!("<mosListSearchableSchema username=\"jo\"><mosSchema>{}</mosSchema>", objects::SEARCH_SCHEMA)), "{r}");
    }

    #[test]
    fn mos_ports_of_devices_that_listen_together() {
        let a = MosSettings::default();
        let b = MosSettings { lower_port: 10640, upper_port: 10641, query_port: 10542, ..Default::default() };
        assert!(ports_clash(&[("Strata Core".into(), a.ports()), ("Graphics".into(), b.ports())]).unwrap_err().contains("10542"));
        let b = MosSettings { query_port: 10642, ..b };
        assert!(ports_clash(&[("Strata Core".into(), a.ports()), ("Graphics".into(), b.ports())]).is_ok());
        let mut same = MosSettings { query_port: 10541, ..Default::default() };
        assert!(same.check().is_err());
    }

    #[tokio::test]
    async fn mos_id_given_twice_to_one_newsroom() {
        let d = dir();
        let s = AppState::new(d.clone());
        s.mos.set_enabled(true);
        assert!(mos_id_taken(&s, None, &s.mos.settings()).is_none());
        // Un serveur relié suit la Newsroom d'ici avec le même MOS ID.
        let dev = PeerDevice { name: "Strata Core".into(), mos_id: "strata.mos".into(), source: format!("cluster:{}", s.cluster.id), ..Default::default() };
        s.mos.set_peers(vec![Peer {
            id: "ab12".into(),
            name: "srv2".into(),
            host: "srv2".into(),
            mos: PeerMos { newsroom: None, devices: vec![dev.clone()] },
        }]);
        assert_eq!(mos_id_taken(&s, None, &s.mos.settings()).as_deref(), Some("Strata Core · srv2"));
        // Une autre rédaction : rien à redire.
        let elsewhere = PeerDevice { source: "local".into(), ..dev };
        s.mos.set_peers(vec![Peer { id: "ab12".into(), name: "srv2".into(), host: "srv2".into(), mos: PeerMos { newsroom: None, devices: vec![elsewhere] } }]);
        assert!(mos_id_taken(&s, None, &s.mos.settings()).is_none());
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
        let (got_tx, mut got) = tokio::sync::mpsc::unbounded_channel::<String>();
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
        let (lower, upper, query) = (free(), free(), free());
        s.mos
            .set_settings(MosSettings {
                lower_port: lower,
                upper_port: upper,
                query_port: query,
                source: "external".into(),
                ncs_host: "127.0.0.1".into(),
                ncs_port,
                ..Default::default()
            })
            .unwrap();
        s.mos.set_enabled(true);
        apply_dev(&s, &s.mos, true).await;
        assert!(s.mos.status().listening, "{:?}", s.mos.status().error);
        // Le port de requête : une recherche (sans plugin, aucun objet).
        let mut c = TcpStream::connect(("127.0.0.1", query)).await.unwrap();
        c.write_all(&proto::encode(&msg("<mosReqObjList><queryID>Q</queryID><generalSearch>x</generalSearch></mosReqObjList>"), Encoding::Utf8)).await.unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let reply = loop {
            let n = tokio::time::timeout(Duration::from_secs(5), c.read(&mut tmp)).await.unwrap().unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&tmp[..n]);
            if let Some(m) = proto::take_messages(&mut buf, Encoding::Utf8).pop() {
                break m;
            }
        };
        assert!(reply.contains("<mosObjList") && reply.contains("<queryID>Q</queryID>"), "{reply}");
        drop(c);
        for _ in 0..100 {
            if s.mos.status().connections == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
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
        let key = || ("RO-1".to_string(), "S1".to_string(), "1".to_string());
        assert!(s.mos.put_stat(key(), "x".into(), "CG1".into(), "PLAY".into()));
        let sent = tokio::time::timeout(Duration::from_secs(5), got.recv()).await.unwrap().unwrap();
        assert!(sent.contains("<ncsID>SAGA</ncsID>") && sent.contains("<status>PLAY</status>"), "{sent}");
        for _ in 0..50 {
            if s.mos.status().report.sent == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(s.mos.status().report.last_status.as_deref(), Some("PLAY"));
        // Le même état, déjà reçu, n'est pas redit ; la rédaction qui recrée son conducteur le
        // reçoit de nouveau.
        assert!(!s.mos.put_stat(key(), "x".into(), "CG1".into(), "PLAY".into()));
        let s2 = s.clone();
        tokio::task::spawn_blocking(move || handle(&s2.mos, &msg(&proto::tests_ro()), &Vec::new)).await.unwrap();
        let again = tokio::time::timeout(Duration::from_secs(5), got.recv()).await.unwrap().unwrap();
        assert!(again.contains("<status>PLAY</status>"), "{again}");
        // Coupé à chaud : plus d'écoute, plus de connexion.
        s.mos.set_enabled(false);
        apply_dev(&s, &s.mos, true).await;
        assert!(!s.mos.status().listening);
        assert_eq!(s.mos.status().connections, 0);
        assert!(TcpStream::connect(("127.0.0.1", upper)).await.is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
