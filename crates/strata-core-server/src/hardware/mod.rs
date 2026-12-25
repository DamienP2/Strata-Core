//! Le matériel du serveur (Réglages › Matériel), réglé une fois pour toutes les applis : une entrée
//! SDI est une entrée pour toutes (brief § 5.3).
//!
//! - **Cartes SDI** : les cartes DeckLink que le pilote voit (`decklink.rs`), et pour chacune son
//!   nom, la fonction de chaque connecteur (entrée, sortie, inutilisé) et à quoi il est relié, et
//!   le genlock.
//! - **Réseau** : les cartes réseau (`net.rs`) et leurs rôles : gestion, NDI, les deux ports média
//!   du ST 2110 (en SMPTE 2022-7, rouge et bleu ; ou indépendants), PTP.
//! - **NDI** : la bibliothèque, les réglages que tous les programmes partagent (`ndi.rs`), les
//!   sources visibles.
//! - **ST 2110** : les flux (nom, sens, adresses multicast : rouge et bleue en 2022-7, une seule
//!   et son port sinon).
//! - **Horloge** : le domaine PTP, le décalage TAI, et l'état de NTP et PTP (`sync.rs`).
//! - **GPU** : NVIDIA, Intel, AMD, leur pilote et ce qu'ils encodent (`gpu.rs`).
//! - **Entrées** : chaque entrée SDI captée une fois par le Core et partagée avec les applis
//!   (`capture.rs`, `strata-share`).
//! - **Aperçus** : entrées et sorties SDI, flux ST 2110, une image par seconde seulement pendant
//!   qu'on regarde (`preview.rs`, `st2110.rs`).
//!
//! Gardé dans `hardware.json`. Les applis le lisent par `GET /api/hardware/shared` (docs/APPLIS.md).
mod api_clock;
mod api_convention;
mod api_flows;
mod api_ndi;
mod api_net;
mod api_sdi;
mod api_settings;
mod api_shared;
pub mod capacity;
pub mod capture;
mod check;
pub mod clock;
mod config;
pub mod convention;
pub mod cores;
pub mod decklink;
pub mod fluidity;
pub mod gpu;
pub mod gpu_libs;
pub mod gpu_queue;
pub mod gpu_tasks;
pub mod handover;
pub mod ip;
pub mod ipmx;
pub mod media;
pub mod mtl_ptp;
pub mod mtl_safe;
pub mod ndi;
pub mod ndi_in;
pub mod ndi_out;
pub mod net;
pub mod nvml;
pub mod playout;
pub mod preview;
pub mod ptp_kvm;
pub mod ptpscan;
mod reconcile;
pub mod rt;
pub mod sap;
pub mod st2110;
pub mod st2110io;
pub mod sync;
pub mod traffic;
pub mod trt_libs;

pub use api_clock::*;
use api_convention::*;
use api_flows::*;
use api_ndi::*;
use api_net::*;
pub use api_sdi::*;
pub use api_settings::*;
use api_shared::*;
use check::*;
pub use config::*;
pub use reconcile::*;

use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::{Path, PathBuf},
};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    guard,
    state::Shared,
};

/// Les fils média du Core en marche (envois et réceptions ST 2110, sorties SDI et NDI, encodeurs,
/// mires, captures) : le ménage de la mémoire (`malloc_trim`, qui bloque les allocations et vide
/// les TLB de tous les fils) attend qu'il n'y en ait plus.
static MEDIA_THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Tenu par un fil média tant qu'il tourne.
pub struct MediaBusy(());

impl MediaBusy {
    pub fn hold() -> MediaBusy {
        MEDIA_THREADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        MediaBusy(())
    }
}

