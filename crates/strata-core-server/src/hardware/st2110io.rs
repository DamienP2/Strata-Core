//! Les flux ST 2110 reçus et envoyés par le Core, vidéo (2110-20) et son (2110-30), avec Intel
//! Media Transport Library (MTL) sur les ports média, et MXL pour les applis :
//!
//! - **Reçu** : MTL reçoit le flux (une ou deux pattes, 2022-7) et le Core l'écrit en flux MXL
//!   `2110/<flux>` ; les applis le lisent comme une entrée SDI.
//! - **Envoyé** : l'appli écrit le flux MXL `2110/<flux>` ; le Core l'envoie avec MTL (cadencé
//!   ST 2110-21) ; du noir quand rien n'arrive.
//! - Le mode des ports (Réglages › Réseau) : socket du noyau, AF_XDP ou DPDK. « Off » : les flux
//!   sont seulement réglés (et regardés dans l'aperçu), comme avant.
//! - **Son** : reçu en blocs de 10 ms (L24 ou L16), écrit en flux audio MXL `2110/<flux>` (float32
//!   48 kHz) ; envoyé depuis le flux audio MXL que l'appli écrit, du silence sans lui.
//! - MTL s'ouvre une fois sur les ports réglés et reste ouvert (DPDK ne se réinitialise pas dans
//!   le même processus : des ports changés demandent un redémarrage du Core) ; un flux changé,
//!   ajouté, coupé ou retiré est relancé seul, sans couper les autres (un branchement NMOS ne
//!   touche que le récepteur branché).
mod plan;
mod rx;
mod status;
mod threads;
mod tx;

pub use plan::*;
pub(crate) use rx::*;
pub use status::*;
pub(crate) use threads::*;
pub(crate) use tx::*;

use serde::Serialize;
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use strata_mtl::{Leg, Mtl, Pmd, Port};
use strata_mxl::Mxl;

use super::{mtl_safe, net, Direction, Essence, HardwareConfig, MediaIo, MediaMode};

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Video(strata_mtl::Video),
    Audio(strata_mtl::Audio),
    /// Données annexes (2110-40), au rythme de cette vidéo.
    Data(strata_mtl::Video),
}

struct Running {
    /// Les ports, le décalage TAI et le PTP (le sien ou non) avec lesquels MTL est ouvert.
    ports: (Vec<MediaPort>, u32, bool),
    /// Les files ouvertes sur chaque port, et le mode des ports.
    queues: Vec<Queues>,
    io: MediaIo,
    /// Ce que la carte a vraiment donné, quand une ouverture a échoué avant la fin des files (MTL
    /// s'arrête au maximum de la carte) : les pattes ouvertes à ce moment.
    card: Vec<Queues>,
    flows: HashMap<String, FlowRun>,
    /// Les cœurs de MTL et des fils d'envoi.
    cpus: Cpus,
    // Lâché après les fils : ses sessions sont fermées par eux.
    mtl: Arc<Mtl>,
}

impl Running {
    /// Les pattes ouvertes sur chaque port (envoyées, reçues), `but` excepté.
    fn used(&self, but: Option<&str>) -> Vec<Queues> {
        let mut used = vec![Queues::default(); self.queues.len()];
        for f in self.flows.values().filter(|f| Some(f.plan.id.as_str()) != but && !f.thread.is_finished()) {
            for (p, ..) in &f.plan.legs {
                if let Some(q) = used.get_mut(*p) {
                    if f.plan.input {
                        q.rx += 1;
                    } else {
                        q.tx += 1;
                    }
                }
            }
        }
        used
    }

    /// Pourquoi `f` ne peut pas s'ouvrir faute de file de la carte (None : il le peut).
    fn no_queue(&self, f: &FlowPlan) -> Option<String> {
        if self.io == MediaIo::Kernel {
            return None;
        }
        let used = self.used(Some(&f.id));
        for (p, ..) in &f.legs {
            let (Some(open), Some(u)) = (self.queues.get(*p), used.get(*p)) else { continue };
            let (open, u, what) = if f.input { (open.rx, u.rx, "receive") } else { (open.tx, u.tx, "send") };
            if u >= open {
                return Some(format!(
                    "media port {}: all {open} {what} queues opened by MTL are in use (one per flow leg): restart Strata Core so that it opens more",
                    p + 1
                ));
            }
        }
        None
    }

    /// Plus de files servent que ce qu'un refus avait fait croire : la carte en a d'autres.
    fn recount(&mut self) {
        let mut used = vec![Queues::default(); self.card.len()];
        for f in self.flows.values().filter(|f| !f.thread.is_finished() && f.started.elapsed() >= Duration::from_secs(3)) {
            for (p, ..) in &f.plan.legs {
                if let Some(q) = used.get_mut(*p) {
                    *(if f.plan.input { &mut q.rx } else { &mut q.tx }) += 1;
                }
            }
        }
        for (c, u) in self.card.iter_mut().zip(used) {
            if u.rx > c.rx {
                c.rx = 0;
            }
            if u.tx > c.tx {
                c.tx = 0;
            }
        }
    }

    /// Une ouverture de `f` a échoué : en DPDK, si des files devaient rester libres, la carte en a
    /// donné moins (MTL s'arrête à son maximum) ; retenu, et dit avec l'erreur.
    fn failed(&mut self, f: &FlowPlan, e: &str) -> Option<String> {
        if self.io != MediaIo::Dpdk || !(e.contains("cannot receive") || e.contains("cannot send")) {
            return None;
        }
        let used = self.used(Some(&f.id));
        let p = f.legs.first()?.0;
        let (u, c) = (used.get(p)?, self.card.get_mut(p)?);
        let n = if f.input { u.rx } else { u.tx };
        if n == 0 {
            return None;
        }
        if f.input {
            c.rx = n;
        } else {
            c.tx = n;
        }
        Some(format!("media port {}: the card may have no more {} queues ({n} in use)", p + 1, if f.input { "receive" } else { "send" }))
    }
}

struct FlowRun {
    plan: FlowPlan,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    started: Instant,
}

/// La fin du problème quand MTL n'a pas démarré en DPDK et que le mode sûr est noté : le Core
/// redémarre tout de suite, ou le prendra à son prochain redémarrage.
const SAFE_RESTART: &str = ": restarting Strata Core in safe mode";
const SAFE_NEXT: &str = ": safe mode at the next Strata Core restart";

/// MTL a déjà été ouvert dans ce processus (DPDK ne se réinitialise pas).
static OPENED: AtomicBool = AtomicBool::new(false);
/// L'échec de la première ouverture de MTL : DPDK (son EAL) ne s'initialise qu'une fois par
/// processus, un nouvel essai échouerait de toute façon (« dev_eal_init fail ») ; gardé tel quel
/// jusqu'au redémarrage du Core.
static OPEN_FAILED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Default)]
pub struct Engine {
    running: Mutex<Option<Running>>,
    status: Arc<Mutex<HashMap<String, IoStatus>>>,
    /// Pourquoi rien ne tourne (bibliothèque absente, ports mal réglés…).
    problem: Mutex<Option<String>>,
    /// Ce qui a été dit au journal en dernier (une ligne par changement, pas en boucle).
    told: Mutex<Option<String>>,
    /// Les réglages veulent MTL (un mode autre que « Non », ST 2110 en marche).
    wanted: AtomicBool,
    /// À appeler quand un flux envoyé voit sa source changer de format : les réglages sont revus
    /// sans attendre (le flux suit sa source).
    kick: Mutex<Option<Kick>>,
    /// Le plafond des files d'envoi que MTL prendra (0 : aucun) : mode sûr ou STRATA_MTL_TXQ.
    txq_cap: AtomicU16,
    /// MTL ouvert en mode sûr dans ce processus.
    safe_open: AtomicBool,
}

/// Un flux en marche que le nouveau plan garde tel quel (même identité : sa source n'en fait pas
/// partie). Sinon il est arrêté (puis relancé s'il est encore voulu).
fn kept(running: &FlowPlan, plan: &[FlowPlan]) -> bool {
    plan.iter().any(|p| p.id == running.id && p == running)
}

/// Les flux envoyés gardés dont la source change : (id, la nouvelle source).
fn retarget(running: &HashMap<String, FlowRun>, plan: &[FlowPlan]) -> Vec<(String, String)> {
    retarget_plans(running.values().map(|f| &f.plan), plan)
}

fn retarget_plans<'a>(running: impl Iterator<Item = &'a FlowPlan>, plan: &[FlowPlan]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for r in running.filter(|r| !r.input) {
        if let Some(p) = plan.iter().find(|p| p.id == r.id && *p == r) {
            let new = p.mxl.get();
            if r.mxl.get() != new {
                v.push((r.id.clone(), new));
            }
        }
    }
    v
}

/// Demande une révision des réglages (voir `Engine::kick`).
pub type Kick = Arc<dyn Fn() + Send + Sync>;

