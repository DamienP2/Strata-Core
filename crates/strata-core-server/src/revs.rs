//! Le temps réel de l'interface : un numéro de révision par domaine (utilisateurs, matériel,
//! alertes…), augmenté à chaque écriture. `/api/health` les donne tous (le battement de 5 s) et
//! `/api/events` (SSE) pousse chaque changement aussitôt : les pages ouvertes relisent ce qui a
//! changé, sans recharger.
//!
//! Les écritures de l'API sont comptées ici d'un seul endroit (`track`, d'après l'adresse) ; ce qui
//! change autrement (NMOS qui écrit `hardware.json`, les accès) appelle `bump` lui-même.
//!
//! Une lecture d'un domaine porte sa révision (`X-Strata-Rev`) ; une écriture qui la renvoie est
//! refusée (409) si le domaine a changé entre-temps : rien n'est écrasé en silence.
//!
//! Le redémarrage nécessaire (`restart`) : le Core, ou des applis, à relancer pour prendre un
//! réglage ; gardé ici jusqu'au redémarrage, donné par `/api/health`.
use axum::{
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::get,
    Router,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::broadcast;

use crate::{auth::CurrentUser, state::Shared};

/// L'en-tête de la révision : sur une lecture, celle du domaine ; sur une écriture, celle lue.
pub const HEADER: &str = "x-strata-rev";

/// Les domaines suivis (la liste est donnée en entier par `/api/health`).
pub const DOMAINS: &[&str] = &[
    "access",
    "ai",
    "actions",
    "alerts",
    "apps",
    "backups",
    "changes",
    "control",
    "directory",
    "disks",
    "features",
    "gates",
    "groups",
    "hardware",
    "journal",
    "mos",
    "outputs",
    "patterns",
    "presence",
    "profiles",
    "restart",
    "rooms",
    "studios",
    "server",
    "servers",
    "snmp",
    "sources",
    "storage",
    "streams",
    "tests",
    "updates",
    "users",
];

pub struct Revs {
    /// Le point de départ : l'heure du démarrage (ms), pour qu'un Core relancé ne redonne pas les
    /// mêmes numéros.
    base: u64,
    map: Mutex<BTreeMap<String, u64>>,
    tx: broadcast::Sender<(String, u64)>,
    /// Une écriture conditionnelle (`X-Strata-Rev`) à la fois par domaine : vérifier puis écrire.
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Ce qu'un fichier écrit hors de l'API avait la dernière fois (domaine → sa révision).
    files: Mutex<HashMap<String, String>>,
    /// Les raisons de relancer le Core (« st2110 »), les applis à relancer.
    restart: Mutex<(BTreeSet<String>, BTreeSet<String>)>,
    closed: tokio::sync::watch::Sender<bool>,
}

impl Default for Revs {
    fn default() -> Self {
        let base = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(1);
        Revs {
            base,
            map: Mutex::new(BTreeMap::new()),
            tx: broadcast::channel(256).0,
            locks: Mutex::new(HashMap::new()),
            files: Mutex::new(HashMap::new()),
            restart: Mutex::new(Default::default()),
            closed: tokio::sync::watch::channel(false).0,
        }
    }
}

impl Revs {
    /// La révision d'un domaine.
    pub fn get(&self, domain: &str) -> u64 {
        self.base + self.map.lock().unwrap_or_else(|e| e.into_inner()).get(domain).copied().unwrap_or(0)
    }

    /// Toutes les révisions.
    pub fn all(&self) -> BTreeMap<String, u64> {
        let map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        DOMAINS.iter().map(|d| (d.to_string(), self.base + map.get(*d).copied().unwrap_or(0))).collect()
    }

    /// Le domaine a changé : sa révision augmente, les pages ouvertes le savent aussitôt.
    pub fn bump(&self, domain: &str) -> u64 {
        let n = {
            let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
            let n = map.entry(domain.to_string()).or_insert(0);
            *n += 1;
            self.base + *n
        };
        let _ = self.tx.send((domain.to_string(), n));
        n
    }

    /// Un fichier écrit aussi hors de l'API (NMOS) : le domaine change si sa révision a changé.
    pub fn file(&self, domain: &str, revision: String) {
        let changed = {
            let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
            match files.get(domain) {
                Some(r) if *r == revision => false,
                Some(_) => {
                    files.insert(domain.into(), revision);
                    true
                }
                None => {
                    files.insert(domain.into(), revision);
                    false
                }
            }
        };
        if changed {
            self.bump(domain);
        }
    }

    /// La révision du fichier déjà comptée (l'écriture vient de l'API, déjà comptée).
    pub fn file_seen(&self, domain: &str, revision: String) {
        self.files.lock().unwrap_or_else(|e| e.into_inner()).insert(domain.into(), revision);
    }

    fn lock(&self, domain: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks.lock().unwrap_or_else(|e| e.into_inner()).entry(domain.into()).or_default().clone()
    }

    /// Un réglage ne sera pris qu'en relançant le Core (`why` : ce qui le demande).
    pub fn need_core_restart(&self, why: &str, needed: bool) {
        let changed = {
            let mut r = self.restart.lock().unwrap_or_else(|e| e.into_inner());
            if needed {
                r.0.insert(why.into())
            } else {
                r.0.remove(why)
            }
        };
        if changed {
            self.bump("restart");
        }
    }

    /// Ces applis ne prendront un réglage qu'en redémarrant.
    pub fn need_app_restart(&self, apps: impl IntoIterator<Item = String>) {
        let changed = {
            let mut r = self.restart.lock().unwrap_or_else(|e| e.into_inner());
            apps.into_iter().map(|a| r.1.insert(a)).filter(|n| *n).count() > 0
        };
        if changed {
            self.bump("restart");
        }
    }

    /// L'appli a redémarré (ou s'est arrêtée) : plus rien à relancer pour elle.
    pub fn app_restarted(&self, app: &str) {
        let changed = self.restart.lock().unwrap_or_else(|e| e.into_inner()).1.remove(app);
        if changed {
            self.bump("restart");
        }
    }

    /// Ce qu'il faut relancer : `"core"`, la liste des applis, ou null.
    pub fn restart(&self) -> Value {
        let r = self.restart.lock().unwrap_or_else(|e| e.into_inner());
        if !r.0.is_empty() {
            json!("core")
        } else if !r.1.is_empty() {
            json!(r.1)
        } else {
            Value::Null
        }
    }

    /// Vrai quand le Core s'arrête (pour fermer un flux poussé).
    pub fn closing(&self) -> tokio::sync::watch::Receiver<bool> {
        self.closed.subscribe()
    }

    /// Le Core s'arrête : les flux `/api/events` se ferment (sinon l'arrêt les attendrait).
    pub fn close(&self) {
        let _ = self.closed.send(true);
    }
}

/// Le domaine d'une adresse de l'API (None : aucun).
pub fn domain_of(path: &str) -> Option<&'static str> {
    MAP.iter().find(|(p, _)| path == *p || path.strip_prefix(p).is_some_and(|r| r.starts_with('/'))).map(|(_, d)| *d)
}