impl Drop for MediaBusy {
    fn drop(&mut self) {
        MEDIA_THREADS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Un fil média tourne-t-il ?
pub fn media_busy() -> bool {
    MEDIA_THREADS.load(std::sync::atomic::Ordering::Relaxed) > 0
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/hardware", get(read).put(write))
        .route("/api/hardware/switch", axum::routing::put(switch))
        .route("/api/hardware/clock", get(clock))
        .route("/api/hardware/fluidity", get(fluidity_state))
        .route("/api/hardware/ptp/history", get(ptp_history))
        .route("/api/hardware/ptp/scan", get(ptp_scan))
        .route("/api/hardware/clock/apply", axum::routing::post(clock_apply))
        .route("/api/hardware/ndi/sources", get(ndi_sources))
        .route("/api/hardware/ndi/{source}/preview.jpg", get(ndi_preview))
        .route("/api/hardware/ndi/outputs", get(ndi_outputs))
        .route("/api/hardware/ndi/outputs/{id}/preview.jpg", get(ndi_output_preview))
        .route("/api/hardware/shared", get(shared))
        .route("/api/hardware/convention", get(convention_get).put(convention_put))
        .route("/api/hardware/convention/changed", axum::routing::post(convention_changed))
        .route("/api/hardware/inputs", get(inputs))
        .route("/api/hardware/inputs/{card}/{n}/preview.jpg", get(preview))
        .route("/api/hardware/decklink/profile", axum::routing::post(decklink_profile))
        .route("/api/hardware/outputs", get(outputs))
        .route("/api/hardware/outputs/{card}/{n}/preview.jpg", get(output_preview))
        .route("/api/hardware/sdi/{card}/reference", get(card_reference))
        .route("/api/hardware/flows", get(flows))
        .route("/api/hardware/flows/levels", get(flow_levels))
        .route("/api/hardware/nmos", get(nmos_status))
        .route("/api/hardware/ports", get(ports))
        .route("/api/hardware/traffic", get(traffic_now))
        .route("/api/hardware/mtl/safe", axum::routing::delete(leave_safe))
        .route("/api/hardware/gpus", get(gpu_tasks::list))
        .route("/api/hardware/gpus/accel", axum::routing::post(gpu_libs::act))
        .route("/api/hardware/gpus/settings", get(gpu_tasks::get_settings).put(gpu_tasks::put_settings))
        .route("/api/hardware/gpus/leases", get(gpu_queue::mine).post(gpu_queue::ask))
        .route("/api/hardware/gpus/leases/{id}", axum::routing::post(gpu_queue::beat).delete(gpu_queue::give_back))
        .route("/api/hardware/gpus/queue/{id}", axum::routing::post(gpu_queue::order))
        .route("/api/hardware/ip", get(ip_state))
        .route("/api/hardware/ip/confirm", axum::routing::post(ip_confirm))
        .route("/api/hardware/ip/revert", axum::routing::post(ip_revert))
        .route("/api/hardware/ip/{name}", axum::routing::put(ip_set))
        .route("/api/hardware/flows/{id}/preview.jpg", get(flow_preview))
        .route("/api/hardware/flows/{id}/sdp", get(flow_sdp))
        .route("/api/hardware/sdp", axum::routing::post(read_sdp))
}

/// MXL, s'il a été ouvert au démarrage.
pub fn mxl_of(s: &crate::state::AppState) -> Option<std::sync::Arc<strata_mxl::Mxl>> {
    s.mxl.get().and_then(|r| r.as_ref().ok().cloned())
}

/// Le flux MXL d'une sortie SDI ou d'un flux ST 2110 : écrit par l'appli qui envoie.
pub fn out_flow(name: &str) -> strata_mxl::Uuid {
    strata_mxl::flow_id(name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sent_flow_takes_the_format_of_its_source() {
        let f = |id: &str, dir: Direction, essence: Essence, group: &str| Flow {
            id: id.into(),
            name: id.into(),
            direction: dir,
            essence,
            group: group.into(),
            ..Default::default()
        };
        let mut cfg = HardwareConfig {
            flows: vec![
                f("pgm", Direction::Output, Essence::Video, "pgm"),
                f("pgm-a", Direction::Output, Essence::Audio, "pgm"),
                f("pgm-anc", Direction::Output, Essence::Data, "pgm"),
                f("app", Direction::Output, Essence::Video, "app"),
                f("off", Direction::Output, Essence::Video, "off"),
                f("cam", Direction::Input, Essence::Video, "cam"),
            ],
            ..Default::default()
        };
        for x in cfg.flows.iter_mut().filter(|x| x.group == "pgm") {
            x.feed = "pattern/bars".into();
        }
        cfg.flows[4].enabled = false;
        let v = |width, height, rate, interlaced| strata_mxl::Video { width, height, rate, interlaced };
        // La mire en 720p50, l'appli en 1080p59,94 ; rien n'est écrit pour le flux coupé.
        let sources = |name: &str| match name {
            "pattern/bars" => Some(v(1280, 720, (50, 1), false)),
            "2110/app" => Some(v(1920, 1080, (60000, 1001), false)),
            "2110/off" => Some(v(1280, 720, (50, 1), false)),
            _ => None,
        };
        let changed = follow_sources(&mut cfg, sources);
        assert_eq!(changed, vec![("pgm".to_string(), String::new(), "720p50".to_string()), ("app".to_string(), String::new(), "1080p59.94".to_string())]);
        let format = |cfg: &HardwareConfig, id: &str| cfg.flows.iter().find(|f| f.id == id).unwrap().format.clone();
        // L'image et les données annexes du flux, pas son son ; ni le flux coupé, ni le flux reçu.
        assert_eq!((format(&cfg, "pgm"), format(&cfg, "pgm-anc"), format(&cfg, "pgm-a")), ("720p50".into(), "720p50".into(), String::new()));
        assert_eq!((format(&cfg, "app"), format(&cfg, "off"), format(&cfg, "cam")), ("1080p59.94".into(), String::new(), String::new()));
        // Au même format : rien ne change. La source arrêtée : le dernier format reste.
        assert!(follow_sources(&mut cfg, sources).is_empty());
        assert!(follow_sources(&mut cfg, |_| None).is_empty());
        assert_eq!(format(&cfg, "pgm"), "720p50");
        // Une taille qui n'est pas de diffusion, ou une cadence que MTL n'envoie pas : pas suivie.
        assert!(follow_sources(&mut cfg, |_| Some(v(1024, 576, (25, 1), false))).is_empty());
        assert!(follow_sources(&mut cfg, |_| Some(v(1280, 720, (15, 1), false))).is_empty());
        assert_eq!(followable(&v(1920, 1080, (25, 1), true)).as_deref(), Some("1080i50"));
        assert_eq!(followable(&v(3840, 2160, (50, 1), false)).as_deref(), Some("2160p50"));
    }

    #[test]
    fn a_received_flow_without_a_format_looks_for_it() {
        let v = Flow { direction: Direction::Input, ..Default::default() };
        assert!(v.detects());
        // Un format réglé (à la main, ou pris du SDP de l'émetteur), le JPEG XS, le son, un flux
        // envoyé : pas de recherche.
        assert!(!Flow { format: "1080i50".into(), ..v.clone() }.detects());
        assert!(!Flow { codec: "jpegxs".into(), ..v.clone() }.detects());
        assert!(!Flow { essence: Essence::Audio, ..v.clone() }.detects());
        assert!(!Flow { essence: Essence::Data, ..v.clone() }.detects());
        assert!(!Flow { direction: Direction::Output, ..v }.detects());
    }

    #[test]
    fn a_sent_flow_reads_the_server_flow_it_is_set_to() {
        let f = |id: &str, dir: Direction, essence: Essence, group: &str| Flow {
            id: id.into(),
            direction: dir,
            essence,
            group: group.into(),
            ..Default::default()
        };
        let mut flows = vec![
            f("cam", Direction::Input, Essence::Video, "cam"),
            f("cam-a1", Direction::Input, Essence::Audio, "cam"),
            f("cam-a2", Direction::Input, Essence::Audio, "cam"),
            f("pgm", Direction::Output, Essence::Video, "pgm"),
            f("pgm-a", Direction::Output, Essence::Audio, "pgm"),
            f("pgm-a2", Direction::Output, Essence::Audio, "pgm"),
            f("pgm-a3", Direction::Output, Essence::Audio, "pgm"),
            f("pgm-anc", Direction::Output, Essence::Data, "pgm"),
            f("app", Direction::Output, Essence::Video, "app"),
        ];
        for x in flows.iter_mut().filter(|x| x.group == "pgm") {
            x.feed = "2110/cam".into();
        }
        let hw = HardwareConfig { flows: flows.clone(), ..Default::default() };
        let m = hw.send_flows();
        assert_eq!(m["pgm"], "2110/cam");
        assert_eq!((m["pgm-a"].as_str(), m["pgm-a2"].as_str()), ("2110/cam-a1", "2110/cam-a2"));
        assert!(m["pgm-a3"].contains("no-sound"), "more sounds than the source has: silence");
        assert_eq!(m["pgm-anc"], "2110/pgm-anc");
        assert_eq!(m["app"], "2110/app");
        // Une mire : son son est `<flux>/audio`.
        for x in flows.iter_mut().filter(|x| x.group == "pgm") {
            x.feed = "pattern/bars".into();
        }
        let m = HardwareConfig { flows, ..Default::default() }.send_flows();
        assert_eq!((m["pgm"].as_str(), m["pgm-a"].as_str()), ("pattern/bars", "pattern/bars/audio"));
        assert_eq!(m["pgm-anc"], "pattern/bars/data", "a test pattern sends its timecode");
    }

    use super::*;

    #[test]
    fn the_role_of_a_connector_follows_its_signal() {
        let cards = decklink::group(&decklink::fake_devices(&["duo2".into()]));
        let id = cards[0].id.clone();
        let mut cfg = HardwareConfig::default();
        let mut quiet = HashMap::new();
        let none = |_: &str| false;
        // Une carte vue pour la première fois : ajoutée, ses connecteurs en sorties.
        let silent = |_: &str, _: u32| Heard::default();
        let (_, changed) = auto_roles(&mut cfg, &cards, false, &silent, &none, &mut quiet, 0);
        assert!(changed);
        let fns = |c: &HardwareConfig| c.cards[0].connectors.iter().map(|k| k.function).collect::<Vec<_>>();
        assert!(fns(&cfg).iter().all(|f| *f == Function::Output), "{:?}", fns(&cfg));
        // Un signal sur SDI 1 : une entrée.
        let on1 = |_: &str, n: u32| if n == 1 { Heard { signal: Some(true), pictures: true, read: false } } else { Heard::default() };
        let (appeared, _) = auto_roles(&mut cfg, &cards, false, &on1, &none, &mut quiet, 1000);
        assert_eq!(appeared, [format!("sdi/{id}/1")]);
        assert_eq!(cfg.cards[0].connectors[0].function, Function::Input);
        // Une sortie qui envoie ne devient pas une entrée.
        cfg.cards[0].connectors[1].source = "pattern/bars".into();
        let all = |_: &str, _: u32| Heard { signal: Some(true), pictures: true, read: false };
        auto_roles(&mut cfg, &cards, false, &all, &none, &mut quiet, 2000);
        assert_eq!(cfg.cards[0].connectors[1].function, Function::Output);
        // Le signal s'en va : rien avant 10 s ; tant qu'un plugin la lit, elle reste.
        let lost_read = |_: &str, n: u32| Heard { signal: Some(false), pictures: false, read: n == 1 };
        auto_roles(&mut cfg, &cards, false, &lost_read, &none, &mut quiet, 3000);
        auto_roles(&mut cfg, &cards, false, &lost_read, &none, &mut quiet, 30_000);
        assert_eq!(cfg.cards[0].connectors[0].function, Function::Input, "read by a plugin: kept");
        let lost = |_: &str, _: u32| Heard { signal: Some(false), pictures: false, read: false };
        auto_roles(&mut cfg, &cards, false, &lost, &none, &mut quiet, 31_000);
        auto_roles(&mut cfg, &cards, false, &lost, &none, &mut quiet, 35_000);
        assert_eq!(cfg.cards[0].connectors[0].function, Function::Input, "a short loss: kept");
        // Revenu entre-temps : le compte repart.
        auto_roles(&mut cfg, &cards, false, &all, &none, &mut quiet, 36_000);
        auto_roles(&mut cfg, &cards, false, &lost, &none, &mut quiet, 37_000);
        auto_roles(&mut cfg, &cards, false, &lost, &none, &mut quiet, 45_000);
        assert_eq!(cfg.cards[0].connectors[0].function, Function::Input);
        auto_roles(&mut cfg, &cards, false, &lost, &none, &mut quiet, 47_000);
        assert_eq!(cfg.cards[0].connectors[0].function, Function::Output, "10 s without signal: an output again");
        assert_eq!(cfg.cards[0].connectors[0].auto_since, None);
        // Une configuration d'avant : un connecteur sans rôle devient une sortie, une entrée reste.
        let mut old = HardwareConfig {
            cards: vec![Card {
                id: id.clone(),
                connectors: vec![
                    Connector { function: Function::Unused, ..Default::default() },
                    Connector { function: Function::Input, ..Default::default() },
                    Connector { function: Function::Output, plugin: "air".into(), ..Default::default() },
                    Connector { function: Function::Output, ..Default::default() },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let unknown = |_: &str, _: u32| Heard::default();
        auto_roles(&mut old, &cards, false, &unknown, &none, &mut HashMap::new(), 0);
        assert_eq!(fns(&old), [Function::Output, Function::Input, Function::Output, Function::Output]);
        assert!(sending(&old.cards[0], 2, &none) && !sending(&old.cards[0], 3, &none));
        assert!(listening(&old.cards[0], 3, &none) && !listening(&old.cards[0], 2, &none));
        // Une appli écrit son flux : elle envoie.
        assert!(sending(&old.cards[0], 3, &|f: &str| f == format!("sdi-out/{id}/4")));
    }

    fn flow(name: &str, red: &str, blue: Option<&str>) -> Flow {
        Flow {
            id: String::new(),
            name: name.into(),
            direction: Direction::Output,
            essence: Essence::Video,
            red: red.parse().unwrap(),
            blue: blue.map(|b| b.parse().unwrap()),
            port: 1,
            format: String::new(),
            payload_type: 96,
            channels: 2,
            bits: 24,
            ptime_us: 1000,
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn grouped_flows_and_who_set_them() {
        let mut v = flow("CAM 1", "239.1.0.1:5004", Some("239.2.0.1:5004"));
        v.direction = Direction::Input;
        v.group = "cam1".into();
        let mut a1 = Flow { essence: Essence::Audio, red: "239.1.0.2:5004".parse().unwrap(), blue: Some("239.2.0.2:5004".parse().unwrap()), ..v.clone() };
        a1.id = "cam1-audio".into();
        let mut a2 = Flow { label: "ordres".into(), red: "239.1.0.3:5004".parse().unwrap(), blue: Some("239.2.0.3:5004".parse().unwrap()), ..a1.clone() };
        a2.id = "cam1-audio2".into();
        let waiting = Flow { id: "cam2".into(), name: "CAM 2".into(), red: "0.0.0.0:0".parse().unwrap(), blue: None, group: "cam2".into(), ..v.clone() };
        v.id = "cam1".into();
        let mut hw = HardwareConfig { flows: vec![v, a1, a2, waiting], ..Default::default() };
        hw.check(&[]).unwrap();
        assert!(!hw.flows[3].enabled, "no address yet: waiting, not received");
        assert_eq!(hw.nmos_names(&hw.flows[2]), ("CAM 1 · Audio 2 (ordres)".to_string(), "CAM 1:Audio 2".to_string()));
        assert_eq!(hw.nmos_names(&hw.flows[0]).1, "CAM 1:Video");
        // Changé ici : noté au nom du compte ; inchangé : ce qui était noté (NMOS).
        let mut before = hw.clone();
        before.flows[0].set_by = "nmos".into();
        before.flows[0].set_at = 7;
        let mut after = before.clone();
        after.flows[0].set_by = "faux".into();
        after.flows[1].red = "239.1.0.9:5004".parse().unwrap();
        note_who_set(&mut after, &before, "damien");
        assert_eq!((after.flows[0].set_by.as_str(), after.flows[0].set_at), ("nmos", 7));
        assert_eq!(after.flows[1].set_by, "damien");
        assert!(after.flows[1].set_at > 0);
    }

    #[test]
    fn video_formats_by_name() {
        assert_eq!(parse_format("1080i50"), Some((1920, 1080, (25, 1), true)));
        assert_eq!(parse_format("1080p50"), Some((1920, 1080, (50, 1), false)));
        assert_eq!(parse_format("1080i59.94"), Some((1920, 1080, (30000, 1001), true)));
        assert_eq!(parse_format("2160p59.94"), Some((3840, 2160, (60000, 1001), false)));
        assert_eq!(parse_format("720p50"), Some((1280, 720, (50, 1), false)));
        assert_eq!(parse_format("1080p23.98"), Some((1920, 1080, (24000, 1001), false)));
        assert_eq!(parse_format("abc"), None);
    }

    #[test]
    fn a_role_on_a_missing_card_is_seen() {
        let mut cfg = HardwareConfig {
            network: NetworkRoles {
                management: "enp6s18".into(),
                media1: "enp1s0f0np0".into(),
                ptp: "enp6s16f0np0".into(),
                media_io: MediaIo::Dpdk,
                ..Default::default()
            },
            ..Default::default()
        };
        let present = |i: &str| i == "enp6s18";
        // Le port média en DPDK : le noyau ne le voit plus, mais son adresse PCI est connue.
        let dpdk = |i: &str| i == "enp1s0f0np0";
        assert_eq!(missing_roles(&cfg, &present, &dpdk), [("PTP", "enp6s16f0np0".to_string())]);
        // Hors DPDK, un port média que le noyau ne voit pas manque aussi.
        cfg.network.media_io = MediaIo::Kernel;
        cfg.network.ptp = "enp1s0f0np0".into();
        assert_eq!(missing_roles(&cfg, &present, &dpdk), [("média 1", "enp1s0f0np0".to_string()), ("PTP", "enp1s0f0np0".to_string())]);
        // Le PTP de l'hôte (ptp_kvm) n'est pas une interface.
        cfg.network.ptp = ptp_kvm::KVM.into();
        assert_eq!(missing_roles(&cfg, &present, &dpdk), [("média 1", "enp1s0f0np0".to_string())]);
    }

    #[test]
    fn a_dpdk_media_port_needs_an_address() {
        use ip::{IfaceIp, Mode, Wanted};
        let dpdk = |a1: &str| HardwareConfig {
            network: NetworkRoles {
                media_io: MediaIo::Dpdk,
                media1: "enp1s0f0np0".into(),
                media1_address: a1.into(),
                ptp: "enp1s0f0np0".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let none = |_: &str| None;
        let fixed = Wanted {
            interfaces: vec![IfaceIp { name: "enp1s0f0np0".into(), mode: Mode::Static, addresses: vec!["10.1.1.200/24".into()], ..Default::default() }],
            ..Default::default()
        };
        // Son adresse fixe suffit (une seule adresse : rien de recopié, celle d'avant oubliée).
        let mut c = dpdk("10.1.1.21/24");
        assert!(settle_dpdk_addresses(&mut c, &fixed, &none).is_ok());
        assert_eq!(c.network.media1_address, "");
        assert_eq!(st2110io::dpdk_address("enp1s0f0np0", "", &fixed, None).as_deref(), Some("10.1.1.200/24"));
        // Ni adresse fixe, ni donnée, ni vue par le noyau : refusé, avec la marche à suivre.
        let mut c = dpdk("");
        let e = settle_dpdk_addresses(&mut c, &Wanted::default(), &none).unwrap_err();
        assert!(e.starts_with("enp1s0f0np0: give it a fixed address"), "{e}");
        // Celle que le noyau voit encore : gardée (il ne la verra plus en DPDK).
        let mut c = dpdk("");
        settle_dpdk_addresses(&mut c, &Wanted::default(), &|_| Some("10.1.1.9/24".into())).unwrap();
        assert_eq!(c.network.media1_address, "10.1.1.9/24");
        // Une adresse donnée fausse : refusée ; hors DPDK : rien à dire.
        assert!(settle_dpdk_addresses(&mut dpdk("10.1.1"), &Wanted::default(), &none).is_err());
        let mut k = dpdk("");
        k.network.media_io = MediaIo::Kernel;
        assert!(settle_dpdk_addresses(&mut k, &Wanted::default(), &none).is_ok());
    }

    #[test]
    fn checks() {
        let cards = decklink::group(&decklink::fake_devices(&["minimonitor".into(), "duo2".into()]));
        let (mini, duo) = (&cards[0], &cards[1]);
        let mut hw = HardwareConfig {
            cards: vec![Card {
                id: duo.id.clone(),
                name: " Plateau ".into(),
                connectors: vec![Connector { name: "Caméra 1".into(), function: Function::Input, ..Default::default() }],
                ..Card::default()
            }],
            flows: vec![flow("Régie", "239.1.0.1:5004", Some("239.2.0.1:5004")), flow("Son", "239.1.0.2:5004", Some("239.2.0.2:5004"))],
            ..HardwareConfig::default()
        };
        hw.check(&cards).unwrap();
        assert_eq!(hw.cards[0].name, "Plateau");
        // Chaque flux envoyé complété : vidéo, deux sons, ANC.
        assert_eq!(hw.flows.iter().map(|f| f.id.as_str()).collect::<Vec<_>>()[..5], ["flow-1", "flow-1-audio", "flow-1-audio2", "flow-1-anc", "flow-2"]);

        // Une Mini Monitor ne fait que sortir.
        let mut bad = hw.clone();
        bad.cards.push(Card { id: mini.id.clone(), connectors: vec![Connector { function: Function::Input, ..Connector::default() }], ..Card::default() });
        assert!(bad.check(&cards).unwrap_err().contains("cannot be an input"));
        let mut bad = hw.clone();
        bad.flows.push(flow("Double", "239.2.0.1:5004", Some("239.2.0.9:5004")));
        assert_eq!(bad.check(&cards).unwrap_err(), "239.2.0.1:5004 is used by two flows");
        // Un récepteur éteint ne réserve pas son adresse ; rallumé, si.
        let rx = |name: &str, enabled| Flow { direction: Direction::Input, enabled, ..flow(name, "239.9.0.1:5004", None) };
        let mut two = hw.clone();
        two.flows.extend([rx("Débranché", false), rx("Branché", true)]);
        two.check(&cards).unwrap();
        assert!(two.flows.iter().any(|f| f.name == "Débranché" && f.red == "239.9.0.1:5004".parse().unwrap()));
        two.flows.iter_mut().for_each(|f| f.enabled = true);
        assert_eq!(two.check(&cards).unwrap_err(), "239.9.0.1:5004 is used by two flows");
        let mut bad = hw.clone();
        bad.flows.push(flow("Unicast", "10.0.0.1:5004", Some("239.2.0.8:5004")));
        assert!(bad.check(&cards).unwrap_err().contains("must be multicast"));
        let mut bad = hw.clone();
        bad.network = NetworkRoles { media1: "ens2f0".into(), media2: "ens2f0".into(), ..NetworkRoles::default() };
        assert!(bad.check(&cards).is_err());
        // Un flux envoyé choisit ses réseaux : A + B (2022-7), A seul, ou B seul (port 2, son
        // adresse dans `red`) ; ses essences ajoutées suivent.
        let mut one = hw.clone();
        one.flows.push(flow("Seul", "239.1.0.9:5004", None));
        one.flows.push(Flow { port: 2, ..flow("Bleu", "239.2.0.9:5004", None) });
        one.check(&cards).unwrap();
        let ports = |name: &str| one.flows.iter().filter(|f| f.name == name).map(|f| (f.ports(MediaMode::Redundant), f.blue.is_some())).collect::<Vec<_>>();
        assert!(ports("Seul").iter().all(|p| *p == (vec![0], false)) && ports("Seul").len() == 4);
        assert!(ports("Bleu").iter().all(|p| *p == (vec![1], false)));
        assert!(ports("Régie").iter().all(|p| *p == (vec![0, 1], true)));
        // Deux ports indépendants : un récepteur écoute une seule adresse, par le port choisi ; un flux
        // envoyé garde ses deux réseaux.
        let mut sep = hw.clone();
        sep.network.media_mode = MediaMode::Separate;
        let mut rx = flow("Caméra", "239.5.0.1:5004", Some("239.6.0.1:5004"));
        (rx.direction, rx.port) = (Direction::Input, 2);
        sep.flows.push(rx);
        sep.check(&cards).unwrap();
        let rx = sep.flows.last().unwrap();
        assert_eq!((rx.blue.is_some(), rx.port, rx.ports(MediaMode::Separate)), (true, 2, vec![1]));
        // Une adresse B préparée (sans second réseau) : gardée, pas réservée, même sans adresse A.
        let mut prep = hw.clone();
        prep.network.media2.clear();
        prep.flows.retain(|f| f.direction == Direction::Input);
        let wait = |name: &str, red: &str| Flow { direction: Direction::Input, ..flow(name, red, Some("239.6.0.7:5004")) };
        prep.flows.extend([wait("Prête", "239.5.0.7:5004"), wait("Prête 2", "239.5.0.8:5004"), wait("Vide", "0.0.0.0:0")]);
        prep.check(&cards).unwrap();
        assert!(prep.flows.iter().filter(|f| f.name.starts_with("Prête") || f.name == "Vide").all(|f| f.blue.is_some()));
        prep.network.media2 = "ens3f0".into();
        assert_eq!(prep.check(&cards).unwrap_err(), "239.6.0.7:5004 is used by two flows");
        assert_eq!(sep.flows[0].ports(MediaMode::Separate), vec![0, 1]);
        sep.flows.last_mut().unwrap().port = 3;
        assert!(sep.check(&cards).unwrap_err().contains("1 or 2"));
        let mut bad = hw.clone();
        bad.ptp.domain = 200;
        assert!(bad.check(&cards).is_err());
        let mut bad = hw;
        bad.ndi.discovery = "10.0.0.2; rm -rf".into();
        assert!(bad.check(&cards).is_err());
    }

    /// Un flux envoyé est toujours une vidéo, deux sons et une ANC (allumée ou non) : les réglages
    /// d'avant sont complétés ou réduits, toujours de la même façon, adresses de la convention.
    #[test]
    fn a_sent_flow_is_one_video_two_sounds_and_an_anc() {
        let ess = |id: &str, essence: Essence, red: &str, blue: &str| Flow {
            id: id.into(),
            name: "PGM".into(),
            group: "pgm".into(),
            direction: Direction::Output,
            essence,
            red: red.parse().unwrap(),
            blue: Some(blue.parse().unwrap()),
            channels: 8,
            ..Flow::default()
        };
        // Une image et un son (d'avant), et un vieux flux sans groupe à trois sons.
        let mut hw = HardwareConfig {
            flows: vec![
                ess("pgm", Essence::Video, "239.30.0.1:5004", "239.40.0.1:5004"),
                ess("pgm-audio", Essence::Audio, "239.30.0.2:5004", "239.40.0.2:5004"),
                Flow { group: String::new(), ..ess("old", Essence::Video, "239.30.1.1:5004", "239.40.1.1:5004") },
                Flow { group: String::new(), ..ess("old-a", Essence::Audio, "239.30.1.2:5004", "239.40.1.2:5004") },
            ],
            ..HardwareConfig::default()
        };
        // Les sons sans groupe d'avant sont chacun un flux : le groupe « old-a » aussi.
        hw.check(&[]).unwrap();
        let pgm: Vec<_> = hw.flows.iter().filter(|f| f.group == "pgm").collect();
        assert_eq!(pgm.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["pgm", "pgm-audio", "pgm-audio2", "pgm-anc"]);
        // Le second son comme le premier, aux adresses de la convention (flux 1, son 2 : F 2, sur
        // A et B) ; l'ANC présente mais coupée.
        assert_eq!(
            (pgm[2].channels, pgm[2].red.to_string(), pgm[2].blue.map(|b| b.to_string())),
            (8, "239.31.1.2:30000".into(), Some("239.32.1.2:30000".into()))
        );
        assert_eq!(pgm[3].red.to_string(), "239.41.1.1:40000");
        assert!(pgm[3].unused && pgm[3].essence == Essence::Data && pgm[3].enabled);
        assert!(hw.flows.iter().filter(|f| f.group == "old").count() == 4);
        // Relu, rien ne bouge (les mêmes identifiants et adresses) ; NMOS n'annonce pas l'ANC coupée.
        let again = {
            let mut h = hw.clone();
            assert!(!h.normalize_senders());
            h
        };
        assert_eq!(again.flows, hw.flows);
        let ends = crate::nmos::ends(&hw, uuid::Uuid::nil());
        assert!(!ends.iter().any(|e| e.flow.unused));
        assert_eq!(ends.iter().filter(|e| e.flow.group == "pgm").count(), 3);
        // Trop de sons : les deux premiers gardés.
        hw.flows.push(Flow { id: "pgm-audio3".into(), ..ess("x", Essence::Audio, "239.30.9.9:5004", "239.40.9.9:5004") });
        hw.check(&[]).unwrap();
        assert_eq!(hw.flows.iter().filter(|f| f.group == "pgm" && f.essence == Essence::Audio).count(), 2);
        // Allumée, l'ANC est envoyée et annoncée.
        let anc = hw.flows.iter_mut().find(|f| f.id == "pgm-anc").unwrap();
        anc.unused = false;
        hw.check(&[]).unwrap();
        assert!(crate::nmos::ends(&hw, uuid::Uuid::nil()).iter().any(|e| e.flow.id == "pgm-anc"));
    }

    /// Un flux sans image (son seul), reçu et envoyé : enregistré, tenu par le Core, envoyé par
    /// une appli ou un flux du serveur.
    #[test]
    fn an_audio_only_flow_end_to_end() {
        let audio = |id: &str, group: &str, dir: Direction, red: &str, blue: &str| Flow {
            id: id.into(),
            name: group.into(),
            group: group.into(),
            direction: dir,
            essence: Essence::Audio,
            red: red.parse().unwrap(),
            blue: Some(blue.parse().unwrap()),
            channels: 16,
            ..Flow::default()
        };
        let mut hw = HardwareConfig {
            flows: vec![
                audio("odin", "odin", Direction::Input, "239.69.0.10:5004", "239.70.0.10:5004"),
                audio("snd", "snd", Direction::Output, "239.20.5.1:5004", "239.21.5.1:5004"),
                audio("snd-audio2", "snd", Direction::Output, "239.20.5.2:5004", "239.21.5.2:5004"),
            ],
            ..HardwareConfig::default()
        };
        hw.network.media_io = MediaIo::Kernel;
        hw.check(&[]).unwrap();
        assert!(hw.flows.iter().all(|f| f.enabled && (f.essence != Essence::Audio || f.format.is_empty())));
        // Reçu : un son seul reste un son seul ; envoyé : toujours une image (du noir sans elle),
        // deux sons et une ANC (coupée).
        assert_eq!(hw.flows.iter().filter(|f| f.group == "odin").count(), 1);
        let snd: Vec<(&str, Essence, bool)> = hw.flows.iter().filter(|f| f.group == "snd").map(|f| (f.id.as_str(), f.essence, f.unused)).collect();
        assert_eq!(
            snd,
            [("snd-video", Essence::Video, false), ("snd", Essence::Audio, false), ("snd-audio2", Essence::Audio, false), ("snd-anc", Essence::Data, true)]
        );
        // La base, et l'image du flux envoyé.
        assert_eq!(media::wanted(&hw).hugepages, 1024 + 256);
        // Aucun flux en marche : rien de réservé (les hugepages rendues au système).
        let mut off = hw.clone();
        off.flows.iter_mut().for_each(|f| f.enabled = false);
        assert_eq!(media::wanted(&off).hugepages, 0);
        // Mode Noyau : la file d'envoi de ses ports, que les flux tournent ou non.
        off.network.media1 = "ens2f0".into();
        assert_eq!(media::wanted(&off).kernel, ["ens2f0"]);
        off.network.media_io = MediaIo::AfXdp;
        assert!(media::wanted(&off).kernel.is_empty());
        // Le flux d'une appli : chaque son lit son flux MXL `2110/<id>`.
        let m = hw.send_flows();
        assert_eq!((m["snd"].as_str(), m["snd-audio2"].as_str()), ("2110/snd", "2110/snd-audio2"));
        // Une source du serveur : son son (le second : du silence).
        for f in hw.flows.iter_mut().filter(|f| f.group == "snd") {
            f.feed = "pattern/bars".into();
        }
        let m = hw.send_flows();
        assert_eq!((m["snd"].as_str(), m["snd-audio2"].as_str()), ("pattern/bars/audio", "pattern/bars/no-sound/1"));
        // Le son seul reçu : ses sons, dans l'ordre.
        for f in hw.flows.iter_mut().filter(|f| f.group == "snd") {
            f.feed = "2110/odin".into();
        }
        let m = hw.send_flows();
        assert_eq!((m["snd"].as_str(), m["snd-audio2"].as_str()), ("2110/odin", "2110/odin/no-sound/1"));
        // Ses sons suivent leur source sans format.
        follow_sources(&mut hw, |_| Some(strata_mxl::Video { width: 1280, height: 720, rate: (50, 1), interlaced: false }));
        assert!(hw.flows.iter().filter(|f| f.essence == Essence::Audio).all(|f| f.format.is_empty()));
        // Offert comme source à un autre son seul envoyé.
        assert_eq!(audio_only_inputs(&hw).map(|f| f.id.as_str()).collect::<Vec<_>>(), vec!["odin"]);
    }
}