impl Engine {
    pub fn set_kick(&self, kick: Kick) {
        *self.kick.lock().unwrap_or_else(|e| e.into_inner()) = Some(kick);
    }

    /// Tient MTL en accord avec les réglages (bloquant ; rouvre tout quand ils changent).
    /// `ipmx` : l'horloge de référence (`ts-refclk`) quand IPMX est actif. `data_dir` : où le mode
    /// sûr est noté ; `uptime` : depuis quand le Core tourne. `true` : redémarrer le Core (MTL n'a
    /// pas démarré, le mode sûr est noté pour le prochain lancement).
    #[must_use]
    pub fn apply(
        &self,
        cfg: &HardwareConfig,
        mtl_loaded: Result<(), String>,
        mxl: Option<Arc<Mxl>>,
        ipmx: Option<String>,
        data_dir: &Path,
        uptime: Duration,
    ) -> bool {
        // Le mode sûr ne vaut qu'en DPDK, sur les ports où il a été noté.
        let mut safe = mtl_safe::read(data_dir);
        if safe.as_ref().is_some_and(|f| !mtl_safe::kept(f, cfg)) && mtl_safe::clear(data_dir) {
            tracing::info!("MTL : mode sûr retiré (mode ou ports média changés)");
            safe = None;
        }
        let dpdk = cfg.network.media_io == MediaIo::Dpdk;
        let txq_env = std::env::var("STRATA_MTL_TXQ").ok();
        let tx_cap = mtl_safe::tx_cap(txq_env.as_deref(), safe.is_some() && dpdk);
        self.txq_cap.store(tx_cap.unwrap_or(0), Ordering::Relaxed);
        let running_ports = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|r| r.ports.clone());
        let planned = plan(cfg, ipmx.as_deref(), running_ports.as_ref().map(|p| p.0.as_slice()));
        self.wanted.store(!matches!(planned, Ok(None)), Ordering::Relaxed);
        // MTL ouvert reste ouvert tant que ST 2110 est en marche (même sans flux : DPDK ne se
        // rouvre pas dans le même processus). Ses ports changés, ou ST 2110 coupé : il est fermé,
        // et ne repartira qu'au redémarrage du Core.
        // Une erreur passagère (réglage en cours, port pas encore là) ne le ferme pas : ses flux
        // s'arrêtent, il reste ouvert pour repartir dès qu'elle est passée.
        let ports_change = match (&running_ports, &planned) {
            (Some(rp), Ok(Some(p))) => *rp != (p.ports.clone(), p.tai_offset, p.ptp),
            (Some(_), Ok(None)) => true,
            _ => false,
        };
        if ports_change {
            let old = self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(r) = old {
                halt(r);
            }
            self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        // Les hugepages et les ports DPDK ensuite (et rendus quand on n'en veut plus, même MTL
        // ouvert sans flux : le noyau ne reprend que les pages libres, celles que MTL tient restent).
        let system = super::media::prepare(cfg);
        let want = match (planned, mtl_loaded, &mxl) {
            (Ok(None), _, _) => None,
            (Err(e), _, _) => {
                self.stop(Some(e));
                return false;
            }
            (Ok(Some(_)), Err(e), _) => {
                self.stop(Some(format!("ST 2110 by MTL is not available: {e}")));
                return false;
            }
            (Ok(Some(_)), _, None) => {
                self.stop(Some("ST 2110 needs MXL (the flows are shared with the apps through it)".into()));
                return false;
            }
            (Ok(Some(p)), Ok(()), Some(_)) => Some(p),
        };
        let opened = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        // Les hugepages ou les ports refusés pendant que MTL tourne (un flux ajouté en demande
        // plus) : MTL garde ce qu'il a, les flux en place continuent ; un nouveau flux dira s'il
        // manque de mémoire.
        if let (Some(_), Err(e)) = (&want, &system) {
            if !opened {
                self.stop(Some(e.clone()));
                return false;
            }
        }
        // AF_XDP : MTL passe par MTL Manager (root), démarré avant la première ouverture ; dans
        // les autres modes (ou ST 2110 coupé), il est arrêté. Hors du verrou : son démarrage peut
        // prendre quelques secondes.
        match &want {
            Some(p)
                if should_open(opened, p.flows.len(), p.ptp)
                    && !OPENED.load(Ordering::Relaxed)
                    && OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).is_none() =>
            {
                if p.ports.iter().any(|port| port.1 == Pmd::AfXdp) {
                    if let Err(e) = super::media::mtl_manager_up() {
                        self.stop(Some(e));
                        return false;
                    }
                } else {
                    super::media::mtl_manager_down();
                }
            }
            None => super::media::mtl_manager_down(),
            _ => {}
        }
        let mut run = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let Some(plan) = want else {
            if let Some(r) = run.take() {
                halt(r);
                self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            drop(run);
            self.set_problem(None);
            return false;
        };
        // Pas encore ouvert, aucun flux, et pas de PTP à tenir : rien à ouvrir (il s'ouvre au premier
        // flux actif). En DPDK avec le PTP sur un port média, il s'ouvre tout de suite : c'est lui
        // qui tient le PTP.
        if run.is_none() && !should_open(false, plan.flows.len(), plan.ptp) {
            drop(run);
            self.set_problem(None);
            self.tell(Some("MTL pas encore ouvert : aucun flux ST 2110 actif (il s'ouvre au premier)".into()), false);
            return false;
        }
        let Some(mxl) = mxl else {
            drop(run);
            self.set_problem(Some("ST 2110 needs MXL (the flows are shared with the apps through it)".into()));
            return false;
        };
        let ports = (plan.ports.clone(), plan.tai_offset, plan.ptp);
        if run.is_none() {
            // DPDK s'initialise une fois par processus : déjà ouvert puis fermé, MTL ne repart
            // qu'avec un Core relancé.
            if OPENED.load(Ordering::Relaxed) {
                drop(run);
                self.set_problem(Some("MTL was closed (ST 2110 turned off or its media ports changed): restart Strata Core to reopen it".into()));
                return false;
            }
            let failed = OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(e) = failed {
                drop(run);
                self.set_problem(Some(e));
                return false;
            }
            self.set_problem(None);
            // Les files vraiment demandées (celles d'envoi plafonnées en mode sûr ou par
            // STRATA_MTL_TXQ) : la capacité montrée est la vraie.
            let queues = mtl_safe::capped(&plan.queues, tx_cap);
            let list: Vec<Port> = plan
                .ports
                .iter()
                .zip(queues.iter().copied().chain(std::iter::repeat(Queues::default())))
                .map(|((name, pmd, ip, mask), q)| Port {
                    name: name.clone(),
                    pmd: *pmd,
                    ip: *ip,
                    mask: *mask,
                    gateway: Ipv4Addr::UNSPECIFIED,
                    tx_queues: q.tx,
                    rx_queues: q.rx,
                })
                .collect();
            // Ses fils naissent ici : ils prennent la priorité du fil qui l'ouvre. Ses cœurs : des
            // cœurs isolés s'il y en a.
            let cpus = cpus();
            // Par le noyau (ou AF_XDP), chaque paquet part d'un fil de MTL : un seul ne suit pas
            // plusieurs flux HD (« frames fall behind »). Un fil par flux vidéo envoyé, sur les
            // cœurs ordinaires (un cœur isolé n'en tiendrait qu'un) ; DPDK garde son réglage.
            let software = list.iter().all(|p| p.pmd != Pmd::Dpdk);
            let quota = if software { sch_quota_mbs(&plan.flows) } else { 0 };
            Mtl::set_sch_quota(quota);
            let lcores = if software && std::env::var("STRATA_MTL_LCORES").is_err() { None } else { cpus.mtl.clone() };
            if quota > 0 {
                tracing::info!("MTL : un fil d'envoi par {quota} Mb/s (cadencement logiciel)");
            }
            let safe_now = safe.is_some() && !software;
            Mtl::set_safe(safe_now, if safe_now { mtl_safe::TXQ } else { 0 });
            if safe_now {
                tracing::info!("MTL en mode sûr : cadencement par le processeur, {} files d'envoi", mtl_safe::TXQ);
            }
            // Avant MTL, qui épingle le fil qui l'ouvre.
            super::cores::all();
            let before = set_thread_nice(MEDIA_NICE);
            let opened = Mtl::open_with(&list, plan.tai_offset, plan.ptp, lcores.as_deref());
            set_thread_nice(before);
            let mtl = match opened {
                Ok(m) => Arc::new(m),
                Err(e) => {
                    // DPDK : le mode sûr noté pour le prochain lancement (une fois : déjà en mode
                    // sûr, l'échec reste tel quel).
                    let dpdk_ports = list.iter().any(|p| p.pmd == Pmd::Dpdk);
                    let mut then = mtl_safe::on_failure(dpdk_ports, safe_now, uptime);
                    if then != mtl_safe::OnFailure::Nothing {
                        let flag = mtl_safe::Flag { reason: e.clone(), since: mtl_safe::now(), ports: mtl_safe::ports_of(cfg) };
                        if let Err(w) = mtl_safe::write(data_dir, &flag) {
                            tracing::warn!("MTL : mode sûr pas noté ({w})");
                            then = mtl_safe::OnFailure::Nothing;
                        }
                    }
                    // AF_XDP : MTL Manager répondait ; son journal dit ce qu'il a refusé (le
                    // programme XDP, les files de la carte).
                    let xdp = list.iter().any(|p| p.pmd == Pmd::AfXdp);
                    let e = match then {
                        mtl_safe::OnFailure::Restart => format!("{e}{SAFE_RESTART}"),
                        mtl_safe::OnFailure::NextRestart => format!("{e}{SAFE_NEXT}"),
                        mtl_safe::OnFailure::Nothing => format!(
                            "{e}{}: fix it, then restart Strata Core (MTL starts once per Core run)",
                            if xdp { "; AF_XDP: see journalctl -u strata-mtl-manager (or choose the kernel or DPDK mode)" } else { "" }
                        ),
                    };
                    *OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.clone());
                    drop(run);
                    self.set_problem(Some(e));
                    if then == mtl_safe::OnFailure::Restart {
                        tracing::warn!("MTL n'a pas démarré : le Core redémarre en mode sûr (cadencement par le processeur, {} files d'envoi)", mtl_safe::TXQ);
                        return true;
                    }
                    return false;
                }
            };
            OPENED.store(true, Ordering::Relaxed);
            // Les paquets partent d'un fil de MTL : personne d'autre sur son cœur.
            if software {
                super::cores::keep(Arc::downgrade(&mtl));
            }
            self.safe_open.store(safe_now, Ordering::Relaxed);
            *self.told.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if plan.ptp {
                super::mtl_ptp::attach(&mtl);
                tracing::info!("MTL tient le PTP sur le port média (ptp4l n'est pas utilisé)");
            }
            tracing::info!(
                "MTL sur {} (files de la carte {} ; cœurs {}, senders sur {})",
                plan.ports.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", "),
                queues.iter().map(|q| format!("{} tx / {} rx", q.tx, q.rx)).collect::<Vec<_>>().join(", "),
                cpus.mtl.as_deref().unwrap_or("auto"),
                if cpus.senders.is_empty() { "any core".to_string() } else { cpus.senders.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",") }
            );
            let card = vec![Queues::default(); queues.len()];
            *run = Some(Running { ports, queues, io: cfg.network.media_io, card, flows: HashMap::new(), mtl, cpus });
        }
        let Some(r) = run.as_mut() else { return false };
        self.set_problem(system.err().or_else(|| plan.lost.clone()));
        // Les flux retirés ou changés s'arrêtent (ensemble, puis on attend leurs fils)…
        // Un flux dont le fil s'est arrêté sur une erreur (lien pas encore monté, file occupée) est
        // relancé, 5 s au plus tôt après son départ.
        let dead = |f: &FlowRun| f.thread.is_finished() && f.started.elapsed() >= Duration::from_secs(5);
        let gone: Vec<String> = r.flows.iter().filter(|(_, f)| !kept(&f.plan, &plan.flows) || dead(f)).map(|(id, _)| id.clone()).collect();
        // Une ouverture refusée : peut-être la carte à court de files (dit avec l'erreur).
        for id in &gone {
            let Some(plan) = r.flows.get(id).filter(|f| dead(f)).map(|f| f.plan.clone()) else { continue };
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = st.get_mut(id) {
                if let Some(note) = s.error.clone().and_then(|e| r.failed(&plan, &e).map(|n| format!("{e} ({n})"))) {
                    s.error = Some(note);
                }
            }
        }
        let stopping: Vec<FlowRun> = gone.iter().filter_map(|id| r.flows.remove(id)).collect();
        // Les flux gardés dont la source a changé : passée à leur fil, sans relance (il garde
        // l'ancienne jusqu'à la première image de la nouvelle).
        for (id, mxl) in retarget(&r.flows, &plan.flows) {
            if let Some(f) = r.flows.get(&id) {
                f.plan.mxl.set(mxl.clone());
                tracing::info!("ST 2110 {} : envoie maintenant {mxl}", f.plan.name);
            }
        }
        // L'avance commune, passée aux flux gardés sans relance. Elle ne raccourcit pas tant qu'un
        // flux part : ce qui est à l'antenne ne bouge pas quand on coupe une autre sortie.
        let mut lead = plan.lead;
        for f in r.flows.values().filter(|f| !f.plan.input) {
            lead.ns = lead.ns.max(f.plan.lead.get().ns);
        }
        for f in r.flows.values().map(|f| &f.plan).chain(&plan.flows) {
            f.lead.set(lead);
        }
        // Les flux gardés dont le bloc IPMX a changé (la clock ref annoncée) : passé sans relance.
        for p in &plan.flows {
            if let (Some(new), Some(old)) = (p.ipmx.as_ref(), r.flows.get_mut(&p.id).and_then(|f| f.plan.ipmx.as_mut())) {
                if new.block != old.block {
                    old.block = new.block.clone();
                    *old.update.lock().unwrap_or_else(|e| e.into_inner()) = Some(new.block.clone());
                }
            }
        }
        for f in &stopping {
            f.stop.store(true, Ordering::Relaxed);
            if plan.flows.iter().any(|p| p.id == f.plan.id && *p != f.plan) {
                tracing::info!("ST 2110 {} : réglages changés, relancé", f.plan.name);
            }
        }
        for f in stopping {
            let _ = f.thread.join();
            // Un flux relancé sur une erreur garde son état (son erreur reste visible jusqu'à ce
            // qu'il reparte) ; retiré ou changé (une route NMOS), il repart de compteurs neufs.
            if !plan.flows.iter().any(|p| p.id == f.plan.id && *p == f.plan) {
                self.status.lock().unwrap_or_else(|e| e.into_inner()).remove(&f.plan.id);
            }
        }
        for (id, e) in &plan.bad {
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let s = st.entry(id.clone()).or_default();
            s.state = IoState::Error;
            s.error = Some(e.clone());
        }
        // … puis les nouveaux démarrent.
        let new: Vec<&FlowPlan> = plan.flows.iter().filter(|p| !r.flows.contains_key(&p.id)).collect();
        for f in new {
            // Plus de file libre sur un de ses ports : dit clairement, sans essayer (MTL dirait
            // seulement qu'il ne peut pas).
            if let Some(e) = r.no_queue(f) {
                let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
                let s = st.entry(f.id.clone()).or_default();
                s.state = IoState::Error;
                s.error = Some(e);
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let kick = self.kick.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(thread) = spawn_flow(f, &r.mtl, &mxl, &stop, &self.status, kick, &r.cpus.senders) {
                r.flows.insert(f.id.clone(), FlowRun { plan: f.clone(), stop, thread, started: Instant::now() });
            }
        }
        r.recount();
        // L'erreur d'un flux refusé ne lui survit pas.
        let known = |id: &String| plan.flows.iter().any(|f| f.id == *id) || plan.bad.iter().any(|b| b.0 == *id);
        self.status.lock().unwrap_or_else(|e| e.into_inner()).retain(|id, _| known(id));
        false
    }

    /// Arrête les flux sur une erreur. MTL ouvert le reste : DPDK ne se rouvre pas sans
    /// redémarrer le Core, les flux repartiront quand l'erreur sera passée.
    fn stop(&self, problem: Option<String>) {
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            for f in r.flows.values() {
                f.stop.store(true, Ordering::Relaxed);
            }
            for (_, f) in r.flows.drain() {
                let _ = f.thread.join();
            }
        }
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.set_problem(problem);
    }

    /// Pourquoi rien ne tourne (ou ce qui manque) : gardé pour l'interface (Système › Réseau, les
    /// flux, le Routage) et dit au journal une fois par changement.
    fn set_problem(&self, problem: Option<String>) {
        let mut p = self.problem.lock().unwrap_or_else(|e| e.into_inner());
        if *p == problem {
            return;
        }
        *p = problem.clone();
        drop(p);
        match problem {
            Some(e) => self.tell(Some(format!("MTL pas ouvert : {}", problem_fr(&e))), true),
            None => *self.told.lock().unwrap_or_else(|e| e.into_inner()) = None,
        }
    }

    /// Une ligne au journal, seulement si elle change.
    fn tell(&self, line: Option<String>, warn: bool) {
        let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
        if *told == line {
            return;
        }
        *told = line.clone();
        match line {
            Some(l) if warn => tracing::warn!("{l}"),
            Some(l) => tracing::info!("{l}"),
            None => {}
        }
    }

    /// Les réglages veulent-ils que le Core tienne les flux ST 2110 par MTL (dernier passage) ?
    pub fn wanted(&self) -> bool {
        self.wanted.load(Ordering::Relaxed)
    }

    /// MTL peut-il encore s'ouvrir dans ce processus (ni déjà fermé, ni en échec) ?
    pub fn may_open(&self) -> bool {
        self.active() || (!OPENED.load(Ordering::Relaxed) && OPEN_FAILED.lock().unwrap_or_else(|e| e.into_inner()).is_none())
    }

    /// Ferme tout, MTL compris (arrêt du Core).
    pub fn stop_all(&self) {
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).take() {
            halt(r);
        }
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Le Core tient-il les flux (MTL ouvert) ?
    pub fn active(&self) -> bool {
        match self.running.try_lock() {
            Ok(r) => r.is_some(),
            // Apply en cours : MTL ouvert ou sur le point de l'être.
            Err(_) => true,
        }
    }

    /// Les compteurs de chaque port ouvert par MTL (dans l'ordre : port 1, port 2).
    pub fn port_stats(&self) -> Vec<Option<strata_mtl::PortStats>> {
        // Pendant qu'apply ouvre MTL ou relance des flux (quelques secondes) : rien plutôt
        // qu'attendre.
        let Ok(run) = self.running.try_lock() else { return Vec::new() };
        let Some(r) = run.as_ref() else { return Vec::new() };
        (0..r.ports.0.len()).map(|i| r.mtl.port_stats(i)).collect()
    }

    /// Les crêtes du son de chaque flux audio tenu (dBFS par canal), récentes seulement.
    pub fn levels(&self) -> HashMap<String, Vec<f32>> {
        let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        st.iter()
            .filter_map(|(id, s)| {
                let (at, p) = s.peaks.as_ref()?;
                (at.elapsed() < Duration::from_secs(1)).then(|| (id.clone(), p.iter().map(|&x| dbfs(x)).collect()))
            })
            .collect()
    }

    /// Les files de la carte de chaque port média : ouvertes (ou à ouvrir), demandées, et combien de
    /// receveurs et d'émetteurs complets tiennent encore. Vide : ST 2110 hors du Core.
    pub fn capacity(&self, cfg: &HardwareConfig) -> Vec<PortCapacity> {
        if cfg.network.media_io == MediaIo::Off {
            return Vec::new();
        }
        let need = queue_needs(cfg);
        let unlimited = cfg.network.media_io == MediaIo::Kernel;
        // MTL ouvert : ses files ; sinon celles qu'il ouvrira.
        let running = self.running.try_lock().ok().and_then(|r| r.as_ref().map(|r| (r.queues.clone(), r.card.clone())));
        let (open, card) = running.unwrap_or_else(|| {
            let cap = Some(self.txq_cap.load(Ordering::Relaxed)).filter(|c| *c > 0);
            (mtl_safe::capped(&queue_plan(cfg), cap), Vec::new())
        });
        open.iter()
            .enumerate()
            .map(|(i, o)| {
                let card = card.get(i).copied().filter(|c| c.tx > 0 || c.rx > 0);
                port_capacity((!unlimited).then_some(*o), need[i.min(1)], card)
            })
            .collect()
    }

    pub fn status_of(&self, id: &str) -> Option<IoStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn problem(&self) -> Option<String> {
        self.problem.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// MTL ouvert en mode sûr dans ce processus.
    pub fn safe_open(&self) -> bool {
        self.safe_open.load(Ordering::Relaxed)
    }
}