/// Le début de l'adresse → son domaine (le premier qui va).
const MAP: &[(&str, &str)] = &[
    ("/api/me/changes", "changes"),
    ("/api/users", "users"),
    ("/api/auth/setup", "users"),
    ("/api/groups", "groups"),
    ("/api/sso", "directory"),
    ("/api/stations", "rooms"),
    ("/api/station", "rooms"),
    ("/api/studios", "studios"),
    ("/api/gates", "gates"),
    ("/api/cluster/rooms", "rooms"),
    ("/api/cluster", "servers"),
    ("/api/apps", "apps"),
    ("/api/destinations", "outputs"),
    ("/api/control", "control"),
    ("/api/hardware", "hardware"),
    ("/api/sources", "sources"),
    ("/api/features", "features"),
    ("/api/server", "server"),
    ("/api/https", "server"),
    ("/api/health/alerts", "alerts"),
    ("/api/health/snmp", "snmp"),
    ("/api/mos", "mos"),
    ("/api/profiles", "profiles"),
    ("/api/storage", "storage"),
    ("/api/backups", "backups"),
    ("/api/streams", "streams"),
    ("/api/patterns", "patterns"),
    ("/api/updates", "updates"),
    ("/api/disks", "disks"),
    ("/api/tests", "tests"),
];

/// Les écritures qui ne changent rien (essais, lectures envoyées en POST, aperçus).
pub fn changes_nothing(path: &str) -> bool {
    // Les aperçus des mires et leurs images envoyées : rien n'est changé avant l'enregistrement.
    path.starts_with("/api/patterns/draft/")
        || path == "/api/patterns/images"
        || path.ends_with(".jpg")
        || path.ends_with("/test")
        || path.ends_with("/browse")
        || path == "/api/hardware/sdp"
        || path == "/api/cluster/beat"
}

