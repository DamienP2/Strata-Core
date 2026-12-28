//! Le service `strata-core` : le socle d'un serveur Strata.
//!
//! Aujourd'hui : le cockpit (les applis actives de ce serveur), les comptes et les sessions, le SSO,
//! les groupes, les préférences des utilisateurs, la Bibliothèque, le lancement des applis et le
//! relais vers elles, l'interface web embarquée. À venir (brief) : installer une appli, matériel,
//! santé, mises à jour, plusieurs serveurs.
pub mod access;
pub mod ai;
pub mod alerts;
pub mod api;
pub mod appconf;
pub mod appguard;
pub mod appports;
pub mod apps;
pub mod appsend;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod behalf;
pub mod cached;
pub mod catalog;
pub mod changes;
pub mod cli;
pub mod cluster;
pub mod cmd;
pub mod config;
pub mod control;
pub mod dests;
pub mod disks;
pub mod features;
pub mod flows;
pub mod fullness;
pub mod gate;
pub mod groups;
pub mod guard;
pub mod hardware;
pub mod health;
pub mod inputs;
pub mod install;
pub mod lines;
pub mod loadtest;
pub mod logs;
pub mod manage;
pub mod mos;
pub mod mounts;
pub mod nmos;
pub mod patterns;
pub mod prefs;
pub mod presence;
pub mod profiles;
pub mod recette;
pub mod relay;
pub mod resources;
pub mod revs;
pub mod server;
pub mod snmp;
pub mod sources;
pub mod sources_api;
pub mod sso;
pub mod state;
pub mod stations;
pub mod storage;
pub mod storagespeed;
pub mod storehealth;
pub mod streams;
pub mod studios;
pub mod supervisor;
pub mod sysfiles;
pub mod sysupdate;
pub mod tls;
pub mod updates;
pub mod users;
pub mod web;

use axum::Router;
use std::{net::SocketAddr, path::PathBuf};
use tower_http::services::ServeDir;

use state::Shared;

/// L'adresse d'écoute par défaut.
pub const DEFAULT_BIND: &str = "0.0.0.0:8080";

/// Le routeur complet : d'abord le relais (une requête pour `<appli>.<serveur>` part vers l'appli),
/// puis l'API et l'interface du Core (embarquée, ou `web_dir`).
pub fn app(s: Shared, web_dir: Option<PathBuf>) -> Router {
    let router = api::router();
    let router = match web_dir {
        Some(dir) => router.fallback_service(ServeDir::new(&dir).fallback(tower_http::services::ServeFile::new(dir.join("index.html")))),
        None => router.fallback(web::embedded),
    };
    router
        .layer(axum::middleware::from_fn_with_state(s.clone(), audit::track))
        .layer(axum::middleware::from_fn_with_state(s.clone(), revs::track))
        .layer(axum::middleware::from_fn_with_state(s.clone(), guard::csrf))
        .layer(axum::middleware::from_fn(guard::every_answer))
        .layer(axum::middleware::from_fn_with_state(s.clone(), auth::refresh_cookie))
        .layer(axum::middleware::from_fn_with_state(s.clone(), relay::relay))
        .layer(axum::middleware::from_fn_with_state(s.clone(), tls::redirect))
        .with_state(s)
}

/// Le dossier des données d'un lancement à la main (celui du service : /var/lib/strata-core).
pub fn user_data_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "Strata", "Strata Core").map(|d| d.data_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("data"))
}

pub const SERVICE_DATA_DIR: &str = "/var/lib/strata-core";

/// Le dossier du service installé s'il existe, sinon celui de l'utilisateur (commandes `user`, `app`).
pub fn cli_data_dir(given: Option<PathBuf>) -> PathBuf {
    given.unwrap_or_else(|| {
        let svc = PathBuf::from(SERVICE_DATA_DIR);
        if svc.join("config.json").exists() {
            svc
        } else {
            user_data_dir()
        }
    })
}