fn audio_name(a: &strata_mtl::Audio) -> String {
    format!("{} ch · L{}", a.channels, a.bits)
}

/// La cadence des grains de données MXL : une par trame en entrelacé (comme les grains vidéo).
fn data_rate(v: &strata_mtl::Video) -> (u32, u32) {
    if v.interlaced {
        (v.rate.0 * 2, v.rate.1)
    } else {
        v.rate
    }
}

/// MTL a été ouvert dans ce processus (il le reste, ou ne se rouvrira qu'au redémarrage du Core).
/// Ouvrir MTL maintenant ? `opened` : il l'est déjà ; `flows` : les flux à faire tourner ; `ptp` :
/// il tient le PTP du port média (DPDK, le port PTP est un port média : ptp4l ne peut pas y
/// tourner). Sans flux ni PTP à tenir, il attend le premier flux actif ; une fois ouvert, il le
/// reste (DPDK ne s'initialise qu'une fois par processus).
pub fn should_open(opened: bool, flows: usize, ptp: bool) -> bool {
    !opened && (flows > 0 || ptp)
}

/// Un problème de MTL (texte de l'interface, en anglais) dit en français pour le journal.
pub fn problem_fr(e: &str) -> String {
    if let Some(iface) = e.strip_suffix(": give it a fixed address (System › Network › Interfaces), the kernel no longer sees it in DPDK") {
        return format!("adresse du port média {iface} manquante (DPDK) : donnez-lui une adresse fixe dans Système › Réseau › Interfaces");
    }
    if let Some(iface) = e.strip_suffix(": its PCI address is unknown") {
        return format!("port média {iface} introuvable (DPDK : adresse PCI inconnue) ; vérifiez son nom dans Système › Réseau");
    }
    if let Some(iface) = e.strip_suffix(" has no IPv4 address") {
        return format!("le port média {iface} n'a pas d'adresse IPv4");
    }
    if e.starts_with("Intel E810: its DDP package is missing") {
        return "paquet DDP de la carte Intel E810 absent (/lib/firmware/intel/ice/ddp) : installez linux-firmware".into();
    }
    if let Some(f) = e.strip_prefix("Intel E810: cannot unpack its DDP package ") {
        return format!("impossible de décompresser le paquet DDP de la carte Intel E810 ({f})");
    }
    if e.starts_with("cannot start MTL on the media ports") {
        let why = "MTL ne démarre pas sur les ports média : voir les lignes EAL et ICE_INIT du journal";
        return if e.ends_with(SAFE_RESTART) {
            format!("{why} ; le Core redémarre en mode sûr")
        } else if e.ends_with(SAFE_NEXT) {
            format!("{why} ; mode sûr au prochain redémarrage du Core")
        } else {
            why.into()
        };
    }
    if let Some(why) = e.strip_prefix("ST 2110 by MTL is not available: ") {
        return format!("MTL indisponible ({why})");
    }
    match e {
        "choose the media ports in Flows › 2110 › Settings" => "aucun port média choisi (Système › Réseau)".into(),
        "ST 2110 needs MXL (the flows are shared with the apps through it)" => "MXL manque (les flux passent par lui)".into(),
        "MTL was closed (ST 2110 turned off or its media ports changed): restart Strata Core to reopen it" => {
            "MTL fermé (ST 2110 coupé ou ports média changés) : redémarrez Strata Core".into()
        }
        _ => e.to_string(),
    }
}

