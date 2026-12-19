//! L'accès aux applis par adresse IP, sans DNS : pour chaque appli active, le Core écoute aussi
//! sur son port interne + 10 000 (Probe, port 8130 → 18130) et y relaie tout vers elle, comme
//! pour son sous-domaine (session, en-têtes `X-Strata-*`, chemins publics). En HTTPS si le cockpit
//! est servi en HTTPS, en clair sinon. Arrivé au cockpit par une adresse IP (ou un nom qui n'est
//! pas celui du serveur), ses liens vers les applis prennent ce chemin (`config::app_url_at`).
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Mutex,
};
use tokio::task::JoinHandle;

use crate::state::Shared;

/// Une écoute ouverte pour une appli : son port, en HTTPS ou non.
struct Open {
    port: u16,
    secure: bool,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct AppPorts {
    open: Mutex<HashMap<String, Open>>,
    /// Ce qui n'a pas pu s'ouvrir, par appli (port déjà pris…).
    errors: Mutex<HashMap<String, String>>,
}

impl AppPorts {
    /// Le port ouvert pour une appli, ou pourquoi il ne l'est pas.
    pub fn status_of(&self, id: &str) -> (Option<u16>, Option<String>) {
        (self.open.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|o| o.port), self.errors.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned())
    }

    pub fn stop_all(&self) {
        for (_, o) in self.open.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            o.handle.abort();
        }
    }
}

/// Met les écoutes en accord avec les applis actives (appelé avec la mise en accord des applis).
pub async fn reconcile(s: &Shared) {
    let Some(router) = s.tls.router() else { return };
    let cfg = s.config.load_full();
    let certs = if cfg.https.served() { s.tls.certs() } else { None };
    let secure = certs.is_some();
    let ip = s.tls.http_addr().map(|a| a.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let wanted: HashMap<String, u16> = s
        .apps
        .list()
        .into_iter()
        .filter(|a| a.active && a.compatible)
        .filter_map(|a| crate::config::ip_port(a.manifest.port).map(|p| (a.manifest.id.clone(), p)))
        .collect();
    // Fermées d'abord : celles qui ne sont plus voulues, ou plus pareilles.
    {
        let mut open = s.app_ports.open.lock().unwrap_or_else(|e| e.into_inner());
        let stale: Vec<String> =
            open.iter().filter(|(id, o)| wanted.get(*id) != Some(&o.port) || o.secure != secure || o.handle.is_finished()).map(|(id, _)| id.clone()).collect();
        for id in stale {
            if let Some(o) = open.remove(&id) {
                o.handle.abort();
            }
        }
        s.app_ports.errors.lock().unwrap_or_else(|e| e.into_inner()).retain(|id, _| wanted.contains_key(id));
    }
    for (id, port) in wanted {
        if s.app_ports.open.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id) {
            continue;
        }
        match tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await {
            Ok(l) => {
                let handle = tokio::spawn(crate::tls::accept(l, router.clone(), certs.clone(), Some(id.clone())));
                tracing::info!("appli {id} joignable par adresse IP sur le port {port}{}", if secure { " (HTTPS)" } else { "" });
                s.app_ports.errors.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                s.app_ports.open.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Open { port, secure, handle });
            }
            Err(e) => {
                let why = format!("cannot listen on port {port}: {e}");
                if s.app_ports.errors.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), why.clone()).as_deref() != Some(why.as_str()) {
                    tracing::warn!("appli {id} : {why}");
                }
            }
        }
    }
}