/// Le code de sortie d'un redémarrage sous systemd : le service (`Restart=always`) relance un
/// processus neuf. Relancé à sa propre place (`exec`), le Core garderait les descripteurs ouverts
/// par DPDK (VFIO, hugepages) : MTL ne s'ouvrirait plus, le port resterait pris.
pub const RESTART_EXIT: i32 = 75;

/// Le temps laissé à l'arrêt (connexions ouvertes, applis, flux, MTL) : au-delà, le processus
/// sort de force, pour que le service reparte quand même.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(20);

/// Comment le service s'est arrêté.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Ending {
    Stop,
    /// Un administrateur a demandé un redémarrage : le programme se relance.
    Restart,
}

/// Les fichiers temporaires laissés par un arrêt brutal (archives reçues, applis à moitié déballées) :
/// rien ne les reprend, et ils pèsent lourd.
fn sweep_leftovers(data_dir: &std::path::Path) {
    for (dir, starts) in [("", &[".core-"][..]), ("apps", &[".staging-", ".download-", ".upload-"][..]), ("backups", &[".upload-", ".strata-"][..])] {
        for e in std::fs::read_dir(data_dir.join(dir)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !starts.iter().any(|s| name.starts_with(s)) {
                continue;
            }
            let _ = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
        }
    }
}

/// Sert jusqu'à Ctrl-C, SIGTERM ou une demande de redémarrage.
pub async fn serve(bind: Option<SocketAddr>, data_dir: PathBuf, web_dir: Option<PathBuf>) -> anyhow::Result<Ending> {
    std::fs::create_dir_all(&data_dir)?;
    // Une restauration préparée avant le redémarrage : en place avant de rien lire.
    backup::apply_pending(&data_dir);
    sweep_leftovers(&data_dir);
    boot_guard(&data_dir);
    let s = state::AppState::new(data_dir.clone());
    // Un flux ST 2110 envoyé dont la source change de format : les réglages sont revus aussitôt
    // (le flux suit sa source), sans attendre le gardien.
    {
        let weak = std::sync::Arc::downgrade(&s);
        s.st2110.set_kick(std::sync::Arc::new(move || {
            if let Some(s) = weak.upgrade() {
                hardware::reconcile_soon(&s);
            }
        }));
    }
    let bind = bind.or(s.config.load().bind).unwrap_or(DEFAULT_BIND.parse()?);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!("Strata Core {} sur http://{bind} (données : {})", strata_core::VERSION, data_dir.display());
    if s.auth.needs_setup() {
        tracing::warn!(
            "aucun utilisateur : ouvrir http://localhost:{}/ sur cette machine pour créer le compte administrateur, ou lancer `strata-core user add admin`",
            bind.port()
        );
    }
    serve_on(s, listener, web_dir).await
}

/// Le Core a planté plusieurs fois de suite au démarrage : il démarre sans MXL ni MTL
/// (bibliothèques natives), pour qu'on garde la main.
static SAFE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn safe_mode() -> bool {
    SAFE_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Le compte des démarrages ratés (`health/boot.json`).
static BOOT_COUNT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Un arrêt voulu (arrêt, redémarrage demandé, mise à jour) n'est pas un démarrage raté : le compte
/// repart à zéro, même si le Core n'a pas tourné une minute (plusieurs redémarrages de suite ne
/// le mettent pas en mode sans échec).
fn clean_stop() {
    health::stopped();
    if let Some(p) = BOOT_COUNT.get() {
        let _ = strata_core::files::write_atomic(p, b"0", false);
    }
}

/// Les démarrages ratés de suite (le Core mort en moins d'une minute) : au 4e, mode sans échec.
/// Le compte repart à zéro après une minute de marche, ou à un arrêt voulu.
fn boot_guard(data_dir: &std::path::Path) {
    let path = data_dir.join("health").join("boot.json");
    let _ = BOOT_COUNT.set(path.clone());
    let quick = std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0) + 1;
    let _ = std::fs::create_dir_all(data_dir.join("health"));
    let _ = strata_core::files::write_atomic(&path, quick.to_string().as_bytes(), false);
    if quick > 3 {
        SAFE_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
        tracing::error!("le Core s'est arrêté {} fois de suite au démarrage : mode sans échec, MXL et MTL ne sont pas chargés", quick - 1);
    }
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        let _ = strata_core::files::write_atomic(&path, b"0", false);
    });
}