/// Un problème de MTL en cause courte (le Routage, les états des flux).
pub fn problem_cause(e: &str) -> String {
    if e.ends_with("the kernel no longer sees it in DPDK") {
        "adresse du port média manquante (DPDK)".into()
    } else if e.ends_with(": its PCI address is unknown") {
        "port média introuvable (DPDK)".into()
    } else if e.ends_with(" has no IPv4 address") {
        "port média sans adresse".into()
    } else if e.starts_with("choose the media ports") {
        "aucun port média".into()
    } else {
        "MTL pas ouvert".into()
    }
}

pub fn mtl_opened() -> bool {
    OPENED.load(Ordering::Relaxed)
}

fn halt(r: Running) {
    for f in r.flows.values() {
        f.stop.store(true, Ordering::Relaxed);
    }
    for (_, f) in r.flows {
        let _ = f.thread.join();
    }
}

/// Lance le fil d'un flux.
fn spawn_flow(
    f: &FlowPlan,
    mtl: &Arc<Mtl>,
    mxl: &Arc<Mxl>,
    stop: &Arc<AtomicBool>,
    status: &Arc<Mutex<HashMap<String, IoStatus>>>,
    kick: Option<Kick>,
    senders: &[usize],
) -> Option<JoinHandle<()>> {
    let (f, mtl, mxl, stop, status) = (f.clone(), mtl.clone(), mxl.clone(), stop.clone(), status.clone());
    let senders = senders.to_vec();
    let name = format!("2110-{}", f.id);
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            let _busy = super::MediaBusy::hold();
            match (&f.kind, f.input) {
                (Kind::Video(_) | Kind::Audio(_), false) => set_sender_thread(&senders),
                _ => {
                    set_thread_nice(MEDIA_NICE);
                }
            }
            let set = |s: &dyn Fn(&mut IoStatus)| s(status.lock().unwrap_or_else(|e| e.into_inner()).entry(f.id.clone()).or_default());
            let r = match (&f.kind, f.input) {
                (Kind::Video(v), true) => receive(&f, v, &mtl, &mxl, &stop, &set),
                (Kind::Video(v), false) => send(&f, v, &mtl, &mxl, &stop, &set, kick.as_ref()),
                (Kind::Audio(a), true) => receive_audio(&f, a, &mtl, &mxl, &stop, &set),
                (Kind::Audio(a), false) => send_audio(&f, a, &mtl, &mxl, &stop, &set),
                (Kind::Data(v), true) => receive_data(&f, v, &mtl, &mxl, &stop, &set),
                (Kind::Data(v), false) => send_data(&f, v, &mtl, &mxl, &stop, &set),
            };
            if let Err(e) = r {
                tracing::warn!("flux ST 2110 {} : {e}", f.name);
                set(&|s| {
                    s.state = IoState::Error;
                    s.error = Some(e.clone());
                });
            }
        })
        .ok()
}