/// Compte les écritures de l'API, donne la révision avec chaque lecture, refuse une écriture
/// faite sur une révision dépassée.
pub async fn track(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let Some(domain) = domain_of(&path) else { return next.run(req).await };
    let read = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if read {
        let rev = s.revs.get(domain);
        let mut res = next.run(req).await;
        if let Ok(v) = HeaderValue::from_str(&rev.to_string()) {
            res.headers_mut().insert(HEADER, v);
        }
        return res;
    }
    if changes_nothing(&path) {
        return next.run(req).await;
    }
    let asked = req.headers().get(HEADER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    let lock = s.revs.lock(domain);
    let _one = match asked {
        Some(n) => {
            let g = lock.lock().await;
            if s.revs.get(domain) != n {
                return (StatusCode::CONFLICT, "changed elsewhere").into_response();
            }
            Some(g)
        }
        None => None,
    };
    let mut res = next.run(req).await;
    if res.status().is_success() {
        let n = s.revs.bump(domain);
        if domain == "hardware" {
            s.revs.file_seen("hardware", crate::hardware::revision(&s.data_dir));
        }
        if let Ok(v) = HeaderValue::from_str(&n.to_string()) {
            res.headers_mut().insert(HEADER, v);
        }
    }
    res
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/events", get(events))
}

#[derive(serde::Deserialize)]
struct EventsQuery {
    /// L'onglet (sa présence tient tant que le flux est ouvert, voir `presence`).
    #[serde(default)]
    tab: Option<String>,
}

/// Les changements, poussés (SSE) : d'abord toutes les révisions (`revs`), puis chaque
/// changement (`{domain, rev}`).
async fn events(State(s): State<Shared>, CurrentUser(me): CurrentUser, axum::extract::Query(q): axum::extract::Query<EventsQuery>) -> impl IntoResponse {
    let rx = s.revs.tx.subscribe();
    let first = Event::default().event("revs").data(json!({ "revs": s.revs.all(), "restart": s.revs.restart() }).to_string());
    let closed = s.revs.closed.subscribe();
    let here = q.tab.filter(|t| !t.is_empty()).map(|t| Arc::new(crate::presence::StreamGuard::open(&s, &me.id, &t)));
    let stream = futures_util::stream::unfold((Some(first), rx, closed, s.clone(), here), |(first, mut rx, mut closed, s, here)| async move {
        if let Some(e) = first {
            return Some((Ok::<_, Infallible>(e), (None, rx, closed, s, here)));
        }
        if *closed.borrow() {
            return None;
        }
        let e = tokio::select! {
            m = rx.recv() => match m {
                Ok((domain, rev)) => Event::default().data(json!({ "domain": domain, "rev": rev }).to_string()),
                // Trop de changements d'un coup : toutes les révisions à la place.
                Err(broadcast::error::RecvError::Lagged(_)) => Event::default().event("revs").data(json!({ "revs": s.revs.all(), "restart": s.revs.restart() }).to_string()),
                Err(broadcast::error::RecvError::Closed) => return None,
            },
            _ = closed.changed() => return None,
        };
        Some((Ok(e), (None, rx, closed, s, here)))
    });
    let mut res = Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response();
    // Pas de mise en tampon par un relais (nginx).
    res.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    res.headers_mut().insert("cache-control", HeaderValue::from_static("no-cache"));
    res
}

/// Ce qui s'écrit hors de l'API : `hardware.json` (NMOS, le mode des cartes) relu chaque seconde.
pub fn start(s: &Shared) {
    let s = s.clone();
    s.revs.file_seen("hardware", crate::hardware::revision(&s.data_dir));
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if s.stopping.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            s.revs.file("hardware", crate::hardware::revision(&s.data_dir));
            // Une appli à relancer qui ne tourne plus (arrêtée, désactivée) : plus rien à relancer.
            let waiting = s.revs.restart.lock().unwrap_or_else(|e| e.into_inner()).1.clone();
            if !waiting.is_empty() {
                let running = s.supervisor.running();
                for a in waiting.iter().filter(|a| !running.contains(a)) {
                    s.revs.app_restarted(a);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_address_has_its_domain() {
        assert_eq!(domain_of("/api/users"), Some("users"));
        assert_eq!(domain_of("/api/users/abc/password"), Some("users"));
        assert_eq!(domain_of("/api/usersx"), None);
        assert_eq!(domain_of("/api/cluster/rooms"), Some("rooms"));
        assert_eq!(domain_of("/api/cluster/members/x"), Some("servers"));
        assert_eq!(domain_of("/api/health/alerts/test"), Some("alerts"));
        assert_eq!(domain_of("/api/health/gauges"), None);
        assert!(changes_nothing("/api/health/alerts/test"));
        for (_, d) in MAP {
            assert!(DOMAINS.contains(d), "{d}");
        }
    }

    #[test]
    fn a_bump_raises_one_domain() {
        let r = Revs::default();
        let (u, h) = (r.get("users"), r.get("hardware"));
        assert_eq!(r.bump("users"), u + 1);
        assert_eq!(r.get("users"), u + 1);
        assert_eq!(r.get("hardware"), h);
        r.file("hardware", "a".into());
        assert_eq!(r.get("hardware"), h);
        r.file("hardware", "b".into());
        assert_eq!(r.get("hardware"), h + 1);
        r.file_seen("hardware", "c".into());
        r.file("hardware", "c".into());
        assert_eq!(r.get("hardware"), h + 1);
    }

    #[test]
    fn restart_is_kept_until_done() {
        let r = Revs::default();
        assert!(r.restart().is_null());
        r.need_app_restart(["livecut".to_string()]);
        assert_eq!(r.restart(), json!(["livecut"]));
        r.need_core_restart("st2110", true);
        assert_eq!(r.restart(), json!("core"));
        r.need_core_restart("st2110", false);
        r.app_restarted("livecut");
        assert!(r.restart().is_null());
    }
}