/// Essaie une bibliothèque native dans un processus à part (`strata-core lib-probe <mxl|mtl>`) :
/// une bibliothèque qui plante (instruction que ce processeur n'a pas…) ne fait pas tomber le Core.
fn probe(lib: &str) -> Result<(), String> {
    use std::os::unix::process::ExitStatusExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Seulement le vrai programme (un binaire de test ne connaît pas `lib-probe`).
    if !exe.file_name().is_some_and(|n| n.to_string_lossy().starts_with("strata-core")) {
        return Ok(());
    }
    let mut child = std::process::Command::new(exe)
        .args(["lib-probe", lib])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            // Pas trouvée, ou refusée : la vraie erreur vient au chargement.
            Ok(Some(st)) if st.code().is_some() => return Ok(()),
            Ok(Some(st)) => {
                return Err(format!(
                    "{lib} crashes on this server (signal {}): run the installer again and choose Update, or send the journal",
                    st.signal().unwrap_or(0)
                ))
            }
            Ok(None) if start.elapsed() > std::time::Duration::from_secs(30) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{lib} does not load (no answer in 30 s)"));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// `strata-core lib-probe` : charge la bibliothèque et rend la main.
pub fn lib_probe(lib: &str) -> anyhow::Result<()> {
    match lib {
        "mxl" => strata_mxl::Mxl::open().map(|_| ()).map_err(|e| anyhow::anyhow!(e)),
        "mtl" => strata_mtl::load().map(|_| ()).map_err(|e| anyhow::anyhow!(e)),
        _ => Err(anyhow::anyhow!("mxl or mtl")),
    }
}

/// Ouvre MXL sur le domaine du serveur, préparé d'abord : `options.json` y règle l'historique des
/// flux à 500 ms (`strata_mxl::HISTORY_MS`), ce qu'il faut à la synchro d'image des sorties à
/// 25 et 30 images/s. Les flux créés avant gardent leur taille : ceux qui n'ont plus d'écrivain
/// sont effacés (ils seront recréés à la bonne), les autres le seront à la relance de leur
/// écrivain.
fn open_mxl_domain() -> Result<strata_mxl::Mxl, String> {
    let domain = strata_mxl::domain();
    let prepared = strata_mxl::prepare_domain(&domain);
    if let Err(e) = &prepared {
        tracing::warn!("MXL : {e} ; les flux gardent l'historique déjà réglé pour ce domaine");
    }
    let mxl = strata_mxl::Mxl::open()?;
    if prepared.is_ok_and(|p| p.changed) {
        mxl.collect();
        tracing::info!(
            "MXL : historique des flux réglé à {} ms dans {}/options.json ; les flux laissés sans écrivain sont retirés",
            mxl.history_ns() / 1_000_000,
            domain.display()
        );
    }
    let ms = mxl.history_ns() / 1_000_000;
    if ms < strata_mxl::HISTORY_MS {
        tracing::warn!(
            "MXL : les flux de {} ne gardent que {ms} ms ; les sorties à 25 et 30 images par seconde en demandent {} pour rester fluides",
            domain.display(),
            strata_mxl::HISTORY_MS
        );
    }
    if let Some((total, free)) = space_of(&domain) {
        if let Some(w) = shm_warning(total, free, mxl.history_ns()) {
            tracing::warn!("MXL : {} ({}) : {w}", domain.display(), "shared memory");
        }
    }
    Ok(mxl)
}

/// La taille et la place libre (octets) du système de fichiers de `path`.
fn space_of(path: &std::path::Path) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY : `st` est rempli par statvfs ; le chemin est une chaîne C valide.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some((st.f_blocks as u64 * st.f_frsize as u64, st.f_bavail as u64 * st.f_frsize as u64))
}

