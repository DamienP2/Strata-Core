//! Strata Gate : le relais posé dans la DMZ (son propre programme, dépôt Strata-Gate).
//!
//! Le Core ouvre la liaison (`link.rs`) et dit à Gate tout ce qu'il doit ouvrir : les noms des
//! applis autorisées (`<appli>.<domaine>`), les ports des sources reçues. Rien ne vient de Gate sans
//! avoir été demandé ici. Ce qui arrive est rendu en local :
//!
//! - une page d'une appli, par `relay::from_gate` (ses chemins publics seulement) ;
//! - le son et l'image d'une appli (TURN), à l'adresse qu'elle donne (`[gate]` de sa fiche) ;
//! - une source, sur un port de 127.0.0.1 où l'entrée l'attend (`local.rs`) : pour le moteur des
//!   flux, une entrée « par Gate » est une entrée locale comme une autre.
pub mod api;
mod link;
mod local;
mod rtmp;

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use strata_gate_link::{tls::Identity, Port, Want, Web};

use crate::{
    state::{AppState, Shared},
    streams::{InputCfg, StreamsConfig},
};
pub use local::{check, local};

/// Les ports de Gate pour les sources reçues (SRT, RIST), et celui du RTMP.
pub const PORTS: std::ops::RangeInclusive<u16> = 9000..=9049;
pub const RTMP: u16 = 1935;
/// Le port UDP du son et de l'image des applis (TURN).
pub const TURN: u16 = 3478;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct GateCfg {
    pub id: String,
    pub name: String,
    /// Son adresse vue d'ici (`192.168.200.10`, `gate.exemple.fr:7443`).
    pub host: String,
    /// Son nom sur Internet (`gate.exemple.fr`) ; ses applis : `call.gate.exemple.fr`.
    pub domain: String,
    /// Il prend le relais quand un autre tombe.
    pub spare: bool,
    /// L'empreinte de son certificat, gardée à l'appairage.
    pub pin: String,
    /// Les applis qui passent par lui.
    pub apps: BTreeSet<String>,
    /// Les sources externes passent par lui.
    pub sources: bool,
    /// Tout est coupé.
    pub paused: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct File {
    gates: Vec<GateCfg>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("gates.json")
}

/// Ce que dit une appli de ce qui passe par Gate (`[gate]` de sa fiche).
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct AppSide {
    /// Où porter le son et l'image reçus en UDP, en TCP.
    udp: Option<SocketAddr>,
    tcp: Option<SocketAddr>,
    sessions: Vec<Session>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Session {
    pub id: String,
    pub name: String,
    /// Secondes Unix.
    pub since: u64,
    pub kbps: f32,
    pub ms: f32,
}

/// Pourquoi un Gate n'est pas relié, ou sa liaison.
#[derive(Default)]
struct Seen {
    link: Mutex<Option<Arc<link::Link>>>,
    error: Mutex<Option<String>>,
}

struct Runner {
    host: String,
    pin: String,
    seen: Arc<Seen>,
    task: tokio::task::AbortHandle,
}

#[derive(Default)]
pub struct Gates {
    dir: PathBuf,
    cfg: Mutex<Vec<GateCfg>>,
    run: Mutex<HashMap<String, Runner>>,
    apps: Mutex<HashMap<String, AppSide>>,
    ends: Mutex<HashMap<String, Arc<local::End>>>,
    /// Tokio et le Core, pour les ports ouverts depuis un fil ordinaire (absents avant le démarrage).
    rt: std::sync::OnceLock<(tokio::runtime::Handle, std::sync::Weak<AppState>)>,
    /// Quand se ferment les entrées à durée limitée (secondes Unix).
    until: Mutex<HashMap<String, u64>>,
    /// La dernière version publiée de Gate.
    latest: Mutex<Option<String>>,
    write: Mutex<()>,
}

impl Gates {
    pub fn load(dir: &Path) -> Gates {
        let f: File = strata_core::files::read_json(&file(dir)).unwrap_or_default();
        Gates {
            cfg: Mutex::new(f.gates),
            until: Mutex::new(strata_core::files::read_json(&dir.join("gate-until.json")).unwrap_or_default()),
            dir: dir.into(),
            ..Default::default()
        }
    }

    pub fn list(&self) -> Vec<GateCfg> {
        lock(&self.cfg).clone()
    }

    pub fn get(&self, id: &str) -> Option<GateCfg> {
        lock(&self.cfg).iter().find(|g| g.id == id).cloned()
    }

    /// Change la liste, l'écrit, puis la garde.
    fn change<R>(&self, f: impl FnOnce(&mut Vec<GateCfg>) -> Result<R, String>) -> Result<R, String> {
        let _w = lock(&self.write);
        let mut gates = self.list();
        let r = f(&mut gates)?;
        strata_core::files::write_json(&file(&self.dir), &File { gates: gates.clone() }, true).map_err(|e| e.to_string())?;
        *lock(&self.cfg) = gates;
        Ok(r)
    }

    fn identity(&self) -> Result<Identity, String> {
        Identity::load(&self.dir.join("gate.pem")).map_err(|e| e.to_string())
    }

    fn seen(&self, id: &str) -> Option<Arc<Seen>> {
        lock(&self.run).get(id).map(|r| r.seen.clone())
    }

    fn link(&self, id: &str) -> Option<Arc<link::Link>> {
        self.seen(id).and_then(|s| lock(&s.link).clone())
    }

    /// Les Gate qui portent cette entrée : le sien, et ceux de secours. Le sien d'abord.
    fn carriers(&self, gate: &str) -> Vec<GateCfg> {
        let mut l: Vec<GateCfg> = self.list().into_iter().filter(|g| g.sources && !g.paused && (g.id == gate || g.spare)).collect();
        l.sort_by_key(|g| g.id != gate);
        l
    }

    /// La liaison par où aller chercher une source : le premier Gate relié qui la porte.
    fn way_out(&self, gate: &str) -> Option<Arc<link::Link>> {
        self.carriers(gate).iter().find_map(|g| self.link(&g.id))
    }

    /// Le Gate dont l'appli donne l'adresse : le principal s'il est relié, sinon un secours relié,
    /// sinon le principal quand même (un lien donné maintenant servira quand il reviendra).
    pub fn of_app(&self, app: &str) -> Option<(GateCfg, bool)> {
        let mut l: Vec<(GateCfg, bool)> = self
            .list()
            .into_iter()
            .filter(|g| g.apps.contains(app) && !g.paused && !g.domain.is_empty())
            .map(|g| {
                let up = self.link(&g.id).is_some();
                (g, up)
            })
            .collect();
        l.sort_by_key(|(g, up)| (!up, g.spare));
        l.into_iter().next()
    }

    pub fn stop_all(&self) {
        for (_, r) in lock(&self.run).drain() {
            stop(&r);
        }
        lock(&self.ends).clear();
    }

    /// Quand cette entrée se ferme d'elle-même (secondes Unix).
    pub fn until(&self, input: &str) -> Option<u64> {
        lock(&self.until).get(input).copied()
    }

    /// Ce qui empêche une entrée d'arriver par Gate.
    pub fn problem(&self, i: &InputCfg) -> Option<String> {
        let g = i.gate.as_ref()?;
        let l = self.carriers(&g.id);
        if l.is_empty() {
            let known = self.get(&g.id);
            return Some(match known {
                None => "Gate: it no longer exists".into(),
                Some(k) if k.paused => format!("{}: everything is cut", k.name),
                Some(k) => format!("{}: external sources are not allowed", k.name),
            });
        }
        let up: Vec<_> = l.iter().filter_map(|g| self.link(&g.id)).collect();
        if up.is_empty() {
            return Some(format!("{}: not connected", l[0].name));
        }
        // Le port refusé par Gate (déjà pris là-bas), ou l'adresse qui ne répond pas.
        let id = format!("in:{}", i.id);
        if let Some(e) = up.iter().find_map(|k| k.port_error(&id)) {
            return Some(format!("{}: {e}", l[0].name));
        }
        lock(&self.ends).get(&i.id).and_then(|e| lock(&e.error).clone())
    }
}

fn stop(r: &Runner) {
    if let Some(l) = lock(&r.seen.link).take() {
        l.close();
    }
    r.task.abort();
}

/// Les entrées reçues ou cherchées par Gate, en marche.
fn inputs(s: &AppState) -> Vec<InputCfg> {
    if !s.features.on(crate::features::STREAMS) {
        return Vec::new();
    }
    StreamsConfig::load(&s.data_dir).inputs.into_iter().filter(|i| i.enabled && i.gate.is_some()).collect()
}

/// Ce que ce Gate doit ouvrir.
fn want(s: &AppState, g: &GateCfg) -> Want {
    let mut w = Want::default();
    let apps = lock(&s.gates.apps);
    for id in &g.apps {
        let Some(side) = apps.get(id) else { continue };
        if !g.domain.is_empty() {
            w.webs.push(Web { id: id.clone(), host: format!("{id}.{}", g.domain) });
        }
        if side.udp.is_some() && !w.ports.iter().any(|p| p.port == TURN) {
            w.ports.push(Port { id: format!("app:{id}"), udp: true, port: TURN });
        }
    }
    drop(apps);
    if g.sources {
        for i in inputs(s) {
            if !(g.spare || i.gate.as_ref().is_some_and(|x| x.id == g.id)) {
                continue;
            }
            match local::way(&i) {
                Ok(local::Way::Received(port)) => w.ports.push(Port { id: format!("in:{}", i.id), udp: true, port }),
                Ok(local::Way::Pushed(_)) if !w.ports.iter().any(|p| p.port == RTMP) => w.ports.push(Port { id: "rtmp".into(), udp: false, port: RTMP }),
                _ => {}
            }
        }
    }
    w
}

/// Tient les liaisons en accord avec les réglages.
pub fn reconcile(s: &Shared) {
    let Some((rt, _)) = s.gates.rt.get() else { return };
    let wanted: Vec<GateCfg> = s.gates.list().into_iter().filter(|g| !g.paused && !g.pin.is_empty()).collect();
    let mut run = lock(&s.gates.run);
    run.retain(|id, r| {
        let keep = wanted.iter().any(|g| g.id == *id && g.host == r.host && g.pin == r.pin);
        if !keep {
            stop(r);
        }
        keep
    });
    for g in wanted {
        if run.contains_key(&g.id) {
            continue;
        }
        let seen = Arc::new(Seen::default());
        let task = rt.spawn(link::keep(s.clone(), g.id.clone(), seen.clone())).abort_handle();
        run.insert(g.id.clone(), Runner { host: g.host, pin: g.pin, seen, task });
    }
}

pub fn start(s: &Shared) {
    let _ = s.gates.rt.set((tokio::runtime::Handle::current(), Arc::downgrade(s)));
    reconcile(s);
    // Les entrées par Gate attendaient Tokio.
    if !inputs(s).is_empty() {
        let s = s.clone();
        tokio::task::spawn_blocking(move || crate::streams::reconcile(&s));
    }
    let a = s.clone();
    tokio::spawn(async move {
        loop {
            let s = a.clone();
            let _ = tokio::task::spawn_blocking(move || ask_apps(&s)).await;
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
    let a = s.clone();
    tokio::spawn(async move {
        loop {
            let s = a.clone();
            let _ = tokio::task::spawn_blocking(move || close_in_time(&s)).await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
    let a = s.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            local::attach(&a);
        }
    });
}

/// L'adresse est à cette machine : une appli ne fait pas porter le son et l'image ailleurs.
fn ours(a: &SocketAddr) -> bool {
    a.ip().is_loopback() || if_addrs::get_if_addrs().is_ok_and(|l| l.iter().any(|i| i.ip() == a.ip()))
}

/// Demande à chaque appli autorisée ce qui passe par Gate.
fn ask_apps(s: &AppState) {
    let on: BTreeSet<String> = s.gates.list().into_iter().filter(|g| !g.paused).flat_map(|g| g.apps).collect();
    let mut now = HashMap::new();
    for id in on {
        let Some(a) = s.apps.get(&id).filter(|a| a.active && a.compatible) else { continue };
        let Some(d) = &a.manifest.gate else { continue };
        let mut side: AppSide = get(&format!("http://127.0.0.1:{}{}", a.manifest.port, d.path)).unwrap_or_default();
        side.udp = side.udp.filter(ours);
        side.tcp = side.tcp.filter(ours);
        now.insert(id, side);
    }
    *lock(&s.gates.apps) = now;
}

fn get(url: &str) -> Option<AppSide> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).build().into();
    let b = agent.get(url).call().ok()?.into_body().with_config().limit(1 << 20).read_to_vec().ok()?;
    serde_json::from_slice(&b).ok()
}

pub(crate) fn unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// « Se ferme après 4 heures » : le compte part quand l'entrée est activée ; au bout, elle est
/// coupée comme à la main.
fn close_in_time(s: &Shared) {
    let on = inputs(s);
    let now = unix();
    let (over, changed) = {
        let mut u = lock(&s.gates.until);
        let before = u.clone();
        u.retain(|id, _| on.iter().any(|i| i.id == *id && i.gate.as_ref().is_some_and(|g| g.hours > 0)));
        for i in &on {
            let hours = i.gate.as_ref().map_or(0, |g| g.hours) as u64;
            if hours > 0 {
                let t = u.entry(i.id.clone()).or_insert(now + hours * 3600);
                // La durée a été raccourcie.
                *t = (*t).min(now + hours * 3600);
            }
        }
        let over: Vec<String> = u.iter().filter(|(_, t)| **t <= now).map(|(id, _)| id.clone()).collect();
        (over, *u != before)
    };
    if changed {
        let _ = strata_core::files::write_json(&s.data_dir.join("gate-until.json"), &*lock(&s.gates.until), true);
    }
    for id in over {
        if let Err(e) = close_input(s, &id) {
            tracing::warn!("entrée {id} : {e}");
        }
    }
}

/// Coupe une entrée (désactivée : elle se rouvre dans Entrées).
fn close_input(s: &Shared, id: &str) -> Result<(), String> {
    {
        let _w = crate::streams::write_lock();
        let mut c = StreamsConfig::try_load(&s.data_dir)?;
        let i = c.inputs.iter_mut().find(|i| i.id == id && i.gate.is_some()).ok_or("no such input")?;
        i.enabled = false;
        tracing::info!("entrée {} coupée (Gate)", i.name);
        c.save(&s.data_dir)?;
    }
    lock(&s.gates.until).remove(id);
    crate::streams::reconcile(s);
    s.revs.bump("streams");
    s.revs.bump("sources");
    Ok(())
}

/// Une entrée que l'émetteur pousse vers Gate (SRT, RIST, RTMP) : ses mots de passe sont les nôtres.
pub fn received(i: &crate::streams::InputCfg) -> bool {
    i.gate.is_some() && matches!(local::way(i), Ok(local::Way::Received(_) | local::Way::Pushed(_)))
}