fn format_name(v: &strata_mtl::Video) -> String {
    let r = v.rate.0 as f64 / v.rate.1.max(1) as f64 * if v.interlaced { 2.0 } else { 1.0 };
    let r = (r * 100.0).round() / 100.0;
    format!("{}{}{}", v.height, if v.interlaced { 'i' } else { 'p' }, if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") })
}

/// Les pattes d'un flux, pour le journal (« 239.1.1.1:5004 depuis 10.0.0.5 sur le port 1 »).
fn legs_text(f: &FlowPlan) -> String {
    f.legs
        .iter()
        .map(|(port, ip, udp, src)| format!("{ip}:{udp}{} on media port {}", src.map(|s| format!(" from {s}")).unwrap_or_default(), port + 1))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn legs(f: &FlowPlan) -> Vec<Leg> {
    f.legs.iter().map(|&(port, ip, udp, source)| Leg { port, ip, udp, source }).collect()
}

/// Change l'état d'un flux.
type Setter<'a> = &'a dyn Fn(&dyn Fn(&mut IoStatus));

fn mxl_video(v: &strata_mtl::Video) -> strata_mxl::Video {
    strata_mxl::Video { width: v.width, height: v.height, rate: v.rate, interlaced: v.interlaced }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtl_opens_without_flows_only_to_hold_the_ptp_in_dpdk() {
        use super::super::NetworkRoles;
        let cfg = |io: MediaIo, ptp: &str| HardwareConfig {
            network: NetworkRoles { media_io: io, media1: "enp1s0f0np0".into(), media2: "enp1s0f1np1".into(), ptp: ptp.into(), ..Default::default() },
            ..Default::default()
        };
        let opens = |c: &HardwareConfig, flows: usize| should_open(false, flows, super::super::mtl_ptp::by_mtl(c));
        // DPDK, le PTP sur un port média (l'un ou l'autre) : ouvert au démarrage, sans flux.
        assert!(opens(&cfg(MediaIo::Dpdk, "enp1s0f0np0"), 0));
        assert!(opens(&cfg(MediaIo::Dpdk, "enp1s0f1np1"), 0));
        // Le PTP ailleurs, ou par ptp4l (Noyau, AF_XDP) : au premier flux seulement.
        for c in [cfg(MediaIo::Dpdk, "eno1"), cfg(MediaIo::Dpdk, ""), cfg(MediaIo::Kernel, "enp1s0f0np0"), cfg(MediaIo::AfXdp, "enp1s0f0np0")] {
            assert!(!opens(&c, 0), "{:?}", c.network.media_io);
            assert!(opens(&c, 1));
        }
        // Déjà ouvert : jamais rouvert (et pas fermé faute de flux).
        assert!(!should_open(true, 0, true) && !should_open(true, 3, false));
    }

    #[test]
    fn a_dpdk_port_has_one_address() {
        use super::super::ip::{IfaceIp, Mode, Wanted};
        let fixed = Wanted {
            interfaces: vec![IfaceIp { name: "enp1s0f0np0".into(), mode: Mode::Static, addresses: vec!["10.1.1.200/24".into()], ..Default::default() }],
            ..Default::default()
        };
        // Rien de donné dans les réglages du ST 2110 : l'adresse fixe de l'interface.
        assert_eq!(dpdk_address("enp1s0f0np0", "", &fixed, None).as_deref(), Some("10.1.1.200/24"));
        // L'adresse fixe d'abord (une seule adresse : celle d'avant, gardée, ne la contredit pas) ;
        // sans adresse fixe, celle d'avant.
        assert_eq!(dpdk_address("enp1s0f0np0", "10.1.1.21/24", &fixed, None).as_deref(), Some("10.1.1.200/24"));
        assert_eq!(dpdk_address("enp1s0f1np1", "10.2.1.21/24", &fixed, Some("10.2.1.5/24")).as_deref(), Some("10.2.1.21/24"));
        // Sans adresse fixe : celle du noyau, tant qu'il la voit ; sinon aucune.
        assert_eq!(dpdk_address("enp1s0f1np1", "", &fixed, Some("10.2.1.5/24")).as_deref(), Some("10.2.1.5/24"));
        assert_eq!(dpdk_address("enp1s0f1np1", "", &fixed, None), None);
        let dhcp = Wanted { interfaces: vec![IfaceIp { name: "enp1s0f1np1".into(), mode: Mode::Dhcp, ..Default::default() }], ..Default::default() };
        assert_eq!(dpdk_address("enp1s0f1np1", "", &dhcp, None), None);
        assert_eq!(media_cidr("10.1.1.200/24"), Some(("10.1.1.200".parse().unwrap(), "255.255.255.0".parse().unwrap())));
        assert_eq!(media_cidr("10.1.1.200"), Some(("10.1.1.200".parse().unwrap(), "255.255.255.0".parse().unwrap())));
        assert_eq!(media_cidr(""), None);
        assert_eq!(media_cidr("0.0.0.0/24"), None);
    }

    #[test]
    fn a_problem_of_mtl_is_said_in_french() {
        let e = no_address("enp1s0f0np0");
        assert!(problem_fr(&e).starts_with("adresse du port média enp1s0f0np0 manquante (DPDK)"));
        assert_eq!(problem_cause(&e), "adresse du port média manquante (DPDK)");
        assert!(problem_fr("enp1s0f0np0: its PCI address is unknown").contains("introuvable"));
        assert_eq!(problem_cause("whatever"), "MTL pas ouvert");
    }

    #[test]
    fn each_leg_has_its_bit_rate() {
        let t0 = Instant::now();
        let st = |a: u64, b: u64| strata_mtl::RxStats { received: 10, legs: [(10, 0), (9, 1)], bytes: [a, b], ..Default::default() };
        let mut io = IoStatus::default();
        io.count_at(st(1_000_000, 1_000_000), 2, t0);
        assert_eq!(io.legs[0].mbps, None);
        // Une seconde : 125 000 octets sur la rouge (1 Mb/s), 62 500 sur la bleue.
        io.count_at(st(1_125_000, 1_062_500), 2, t0 + Duration::from_secs(1));
        assert_eq!(io.legs[0].mbps, Some(1.0));
        assert_eq!(io.legs[1].mbps, Some(0.5));
        assert_eq!(io.mbps, Some(1.5));
        // Une lecture trop proche : le débit de la mesure d'avant reste.
        io.count_at(st(1_130_000, 1_070_000), 2, t0 + Duration::from_millis(1_100));
        assert_eq!(io.legs[1].mbps, Some(0.5));
        // Une seule patte : une seule valeur.
        let mut one = IoStatus::default();
        one.count_at(st(0, 0), 1, t0);
        one.count_at(st(250_000, 0), 1, t0 + Duration::from_secs(1));
        assert_eq!(one.legs.len(), 1);
        assert_eq!(one.legs[0].mbps, Some(2.0));
    }

    /// L'écrivain MXL, pour les essais : l'index pris pour un grain (`VideoWriter::next_index`),
    /// `now` l'index de maintenant.
    fn written(last: Option<u64>, second: bool, at: Option<u64>, now: u64) -> u64 {
        let mut i = match (at, last) {
            (Some(w), Some(l)) if w > l => w,
            (Some(w), None) => w,
            (_, Some(l)) if now <= l => l + 1,
            _ => now,
        };
        match (second, last) {
            (false, _) if i % 2 == 1 => i += 1,
            (true, Some(l)) if l % 2 == 0 && i > l => i = l + 1,
            (true, _) if i % 2 == 0 => i += 1,
            _ => {}
        }
        i
    }

    /// Reçoit `fields` trames de 1080i50 : `(seconde, horodatage RTP, complète)`, chacune arrivée
    /// `delay` ticks après son instant. Rend les index écrits et le nombre de trames sautées.
    fn receive_fields(fields: &[(bool, u64, bool)], delay: u64) -> (Vec<(bool, u64)>, u32) {
        let mut placer = Placer::new(true, (50, 1));
        let (mut last, mut out, mut late) = (None, Vec::new(), 0);
        for &(second, t, complete) in fields {
            if !complete {
                placer.lost(second);
                continue;
            }
            let now = (t + delay) / 1800;
            match placer.place(second, t as u32, (!second).then_some(t), last) {
                Place::At(at) => {
                    let i = written(last, second, at, now);
                    last = Some(i);
                    if !second {
                        placer.wrote_top(t as u32, last);
                    }
                    out.push((second, i));
                }
                Place::Late => late += 1,
                Place::Orphan => {}
            }
        }
        (out, late)
    }

    /// Chaque image écrite a ses deux trames, la paire (paire, impaire) qui se suit.
    fn whole_frames(out: &[(bool, u64)]) -> usize {
        for pair in out.chunks(2) {
            assert!(matches!(pair, [(false, a), (true, b)] if a % 2 == 0 && *b == a + 1), "{pair:?}");
        }
        out.len() / 2
    }

    #[test]
    fn every_received_frame_has_its_two_fields() {
        // 1080i50, un émetteur calé sur une trame impaire de la grille (sa phase, quelconque), des
        // trames horodatées chacune à son instant (ST 2110-20) ou toutes deux à celui de l'image
        // (PsF, et bien des émetteurs), reçues une trame et demie après : aucune sautée.
        let base = 90_000u64 * 1_700_000_000;
        for phase in [0u64, 1800, 900, 2700] {
            for same in [false, true] {
                let fields: Vec<_> = (0..200u64).map(|k| (k % 2 == 1, base + phase + if same { k / 2 * 3600 } else { k * 1800 }, true)).collect();
                let (out, late) = receive_fields(&fields, 2700);
                assert_eq!((whole_frames(&out), late), (100, 0), "phase {phase} same {same}");
                // Une image après l'autre, sans trou.
                assert!(out.chunks(2).zip(out.chunks(2).skip(1)).all(|(a, b)| b[0].1 == a[0].1 + 2));
            }
        }
    }

    #[test]
    fn a_flow_caught_on_a_bottom_field_or_after_a_lost_one_recovers() {
        let base = 90_000u64 * 1_700_000_000 + 1800;
        // Le flux pris sur une trame du bas (une fois sur deux) : laissée, la suite entière.
        let fields: Vec<_> = (1..200u64).map(|k| (k % 2 == 1, base + k * 1800, true)).collect();
        let (out, late) = receive_fields(&fields, 2700);
        assert_eq!((whole_frames(&out), late), (99, 0));
        // Une trame du haut perdue (un paquet jeté) : son image manque, pas les suivantes.
        let fields: Vec<_> = (0..200u64).map(|k| (k % 2 == 1, base + k * 1800, k != 40)).collect();
        let (out, late) = receive_fields(&fields, 2700);
        assert_eq!((whole_frames(&out), late), (99, 0));
        // Une trame du bas perdue : son image reste à moitié (les lecteurs la passent), la
        // suivante est entière.
        let fields: Vec<_> = (0..200u64).map(|k| (k % 2 == 1, base + k * 1800, k != 41)).collect();
        let (out, late) = receive_fields(&fields, 2700);
        assert_eq!((out.len(), late), (199, 0));
        assert_eq!(out[40].1 + 2, out[41].1);
    }

    /// Avec la vraie bibliothèque MXL (`STRATA_MXL_LIB=…/libmxl.so.1 cargo test … -- --ignored`) :
    /// du 1080i50 reçu en commençant par une trame du bas, avec une trame du haut perdue en
    /// route. Un lecteur ne voit que des images entières (jamais une trame vide, verte).
    #[test]
    #[ignore]
    fn interlaced_fields_make_whole_frames_in_mxl() {
        let dir = std::env::temp_dir().join(format!("strata-2110-fields-{}", std::process::id()));
        let mxl = Mxl::open_at(&dir).unwrap();
        let v = strata_mxl::Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
        let id = strata_mxl::flow_id("test/fields");
        let mut w = mxl.video_writer(id, "test", &v).unwrap();
        let r = mxl.video_reader(id).unwrap();
        let stride = strata_mxl::v210_stride(1920);
        let mut clock = RtpTime::new(90_000);
        let mut placer = Placer::new(true, w.grain_rate());
        let (mut seen, mut late) = (0, 0);
        // Les trames 1 à 120 (impaires : du bas), la 40 (du haut) perdue ; chaque image porte son
        // numéro dans ses deux trames.
        let start = w.tai_ticks(90_000);
        for k in 1..=120u64 {
            let second = k % 2 == 1;
            // Prise 30 ms avant son arrivée.
            let rtp = (start + k * 1800 - 2700) as u32;
            while w.tai_ticks(90_000) < start + k * 1800 {
                std::thread::sleep(Duration::from_millis(1));
            }
            if k == 40 {
                placer.lost(second);
                continue;
            }
            let field = vec![(k / 2) as u8 + 1; stride * 540];
            let at = if second { None } else { clock.ticks(rtp, w.tai_ticks(90_000)) };
            match placer.place(second, rtp, at, w.last_index()) {
                Place::At(at) => {
                    w.write_grain_v210_at(&field, stride, second, at).unwrap();
                    if !second {
                        placer.wrote_top(rtp, w.last_index());
                    }
                }
                Place::Late => late += 1,
                Place::Orphan => {}
            }
            if let Some((a, b)) = r.with_latest(Duration::from_secs(2), |a, b| (a[0], b.map(|b| b[0]))) {
                assert!(a != 0 && b == Some(a), "trame {k}: haut {a}, bas {b:?}");
                seen += 1;
            }
        }
        assert_eq!(late, 0);
        assert!(seen > 110, "{seen}");
        // La dernière image entière (la trame 120, du haut, attend encore celle du bas).
        assert_eq!(r.with_latest(Duration::from_secs(2), |a, _| a[0]), Some(60));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_progressive_picture_whose_place_has_passed_is_skipped() {
        let mut p = Placer::new(false, (50, 1));
        let t = 90_000u64 * 1_700_000_000;
        let Place::At(Some(i)) = p.place(false, t as u32, Some(t), None) else { panic!() };
        assert_eq!(p.place(false, 0, Some(t + 1800), Some(i)), Place::At(Some(i + 1)));
        // Sa place est passée : sautée ; plus d'une seconde en arrière : reposée.
        assert_eq!(p.place(false, 0, Some(t + 1800), Some(i + 3)), Place::Late);
        assert!(matches!(p.place(false, 0, Some(t - 90_000 * 5), Some(i + 3)), Place::At(Some(_))));
        // Sans horodatage utilisable : à la suite.
        assert_eq!(p.place(false, 0, None, Some(i + 3)), Place::At(None));
    }

    #[test]
    fn a_sender_off_the_grid_lands_one_grain_after_the_other() {
        // 1080i50 (50 trames/s, 1800 ticks à 90 kHz) : un émetteur à une demi-trame de la grille,
        // dont les horodatages bougent de ±0,2 trame. Arrondi seul, deux trames tomberaient sur la
        // même place ; avec la phase gardée, chacune a la sienne.
        let base = 90_000u64 * 1_700_000_000 + 900;
        let jitter = [0i64, 360, -360, 300, -300, 200, -200, 359, -359, 0];
        let mut grid = GrainGrid::new();
        let first = grid.index(base, 90_000, 50, 1);
        for k in 1..200u64 {
            let t = (base + k * 1800) as i64 + jitter[k as usize % jitter.len()];
            assert_eq!(grid.index(t as u64, 90_000, 50, 1), first + k, "trame {k}");
        }
        // 59,94 (1501,5 ticks par trame) : les horodatages entiers ne font pas sauter de place.
        let mut grid = GrainGrid::new();
        let start = 90_000u64 * 1_700_000_000 + 750;
        let first = grid.index(start, 90_000, 60_000, 1001);
        for k in 1..500u64 {
            assert_eq!(grid.index(start + (k * 3003) / 2, 90_000, 60_000, 1001), first + k);
        }
        // Un émetteur qui part pour de bon (sa phase a bougé d'une demi-trame) : repris.
        let mut grid = GrainGrid::new();
        let a = grid.index(base, 90_000, 50, 1);
        let mut last = a;
        for k in 1..100u64 {
            last = grid.index(base + k * 1800 + 850, 90_000, 50, 1);
        }
        assert!(last == a + 99 || last == a + 100, "{a} {last}");
    }

    #[test]
    fn a_source_gone_to_another_rate_is_noticed() {
        // 1080p50 : 1800 ticks entre deux images.
        let mut w = RateWatch::new((50, 1));
        let mut t = 1_000u32;
        let mut step = |w: &mut RateWatch, d: u32| {
            t = t.wrapping_add(d);
            w.changed(t)
        };
        // À sa cadence, avec une image perdue de temps en temps : rien.
        for k in 0..500 {
            assert!(!step(&mut w, if k % 50 == 7 { 3600 } else { 1800 }));
        }
        // Des horodatages irréguliers (un émetteur logiciel) : rien non plus.
        for k in 0..500u32 {
            assert!(!step(&mut w, [900, 2700, 4000, 1800][(k % 4) as usize]));
            assert!(!step(&mut w, 1700 + (k * 37) % 200));
        }
        assert!(!step(&mut w, 1800));
        // Passée à 25 images/s : vu au bout de 100 images de suite.
        let seen = (0..200).position(|_| step(&mut w, 3600));
        assert_eq!(seen, Some(OTHER_RATE as usize - 1));
        // En 1080i50 (50 trames/s), une source passée en 59,94.
        let mut w = RateWatch::new((50, 1));
        assert_eq!((0..200).position(|_| step(&mut w, 1501)), Some(OTHER_RATE as usize));
    }

    #[test]
    fn audio_peaks_per_channel() {
        let mut p = Peaks::new(2);
        // Gauche à −6 dBFS, droite en silence ; rien avant 100 ms.
        assert!(p.add(&[0.5, 0.0, -0.25, 0.0]).is_none());
        p.at -= Duration::from_millis(150);
        let got = p.add(&[0.1, 0.0]).unwrap();
        assert_eq!(got, vec![0.5, 0.0]);
        assert_eq!((dbfs(got[0]), dbfs(got[1]), dbfs(1.0)), (-6.0, -120.0, 0.0));
        // Repart de zéro.
        p.at -= Duration::from_millis(150);
        assert_eq!(p.add(&[0.0, 0.0]).unwrap(), vec![0.0, 0.0]);
    }

    fn sender(id: &str, source: &str) -> FlowPlan {
        FlowPlan {
            id: id.into(),
            name: Label(id.to_uppercase()),
            mxl: super::super::handover::Target::new(source.to_string()),
            input: false,
            legs: vec![(0, Ipv4Addr::new(239, 1, 1, 1), 5004, None)],
            payload_type: 96,
            kind: Kind::Video(strata_mtl::Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true }),
            pacing: strata_mtl::Pacing::Narrow,
            jpegxs: None,
            detect: false,
            ipmx: None,
            lead: Default::default(),
            tai_offset: 37,
        }
    }

    #[test]
    fn a_new_source_does_not_restart_the_sender() {
        let running = [sender("pgm", "2110/cam1"), sender("clean", "2110/clean")];
        // PGM passe de CAM 1 à la mire : gardé (pas de relance), sa source passée au fil.
        let plan = vec![sender("pgm", "pattern/bars"), sender("clean", "2110/clean")];
        assert!(running.iter().all(|r| kept(r, &plan)), "the source is not part of the identity of a flow");
        assert_eq!(retarget_plans(running.iter(), &plan), vec![("pgm".to_string(), "pattern/bars".to_string())]);
        // Une autre adresse : relancé (et rien à passer au fil d'avant).
        let mut moved = sender("pgm", "pattern/bars");
        moved.legs[0].1 = Ipv4Addr::new(239, 1, 1, 2);
        assert!(!kept(&running[0], &[moved.clone()]));
        assert!(retarget_plans(running.iter(), &[moved]).is_empty());
        // Un flux reçu n'a pas de source à changer.
        let rx = FlowPlan { input: true, ..sender("cam", "2110/cam") };
        assert!(retarget_plans([rx].iter(), &[FlowPlan { input: true, ..sender("cam", "x") }]).is_empty());
    }

    /// Une sortie allumée ou coupée change l'avance commune, un nouveau nom change le flux : aucun
    /// des deux ne coupe ceux qui partent.
    #[test]
    fn neither_the_lead_nor_the_name_restarts_a_flow() {
        let run = sender("pgm", "2110/cam1");
        let mut plan = sender("pgm", "2110/cam1");
        plan.lead = super::super::handover::Target::new(Lead { ns: 40_000_000, video_rate: Some((50, 1, 2)) });
        plan.name = Label("Antenne".into());
        assert!(kept(&run, &[plan.clone()]));
        plan.payload_type = 97;
        assert!(!kept(&run, &[plan]));
    }

    #[test]
    fn ancillary_grains_follow_the_picture() {
        // La même cadence : le même grain.
        assert_eq!(source_grains(1000, (50, 1), (50, 1)), 1000..1001);
        // Une source à 25 dans un flux à 50 : un grain sur deux ; à 50 dans 25 : deux par image.
        assert_eq!(source_grains(1000, (50, 1), (25, 1)), 500..501);
        assert!(source_grains(1001, (50, 1), (25, 1)).is_empty());
        assert_eq!(source_grains(500, (25, 1), (50, 1)), 1000..1002);
        // 59,94 dans 50 : aucun grain perdu ni répété.
        let all: Vec<u64> = (0..5000).flat_map(|w| source_grains(w, (50, 1), (60_000, 1001))).collect();
        assert!(all.windows(2).all(|p| p[1] == p[0] + 1));
    }

    #[test]
    fn one_software_send_thread_per_hd_video() {
        use super::super::capacity::video_mbps;
        assert_eq!(quota_for(0.0), 0, "rien d'envoyé : le réglage de MTL");
        let i50 = video_mbps(1920, 1080, (25, 1));
        let p50 = video_mbps(1920, 1080, (50, 1));
        // Deux 1080i50 ne tiennent pas sur un fil ; un 1080p50 tient seul sur le sien.
        assert!(2.0 * i50 > quota_for(i50) as f64 && i50 <= quota_for(i50) as f64);
        assert!(p50 <= quota_for(p50) as f64 && 2.0 * i50 <= quota_for(p50) as f64);
    }

    #[test]
    fn rtp_time_to_tai() {
        let now = 90_000u64 * 1_000_000_000;
        // Pris 30 ms avant maintenant.
        let mut c = RtpTime::new(90_000);
        assert_eq!(c.ticks((now - 2_700) as u32, now), Some(now - 2_700));
        // 37 s de décalage (TAI et UTC) : appris, puis retiré.
        let mut c = RtpTime::new(90_000);
        let shifted = now + 37 * 90_000 - 2_700;
        assert_eq!(c.ticks(shifted as u32, now), Some(now - 2_700));
        assert_eq!(c.ticks((shifted + 1_800) as u32, now + 1_800), Some(now - 900));
        // Une autre horloge (0,3 s d'écart) : posé à l'arrivée.
        let mut c = RtpTime::new(48_000);
        assert_eq!(c.ticks((now / 2 - 14_400) as u32, now / 2), None);
        // Un horodatage isolé hors fenêtre ne fait pas oublier le décalage appris.
        let mut c = RtpTime::new(90_000);
        assert_eq!(c.ticks(shifted as u32, now), Some(now - 2_700));
        assert_eq!(c.ticks((shifted + 90_000) as u32, now), None);
        assert_eq!(c.ticks((shifted + 1_800) as u32, now + 1_800), Some(now - 900));
    }

    /// L'époque de MTL la plus proche d'un instant (`st_tai_to_nearest_epoch`).
    fn nearest_epoch(t: u64, num: u64, den: u64) -> u64 {
        let d = 1_000_000_000u128 * den as u128;
        ((t as u128 * num as u128 + d / 2) / d) as u64
    }

    /// Les créneaux d'envoi : toujours le suivant, sur la grille de MTL, jamais en arrière ; un
    /// retard saute des créneaux (sans rafale), l'heure revenue en arrière recale.
    #[test]
    fn sent_pictures_follow_the_mtl_epochs() {
        for (num, den, step) in [(50u64, 1u64, 1u64), (60_000, 1001, 1), (50, 1, 2), (60_000, 1001, 2), (30_000, 1001, 1)] {
            let mut s = Slots::new(num, den, step);
            let ft = 1_000_000_000 * den / num;
            let mut now = 1_700_000_037_000_000_000u64;
            let mut prev: Option<u64> = None;
            for _ in 0..500 {
                let e = s.take(now, ft);
                // Sur la grille : MTL la met à cette époque, l'horodatage RTP en sort exact.
                assert_eq!(nearest_epoch(s.at(e), num, den), e);
                assert_eq!(e % step, 0, "a top field on an even epoch");
                assert!(s.at(e) >= now + ft, "handed to MTL a field before its epoch");
                if let Some(p) = prev {
                    assert_eq!(e, p + step, "always the next one");
                }
                prev = Some(e);
                // L'envoi suit l'horloge : une image (deux trames) plus tard.
                now = s.at(e) - ft;
            }
            assert_eq!((s.missed, s.resyncs), (0, 0));
            // 100 ms de retard : les créneaux passés sont sautés, le suivant est à l'heure.
            let e0 = prev.unwrap() + step;
            now += 100_000_000;
            let e = s.take(now, ft);
            assert!(e > e0 && s.at(e) >= now + ft && s.at(e) < now + ft + step * ft + ft);
            assert_eq!(s.missed, (e - e0) / step);
            // L'heure revenue en arrière de 5 s : recalé, une fois.
            let e2 = s.take(now - 5_000_000_000, ft);
            assert!(e2 < e && s.resyncs == 1);
        }
    }

    /// L'avance du contenu sur l'envoi : 80 ms et le décalage TAI − UTC, en images entières (en
    /// entrelacé, un nombre pair de trames : la trame du haut reste en haut).
    #[test]
    fn the_lead_is_whole_pictures() {
        let ns = 37_080_000_000i64;
        assert_eq!(lead_units(ns, 50, 1, 1), 1854);
        assert_eq!(lead_units(ns, 50, 1, 2), 1854);
        assert_eq!(lead_units(ns, 25, 1, 1), 927);
        // 59,94 : 2222,6 images → 2223 ; en trames entrelacées, pair.
        assert_eq!(lead_units(ns, 60_000, 1001, 1), 2223);
        assert_eq!(lead_units(ns, 60_000, 1001, 2) % 2, 0);
        // Le son : à l'échantillon.
        assert_eq!(lead_units(ns, 48_000, 1, 1), 1_779_840);
        assert_eq!(lead_units(80_000_000, 48_000, 1, 1), 3_840);
    }

    /// Le son part avec la même avance que l'image, aux cadences 1001 aussi.
    #[test]
    fn audio_and_video_leads_match() {
        let ns = 37_080_000_000i64;
        for (num, den, step) in [(50, 1, 1), (50, 1, 2), (60_000, 1001, 1), (60_000, 1001, 2), (24_000, 1001, 1), (30_000, 1001, 1)] {
            let video_s = lead_units(ns, num, den, step) as f64 * den as f64 / num as f64;
            let audio_s = audio_lead(ns, Some((num, den, step))) as f64 / 48_000.0;
            assert!((video_s - audio_s).abs() < 21e-6, "{num}/{den}: {video_s} vs {audio_s}");
        }
        // Sans cadence unique : exacte.
        assert_eq!(audio_lead(ns, None), 1_779_840);
    }

    #[test]
    fn frames_are_handed_two_periods_ahead_or_more() {
        // 50p : marge 40 ms (2 périodes), remise 50 ms (2,5) ; 59,94 : 2 et 2,5 périodes.
        assert_eq!(hand_ahead(20_000_000), (40_000_000, 50_000_000));
        // L'avance du contenu : marge + trois images ; le contenu lu trois images derrière.
        assert_eq!(content_lead_ns(&[]), 80_000_000);
        assert_eq!(content_lead_ns(&[(50, 1, 1)]), 100_000_000);
        assert_eq!(content_lead_ns(&[(50, 1, 2)]), 160_000_000);
        assert_eq!(content_lead_ns(&[(25, 1, 1)]), 160_000_000);
        assert_eq!(content_lead_ns(&[(50, 1, 1), (25, 1, 1)]), 160_000_000);
        for &(num, den, step) in &[(50u64, 1u64, 1u64), (50, 1, 2), (25, 1, 1), (60000, 1001, 1), (60000, 1001, 2), (30000, 1001, 1), (24000, 1001, 1)] {
            let grain = 1_000_000_000 * den / num;
            let lead = lead_units(content_lead_ns(&[(num, den, step)]) as i64, num, den, step) as u64;
            let margin = hand_ahead(grain).0.div_ceil(grain);
            assert!(lead >= margin + 3 * step, "{num}/{den} ×{step}: {lead} grains");
            assert!(content_lead_ns(&[(num, den, step)]) < 200_000_000, "MXL keeps 200 ms");
        }
        assert_eq!(hand_ahead(16_683_350), (33_366_700, 41_708_375));
        // 25p : plafonnées (le contenu doit rester en avance de la remise).
        assert_eq!(hand_ahead(40_000_000), (40_000_000, 50_000_000));
        // Le son, des blocs de 10 ms : 20 et 25 ms.
        assert_eq!(hand_ahead(10_000_000), (20_000_000, 25_000_000));
    }

    #[test]
    fn mtl_and_senders_get_isolated_cores() {
        assert_eq!(parse_cpu_list(" 2-4,7\n"), vec![2, 3, 4, 7]);
        assert_eq!(parse_cpu_list(""), Vec::<usize>::new());
        assert_eq!(cpu_plan(&[], None), Cpus::default());
        assert_eq!(cpu_plan(&[3], None), Cpus { mtl: Some("3".into()), senders: vec![] });
        assert_eq!(cpu_plan(&[2, 3, 4, 5], None), Cpus { mtl: Some("2,3".into()), senders: vec![4, 5] });
        assert_eq!(cpu_plan(&[2, 3, 4], None), Cpus { mtl: Some("2,3".into()), senders: vec![4] });
        assert_eq!(cpu_plan(&[2, 3, 4], Some("2")), Cpus { mtl: Some("2".into()), senders: vec![3, 4] });
    }

    /// Ce qui part quand l'image du créneau n'est pas là : une image plus ancienne arrivée depuis
    /// la dernière envoyée, jamais une plus récente que le créneau, jamais en arrière.
    #[test]
    fn a_late_source_never_makes_the_picture_jump() {
        // Progressif : la source a 2 images de retard (tête 98, créneau 100, dernière envoyée 97).
        assert_eq!(fallbacks(complete_top(98, 1), 100, Some(97), 1), vec![98]);
        // Rien de neuf depuis la dernière : on la répète (pas de candidat).
        assert!(fallbacks(complete_top(97, 1), 100, Some(97), 1).is_empty());
        // La tête au-delà du créneau, mais l'image du créneau manque (sautée par l'écrivain) :
        // celles d'avant elle seulement.
        assert_eq!(fallbacks(complete_top(103, 1), 100, Some(97), 1), vec![99, 98]);
        // Au départ : quatre au plus.
        assert_eq!(fallbacks(complete_top(98, 1), 100, None, 1), vec![98, 97, 96, 95]);
        // Entrelacé : des images entières (premier grain pair).
        assert_eq!(complete_top(101, 2), Some(100));
        assert_eq!(complete_top(100, 2), Some(98));
        assert_eq!(fallbacks(complete_top(101, 2), 104, Some(96), 2), vec![100, 98]);
        assert_eq!(fallbacks(complete_top(1, 2), 4, None, 2), vec![0]);
    }

    /// Les files de la carte : une par patte de flux. Avant, 16 au plus par port : un receveur
    /// complet (vidéo, deux sons, ANC) en prend 4, le cinquième ne s'ouvrait plus.
    #[test]
    fn the_card_queues_follow_the_flows() {
        let flow = |id: &str, dir: Direction, essence: Essence, n: u8| super::super::Flow {
            id: id.into(),
            name: id.into(),
            group: id.split('-').next().unwrap().into(),
            direction: dir,
            essence,
            red: format!("239.1.{n}.1:5004").parse().unwrap(),
            blue: Some(format!("239.2.{n}.1:5004").parse().unwrap()),
            ..Default::default()
        };
        let mut cfg = HardwareConfig::default();
        cfg.network.media_mode = MediaMode::Redundant;
        let mut n = 0u8;
        for r in 0..8 {
            for (e, what) in [(Essence::Video, "v"), (Essence::Audio, "a1"), (Essence::Audio, "a2"), (Essence::Data, "anc")] {
                n += 1;
                cfg.flows.push(flow(&format!("rx{r}-{what}"), Direction::Input, e, n));
            }
        }
        let need = queue_needs(&cfg);
        // 2022-7 : chaque patte sur son port.
        assert_eq!(need, [Queues { tx: 0, rx: 32 }, Queues { tx: 0, rx: 32 }]);
        let q = queues_for(MediaIo::Dpdk, need[0], None);
        assert!(q.rx >= 32 + 16 && q.rx <= DPDK_MAX_QUEUES);
        // Huit receveurs complets ouverts, et encore de la place.
        let c = port_capacity(Some(q), need[0], None);
        assert_eq!(c.receivers_left, Some((q.rx - 32) / 4));
        assert!(!c.restart);
        // AF_XDP : les canaux de la carte décident (une paire gardée pour l'envoi du système).
        let x = queues_for(MediaIo::AfXdp, need[0], Some(24));
        assert_eq!(x, Queues { tx: 23, rx: 24 });
        let c = port_capacity(Some(x), need[0], None);
        assert!(c.restart && c.receivers_left == Some(0), "more legs than the card has queues: said, not silent");
        // La carte qui en a donné moins que demandé : sa limite compte.
        let c = port_capacity(Some(q), Queues { tx: 0, rx: 20 }, Some(Queues { tx: 0, rx: 24 }));
        assert_eq!(c.receivers_left, Some(1));
        // Socket du noyau : pas de plafond de files.
        assert_eq!(port_capacity(None, need[0], None).receivers_left, None);
        // Une ANC coupée ne prend pas de file.
        cfg.flows.iter_mut().filter(|f| f.essence == Essence::Data).for_each(|f| f.unused = true);
        assert_eq!(queue_needs(&cfg)[0].rx, 24);
    }
}