/// La mémoire partagée trop petite pour l'historique des flux : ce qu'il faut dire. Un flux
/// 1080p50 en v210 pèse 11 Mo par image (25 images en 500 ms : 138 Mo), un 2160p50 quatre fois
/// plus ; en dessous de huit flux 1080p50 de place (ou de deux, libres), les flux finiront par ne
/// plus s'ouvrir.
fn shm_warning(total: u64, free: u64, history_ns: u64) -> Option<String> {
    // Un flux 1080p50 : 5120 octets par ligne × 1080 lignes × 50 images/s × l'historique.
    let flow = 5120u64 * 1080 * 50 * history_ns / 1_000_000_000;
    let mb = |b: u64| b / 1_000_000;
    (total < 8 * flow || free < 2 * flow).then(|| {
        format!(
            "{} MB in all, {} MB free; each flow keeps {} ms of pictures ({} MB in 1080p50, {} MB in 2160p50): enlarge /dev/shm (tmpfs size=) or flows will fail to open",
            mb(total),
            mb(free),
            history_ns / 1_000_000,
            mb(flow),
            mb(4 * flow)
        )
    })
}

/// MXL : les entrées deviennent des flux MXL que les applis lisent (sinon, le partage
/// `strata-share`).
async fn open_mxl(s: &Shared) {
    if s.mxl.get().is_some() {
        return;
    }
    if safe_mode() {
        let why = "safe mode: the Core stopped several times at start".to_string();
        let _ = s.mtl.set(Err(why.clone()));
        let _ = s.mxl.set(Err(why));
        return;
    }
    let r = match tokio::task::spawn_blocking(|| probe("mxl")).await.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(()) => tokio::task::spawn_blocking(open_mxl_domain).await.unwrap_or_else(|e| Err(e.to_string())),
        Err(e) => Err(e),
    };
    match &r {
        Ok(m) => tracing::info!("MXL {} sur {} ({})", m.version, m.domain().display(), m.library.display()),
        Err(e) => tracing::info!("pas de MXL ({e}) : les entrées sont partagées par strata-share"),
    }
    let r = r.map(std::sync::Arc::new);
    // La mémoire du Core verrouillée (les fils de cadence n'attendent pas une page partie sur le
    // disque d'échange), et le témoin de la machine (retard des réveils, temps volé, pente de
    // l'heure).
    hardware::rt::lock_memory();
    hardware::fluidity::start_witness();
    // MTL (ST 2110 sur les ports média), qui passe par MXL.
    let mtl = match tokio::task::spawn_blocking(|| probe("mtl")).await.unwrap_or_else(|e| Err(e.to_string())) {
        Ok(()) => tokio::task::spawn_blocking(strata_mtl::load).await.unwrap_or_else(|e| Err(e.to_string())),
        Err(e) => Err(e),
    };
    match &mtl {
        Ok(p) => {
            tracing::info!("MTL chargé ({})", p.display());
            // Le greffon JPEG XS (ST 2110-22), s'il est posé avec MTL : inscrit avant son ouverture.
            if let Some(plugin) = strata_mtl::register_plugins(p, &s.data_dir) {
                tracing::info!("module JPEG XS : {}", plugin.display());
            }
        }
        Err(e) => tracing::info!("pas de MTL ({e}) : les flux ST 2110 sont seulement réglés, ni reçus ni envoyés par le Core"),
    }
    let _ = s.mtl.set(mtl);
    s.captures.set_mxl(r.as_ref().ok().cloned());
    s.playouts.set_mxl(r.as_ref().ok().cloned());
    let _ = s.mxl.set(r);
}

/// Sert sur une écoute HTTP déjà ouverte (et en HTTPS si les réglages le demandent).
pub async fn serve_on(s: Shared, listener: tokio::net::TcpListener, web_dir: Option<PathBuf>) -> anyhow::Result<Ending> {
    let addr = listener.local_addr()?;
    s.set_core_port(addr.port());
    let router = app(s.clone(), web_dir);
    s.tls.set_router(router.clone(), addr);
    tls::apply(&s).await;
    // Les applis actives : lancées maintenant, puis tenues en accord avec la Bibliothèque. Le
    // certificat fait par Strata : renouvelé quand il le faut. Ce qu'une exécution précédente tuée
    // net a laissé des applis est arrêté d'abord.
    supervisor::reap_orphans(&s.data_dir).await;
    // Les réservations des destinations, reportées une fois sur les destinations elles-mêmes.
    dests::migrate(&s);
    flows::migrate(&s);
    // Les entrées NDI dont on se sert, choisies une fois.
    hardware::ndi_in::migrate(&s.data_dir);
    apps::reconcile(&s).await;
    appports::reconcile(&s).await;
    open_mxl(&s).await;
    reconcile_inputs(&s).await;
    resources::start(&s);
    // Les sources actives du réseau (NDI, AES67) reçues en permanence ; ce que prend chacune.
    sources::keep_active(&s);
    alerts::start(&s);
    revs::start(&s);
    presence::start(&s);
    appconf::migrate_sources(&s);
    hardware::start_ptp_sampler(&s);
    snmp::apply(&s).await;
    mos::apply(&s).await;
    mos::start(&s);
    nmos::apply(&s).await;
    cluster::start(&s);
    gate::start(&s);
    backup::start(&s);
    storehealth::start(&s);
    sysupdate::start(&s);
    let keeper = {
        let s = s.clone();
        tokio::spawn(async move {
            let mut tls_at = std::time::Instant::now();
            // La convention multicast du plugin qui la tient : relue toutes les 30 s (et dès qu'il
            // prévient), la première fois au premier tour.
            let mut conv_at: Option<std::time::Instant> = None;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                // Chaque tâche à part : une panique dans l'une est notée, et le gardien continue
                // (sinon les applis, les entrées et le certificat ne seraient plus tenus).
                let s2 = s.clone();
                step("apps", async move {
                    apps::reconcile(&s2).await;
                    appports::reconcile(&s2).await;
                })
                .await;
                let s2 = s.clone();
                step("inputs", async move { reconcile_inputs(&s2).await }).await;
                let s2 = s.clone();
                step("nmos", async move { nmos::apply(&s2).await }).await;
                let s3 = s.clone();
                let _ = tokio::task::spawn_blocking(move || hardware::sap::apply(&s3)).await;
                let s2 = s.clone();
                let _ = tokio::task::spawn_blocking(move || s2.previews.sweep()).await;
                // La recherche quotidienne à part : sans internet, ses délais ne figent pas ce
                // gardien.
                let s2 = s.clone();
                tokio::spawn(async move { updates::tick(&s2).await });
                if conv_at.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(30)) {
                    conv_at = Some(std::time::Instant::now());
                    let s2 = s.clone();
                    step("convention", async move { hardware::convention::sync(&s2).await }).await;
                }
                // Le certificat fait par Strata : revu toutes les 12 h (à l'horloge, pas au compte
                // des tours).
                if tls_at.elapsed() >= std::time::Duration::from_secs(12 * 3600) {
                    tls_at = std::time::Instant::now();
                    let s2 = s.clone();
                    step("tls", async move { tls::apply(&s2).await }).await;
                }
            }
        })
    };
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(stop(s.clone())).await?;
    keeper.abort();
    s.gates.stop_all();
    s.app_ports.stop_all();
    s.supervisor.stop_all().await;
    let s2 = s.clone();
    let _ = tokio::task::spawn_blocking(move || nmos::stop(&s2)).await;
    let s2 = s.clone();
    let _ = tokio::task::spawn_blocking(move || hardware::sap::stop(&s2)).await;
    // Les entrées après les applis qui les lisent.
    let s2 = s.clone();
    let _ = tokio::task::spawn_blocking(move || {
        hardware::stop_reconciling(&s2);
        s2.streams.stop_all();
        s2.patterns.stop_all();
        s2.st2110.stop_all();
        s2.playouts.stop_all();
        s2.ndi_outputs.stop_all();
        s2.ondemand.stop_all();
        s2.captures.stop_all();
    })
    .await;
    // Un arrêt voulu : pas un plantage au prochain démarrage.
    clean_stop();
    s.auth.flush_sessions();
    let ending = if s.restart_asked() { Ending::Restart } else { Ending::Stop };
    tracing::info!("{}", if ending == Ending::Restart { "arrêté, redémarrage" } else { "arrêté" });
    Ok(ending)
}

/// Une tâche du gardien, à part : sa panique est notée au lieu d'arrêter le gardien.
async fn step(name: &str, f: impl std::future::Future<Output = ()> + Send + 'static) {
    if let Err(e) = tokio::spawn(f).await {
        if e.is_panic() {
            tracing::error!("la tâche de garde {name} a paniqué : {e}");
        }
    }
}

/// Les entrées SDI captées, en accord avec les réglages et les cartes présentes.
async fn reconcile_inputs(s: &Shared) {
    let s = s.clone();
    let _ = tokio::task::spawn_blocking(move || hardware::reconcile_inputs(&s)).await;
}

async fn stop(s: Shared) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    // Un redémarrage demandé avant que l'arrêt ne l'attende (MTL qui passe en mode sûr au
    // premier tour) : pris tout de suite.
    let restart = s.restart_signal.notified();
    tokio::pin!(restart);
    restart.as_mut().enable();
    if !s.restart_asked() {
        tokio::select! {
            _ = ctrl_c => {},
            _ = term => {},
            _ = restart => {},
        }
    }
    // Les flux d'événements ouverts par les pages : fermés, sinon l'arrêt les attendrait.
    s.revs.close();
    // Un arrêt qui ne finit pas (une connexion gardée ouverte par un navigateur, une appli ou un
    // pilote qui ne rend pas la main) : sortie forcée, le service repart. Sous systemd seulement
    // (hors service, rien ne le relancerait).
    if std::env::var_os("INVOCATION_ID").is_none() {
        return;
    }
    let restart = s.restart_asked();
    std::thread::spawn(move || {
        std::thread::sleep(STOP_GRACE);
        eprintln!("strata-core: the stop took more than {} s, forced exit", STOP_GRACE.as_secs());
        clean_stop();
        std::process::exit(if restart { RESTART_EXIT } else { 1 });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_shared_memory_is_said() {
        let gb = 1_000_000_000u64;
        // 500 ms : 138 Mo par flux 1080p50. 64 Go dont 60 libres : rien à dire.
        assert_eq!(shm_warning(64 * gb, 60 * gb, 500_000_000), None);
        // 512 Mo en tout (un conteneur) : dit, avec les chiffres.
        let w = shm_warning(gb / 2, gb / 2, 500_000_000).unwrap();
        assert!(w.contains("500 MB in all") && w.contains("138 MB in 1080p50") && w.contains("552 MB in 2160p50"), "{w}");
        // Assez grand, mais presque plein.
        assert!(shm_warning(16 * gb, gb / 10, 500_000_000).is_some());
        assert!(space_of(&std::env::temp_dir()).is_some_and(|(total, free)| total >= free && total > 0));
    }
}
