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
pub mod capacity;
pub mod capture;
pub mod clock;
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
pub mod rt;
pub mod sap;
pub mod st2110;
pub mod st2110io;
pub mod sync;
pub mod traffic;
pub mod trt_libs;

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

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HardwareConfig {
    /// Les cartes DeckLink réglées (par leur identité détectée).
    pub cards: Vec<Card>,
    pub network: NetworkRoles,
    pub ndi: NdiSettings,
    pub flows: Vec<Flow>,
    pub ptp: PtpSettings,
    /// L'heure du serveur, la cadence et le timecode maison.
    pub clock: clock::ClockSettings,
    /// NMOS : les flux ST 2110 vus et branchés par un contrôleur (IS-04, IS-05).
    pub nmos: crate::nmos::NmosSettings,
    /// SAP : nos flux de son envoyés annoncés (Dante, AES67).
    pub sap: SapSettings,
    /// Les destinations NDI : des flux du serveur envoyés en NDI.
    pub ndi_outputs: Vec<ndi_out::NdiOutput>,
    /// Les entrées NDI choisies (`ndi_in.rs`) ; absentes : pas encore reprises d'avant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ndi_inputs: Option<Vec<ndi_in::NdiInput>>,
    /// La convention d'adressage multicast (`convention.rs`) ; absente du fichier : lue avec un
    /// préfixe 0, et ses flux envoyés la suivent (`adopt_convention`).
    #[serde(default = "convention_unset")]
    pub convention: convention::Convention,
}

fn convention_unset() -> convention::Convention {
    convention::Convention { prefix: 0, ..Default::default() }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase", default)]
pub struct SapSettings {
    /// Ancien : l'interrupteur de l'annonce SAP. Ignoré : nos flux sont annoncés dès qu'un appareil AES67
    /// est entendu (`sap`).
    pub announce: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    /// L'identité de la carte détectée (`DetectedCard::id`), stable d'un démarrage à l'autre.
    pub id: String,
    /// Son nom d'usage (« Carte plateau »).
    pub name: String,
    /// Le modèle vu la dernière fois (« DeckLink Quad 2 »).
    pub model_name: String,
    /// Ses connecteurs SDI, dans l'ordre (SDI 1 d'abord).
    pub connectors: Vec<Connector>,
    /// Ses sorties suivent l'entrée de référence.
    pub genlock: bool,
    /// Décalage du genlock, en pixels (ce que la carte attend : `ReferenceInputTimingOffset`).
    /// Selon la carte, quelques centaines de pixels au plus, ou jusqu'à une demi-image.
    pub genlock_offset: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Connector {
    /// À quoi il est relié (« Mélangeur clé 3 »).
    pub name: String,
    pub function: Function,
    /// Une sortie : ce qui part. Vide, le flux `sdi-out/<carte>/<n>` qu'une appli écrit ; sinon un
    /// flux du serveur (`pattern/<id>`, `sdi/<carte>/<n>`, `stream-in/<id>`…).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// La key de cette sortie (le flux `…/key` d'une appli) : envoyée sur le connecteur suivant,
    /// image par image avec elle (fill + key pour un keyer externe).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Devenu entrée (un signal est arrivé) : depuis quand (ms). Le rôle d'un connecteur est tenu
    /// par le Core (`auto_roles`), pas réglé à la main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_since: Option<i64>,
    /// Une sortie : le plugin à qui elle est réservée (lui seul la lance et l'arrête) ; vide : elle
    /// envoie `source`, choisie dans le Core.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plugin: String,
    /// Une sortie coupée (son interrupteur) : rien n'est envoyé, quoi qu'on y destine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

/// La sortie `i` de la carte envoie : alimentée (un plugin à qui elle est réservée, une source),
/// ou une appli écrit son flux (`writing`), ou elle porte la key de celle d'avant ; et pas coupée.
/// Un connecteur qui envoie ne peut pas voir de signal : il reste une sortie.
pub fn sending(c: &Card, i: usize, writing: &dyn Fn(&str) -> bool) -> bool {
    let Some(k) = c.connectors.get(i).filter(|k| k.function == Function::Output && !k.off) else { return false };
    let keyed = i > 0 && c.connectors.get(i - 1).is_some_and(|p| p.function == Function::Output && !p.off && !p.key.is_empty());
    keyed || !k.plugin.is_empty() || !k.source.trim().is_empty() || writing(&format!("sdi-out/{}/{}", c.id, i + 1))
}

/// Le connecteur `i` est libre et écoute : une sortie qui n'envoie rien (pas coupée), ou un
/// connecteur sans rôle.
pub fn listening(c: &Card, i: usize, writing: &dyn Fn(&str) -> bool) -> bool {
    c.connectors.get(i).is_some_and(|k| match k.function {
        Function::Unused => true,
        Function::Output => !k.off && !sending(c, i, writing),
        Function::Input => false,
    })
}

/// Sans signal depuis ce temps (et sans plugin qui la lit), une entrée redevient une sortie : une
/// coupure brève ne la fait pas basculer.
const QUIET_MS: i64 = 10_000;

/// Ce qu'on sait d'un connecteur pour son rôle : un signal (None : on ne sait pas), des images
/// reçues, un plugin qui le lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub signal: Option<bool>,
    pub pictures: bool,
    pub read: bool,
}

/// Le rôle de chaque connecteur, tenu par le Core :
/// - un connecteur qui reçoit un signal (des images) devient une entrée ;
/// - une entrée sans signal depuis `QUIET_MS`, que plus aucun plugin ne lit, redevient une sortie
///   (disponible pour une destination) ; on ne sait pas (pas de capture, le pilote ne dit rien) :
///   elle reste ;
/// - une sortie qui envoie reste une sortie (elle ne peut pas voir de signal) ;
/// - ce que la carte ne sait pas faire (la sortie d'une paire, un connecteur sans entrée ou sans
///   sortie) est respecté ;
/// - une carte vue pour la première fois est ajoutée (sur une carte simulée, la première moitié
///   de ses connecteurs en entrées : leur mire).
///
/// `quiet` : depuis quand chaque entrée est sans signal (ms). Rend les entrées apparues (leur clé
/// `sdi/<carte>/<n>`) et si quelque chose a changé.
pub fn auto_roles(
    cfg: &mut HardwareConfig,
    detected: &[decklink::DetectedCard],
    simulated: bool,
    heard: &dyn Fn(&str, u32) -> Heard,
    writing: &dyn Fn(&str) -> bool,
    quiet: &mut HashMap<String, i64>,
    now: i64,
) -> (Vec<String>, bool) {
    let mut changed = false;
    let mut appeared = Vec::new();
    for d in detected {
        if !cfg.cards.iter().any(|c| c.id == d.id) {
            let connectors = (0..d.connectors as usize)
                .map(|i| {
                    let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
                    let can_in = port != decklink::Port::Out && !d.paired.get(i).copied().unwrap_or(false);
                    let function = if simulated && can_in && i < d.connectors as usize / 2 {
                        Function::Input
                    } else if port == decklink::Port::In {
                        Function::Unused
                    } else {
                        Function::Output
                    };
                    Connector { function, ..Default::default() }
                })
                .collect();
            cfg.cards.push(Card { id: d.id.clone(), model_name: d.model_name.clone(), connectors, ..Default::default() });
            changed = true;
        }
    }
    for ci in 0..cfg.cards.len() {
        let Some(d) = detected.iter().find(|d| d.id == cfg.cards[ci].id) else { continue };
        for i in 0..cfg.cards[ci].connectors.len() {
            let c = &cfg.cards[ci];
            let n = i as u32 + 1;
            let key = format!("sdi/{}/{n}", c.id);
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            let can_in = port != decklink::Port::Out && !d.paired.get(i).copied().unwrap_or(false);
            let can_out = port != decklink::Port::In;
            let free_fn = if can_out { Function::Output } else { Function::Unused };
            let h = heard(&c.id, n);
            let busy = sending(c, i, writing);
            let listens = listening(c, i, writing);
            let (name, k) = (c.name.clone(), &mut cfg.cards[ci].connectors[i]);
            match k.function {
                Function::Input if !can_in => {
                    k.function = free_fn;
                    k.auto_since = None;
                    quiet.remove(&key);
                    changed = true;
                }
                Function::Input if h.signal == Some(false) && !h.read => {
                    let since = *quiet.entry(key.clone()).or_insert(now);
                    if now - since >= QUIET_MS {
                        k.function = free_fn;
                        k.auto_since = None;
                        quiet.remove(&key);
                        changed = true;
                        tracing::info!("{name} · SDI {n} : plus de signal, devient une sortie");
                    }
                }
                Function::Input => {
                    quiet.remove(&key);
                }
                _ => {
                    quiet.remove(&key);
                    if !busy && listens && can_in && h.signal == Some(true) && h.pictures {
                        k.function = Function::Input;
                        k.auto_since = Some(now);
                        k.plugin.clear();
                        k.source.clear();
                        k.key.clear();
                        appeared.push(key);
                        changed = true;
                        tracing::info!("{name} · SDI {n} : un signal arrive, devient une entrée");
                    } else if k.function != free_fn && !busy {
                        k.function = free_fn;
                        changed = true;
                    }
                }
            }
        }
    }
    (appeared, changed)
}

impl Card {
    /// Son nom d'usage, sinon son modèle.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.model_name
        } else {
            &self.name
        }
    }
}

impl Connector {
    /// Le flux MXL envoyé par la sortie `n` (1…) de la carte `card` (coupée : un flux que personne
    /// n'écrit, du noir).
    pub fn out_flow(&self, card: &str, n: usize) -> String {
        if self.off {
            format!("sdi-off/{card}/{n}")
        } else if self.source.trim().is_empty() {
            format!("sdi-out/{card}/{n}")
        } else {
            self.source.trim().to_string()
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Function {
    #[default]
    Unused,
    Input,
    Output,
}

/// Quelle carte réseau fait quoi, par son nom (`eno1`, `ens2f0` : les noms restent quand les
/// adresses changent). Vide : aucune en particulier.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkRoles {
    /// Les postes de la régie joignent le cockpit par celle-ci.
    pub management: String,
    /// NDI envoie et cherche ses sources par celle-ci seulement.
    pub ndi: String,
    /// Les deux ports média du ST 2110 et leur usage.
    pub media_mode: MediaMode,
    /// Port média 1 (en 2022-7 : le réseau rouge, principal).
    pub media1: String,
    /// Port média 2 (en 2022-7 : le réseau bleu, de secours).
    pub media2: String,
    /// L'interface où tourne ptp4l (chrony suit son horloge matérielle pour régler celle du
    /// système : voir `clock.rs`).
    pub ptp: String,
    /// Comment le Core reçoit et envoie les flux ST 2110 (MTL) : pas du tout (l'aperçu seulement),
    /// par le noyau, en AF_XDP, ou en DPDK (le port est alors retiré au noyau).
    pub media_io: MediaIo,
    /// En DPDK, l'adresse du port média 1 (« 10.10.1.21/24 ») : le noyau ne le voit plus.
    pub media1_address: String,
    pub media2_address: String,
}

impl NetworkRoles {
    /// Les récepteurs écoutent aussi le réseau B : en 2022-7, avec un second port.
    pub fn receives_b(&self) -> bool {
        self.media_mode == MediaMode::Redundant && !self.media2.is_empty()
    }
}

/// Comment le Core tient les flux ST 2110.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MediaIo {
    /// Les flux ne sont que réglés (et regardés dans l'aperçu) : les applis les reçoivent elles-mêmes.
    #[default]
    Off,
    /// MTL par les sockets du noyau : simple, pour quelques flux HD.
    Kernel,
    /// MTL en AF_XDP : le port reste au noyau, bien plus rapide.
    AfXdp,
    /// MTL en DPDK : le plus rapide (UHD, nombreux flux) ; le port est réservé au ST 2110.
    Dpdk,
}

/// Comment servent les deux ports média.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MediaMode {
    /// SMPTE 2022-7 : chaque flux passe par les deux ports à la fois (rouge et bleu), l'un
    /// secourant l'autre.
    #[default]
    Redundant,
    /// Deux ports indépendants : chaque flux passe par l'un ou l'autre.
    Separate,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NdiSettings {
    /// Le ou les serveurs de découverte NDI (`10.0.0.2`, séparés par des virgules) ; vide : mDNS.
    pub discovery: String,
    /// Le nom de machine des sources (`NOM (source)`) ; vide : celui de l'ordinateur.
    pub machine: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    #[default]
    Input,
    Output,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Essence {
    /// ST 2110-20.
    #[default]
    Video,
    /// ST 2110-30.
    Audio,
    /// ST 2110-40 (données annexes).
    Data,
}

/// Un flux ST 2110 : son adresse multicast (le groupe qu'un récepteur rejoint, ou où un émetteur
/// envoie). En 2022-7, une adresse sur chaque réseau (`red` par le port 1, `blue` par le port 2) ;
/// avec deux ports indépendants, une seule (`red`), par le port choisi (`port`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub direction: Direction,
    #[serde(default)]
    pub essence: Essence,
    pub red: SocketAddrV4,
    #[serde(default)]
    pub blue: Option<SocketAddrV4>,
    /// Le port média (1 ou 2), avec deux ports indépendants.
    #[serde(default = "first_port")]
    pub port: u8,
    /// La vidéo (« 1080i50 », « 2160p50 ») ; vide : le format maison en 1080.
    #[serde(default)]
    pub format: String,
    /// Le type de charge RTP ; 0 : selon l'essence (96 vidéo, 97 son, 100 données).
    #[serde(default)]
    pub payload_type: u8,
    /// Son (ST 2110-30) : les canaux (2 par défaut).
    #[serde(default = "two")]
    pub channels: u16,
    /// Son : 24 (L24, par défaut) ou 16 bits par échantillon.
    #[serde(default = "l24")]
    pub bits: u8,
    /// Son : la durée d'un paquet en µs (1000 par défaut, AES67 ; 125 pour le niveau B/C).
    #[serde(default = "one_ms")]
    pub ptime_us: u32,
    /// Reçu ou envoyé par le Core ; coupé : réglé seulement (aussi par NMOS, `master_enable`).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Le flux ST 2110 dont cette essence fait partie (sa vidéo, ses audios, ses ANC) ; vide :
    /// un flux à elle seule (les réglages d'avant les flux groupés).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Le nom de l'essence dans son flux (« programme », « ordres »), facultatif.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Reçu : la seule source acceptée par patte (multicast SSM : rouge, bleue) ; None : toutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Ipv4Addr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_blue: Option<Ipv4Addr>,
    /// Envoyé (vidéo) : le cadencement ST 2110-21, « N » (par défaut), « NL » ou « W ».
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pacing: String,
    /// Envoyé : un contrôleur NMOS peut aussi choisir les adresses (sinon, seulement couper ou
    /// rallumer l'émission).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nmos_addresses: bool,
    /// Vidéo : vide, non compressée (ST 2110-20) ; « jpegxs » : JPEG XS (ST 2110-22).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub codec: String,
    /// JPEG XS : bits par pixel (0 : 4, environ 5:1 ; le 4:2:2 10 bits non compressé en fait 20).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub bpp: f32,
    /// Reçu : qui l'a connecté en dernier (« nmos », ou le compte qui l'a réglé ici), et quand
    /// (ms). Tenu par le Core : ce que la page envoie est ignoré.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub set_by: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub set_at: i64,
    /// Reçu : le nom de l'émetteur branché (la ligne `s=` de son SDP, par NMOS ou un SDP importé).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sender: String,
    /// Envoyé : un flux du serveur envoyé à la place de celui d'une appli (comme une sortie SDI :
    /// `pattern/<id>`, `sdi/<carte>/<n>`, `stream-in/<id>`, `2110/<flux reçu>`) ; vide : le flux
    /// `2110/<flux>` qu'une appli écrit. Le même sur toutes les essences du flux.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feed: String,
    /// Envoyé : le plugin à qui le flux est réservé (lui seul le lance et l'arrête) ; vide : il
    /// envoie `feed`, choisi dans le Core. Le même sur toutes les essences du flux.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plugin: String,
    /// Envoyé (ANC) : l'essence existe dans le flux (un flux envoyé en a toujours une) mais n'est
    /// ni envoyée ni annoncée (NMOS) ; l'allumer ne change pas ses adresses.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unused: bool,
    /// Envoyé : son n° dans la convention multicast (F), le même sur ses essences ; 0 : donné par
    /// le Core (le premier libre).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub num: u32,
}

impl Flow {
    /// Le flux (vidéo, son ou ANC) auquel il appartient : son groupe, sinon lui-même.
    pub fn group_key(&self) -> &str {
        if self.group.is_empty() {
            &self.id
        } else {
            &self.group
        }
    }

    /// Les ports média de ses pattes (0 : port 1), dans l'ordre de ses adresses (`red`, puis
    /// `blue`). Envoyé : A + B s'il a deux adresses, sinon son port ; reçu en 2022-7 : rouge et
    /// bleu ; sinon son port.
    pub fn ports(&self, mode: MediaMode) -> Vec<usize> {
        let both = self.blue.is_some() && (mode == MediaMode::Redundant || self.direction == Direction::Output);
        if both {
            vec![0, 1]
        } else if self.port == 2 {
            vec![1]
        } else {
            vec![0]
        }
    }

    /// Sa norme : « 2110-20 » (vidéo), « 2110-22 » (JPEG XS), « 2110-30 » (son), « 2110-40 » (ANC).
    pub fn standard(&self) -> &'static str {
        match self.essence {
            Essence::Video if self.codec == "jpegxs" => "2110-22",
            Essence::Video => "2110-20",
            Essence::Audio => "2110-30",
            Essence::Data => "2110-40",
        }
    }
}

/// Les cartes DeckLink vues maintenant (leur id). Les flux d'une carte qui n'est plus vue sont
/// cachés partout où l'on liste les flux SDI, mais gardés dans les réglages : ils reviennent avec elle.
pub fn seen_cards() -> std::collections::HashSet<String> {
    decklink::detect().0.into_iter().map(|c| c.id).collect()
}

/// Le flux ST 2110 envoyé `group` comme destination d'une appli (`[outputs]`, ses Accès).
pub fn st2110_dest(group: &str) -> String {
    format!("2110:{group}")
}

impl HardwareConfig {
    /// Les flux MXL que lit chaque essence d'un flux envoyé : par id, le nom du flux MXL. Celui
    /// de l'appli (`2110/<id>`), ou, le flux réglé sur un flux du serveur, son image, ses sons
    /// (dans l'ordre : le premier son de la source sur le premier son envoyé…) et, pour une mire,
    /// son timecode ; sinon l'ANC reste celui de l'appli.
    pub fn send_flows(&self) -> std::collections::HashMap<String, String> {
        let mut m = std::collections::HashMap::new();
        for f in self.flows.iter().filter(|f| f.direction == Direction::Output) {
            m.insert(f.id.clone(), format!("2110/{}", f.id));
        }
        let mut groups: Vec<&str> = self.flows.iter().filter(|f| f.direction == Direction::Output).map(Flow::group_key).collect();
        groups.dedup();
        for g in groups {
            let members: Vec<&Flow> = self.flows.iter().filter(|f| f.direction == Direction::Output && f.group_key() == g).collect();
            let Some(feed) = members.iter().map(|f| f.feed.trim()).find(|x| !x.is_empty()) else { continue };
            let sounds = self.feed_sounds(feed);
            let mut k = 0;
            for f in members {
                match f.essence {
                    Essence::Video => {
                        m.insert(f.id.clone(), feed.to_string());
                    }
                    Essence::Audio => {
                        // Plus de sons envoyés que la source n'en a : du silence.
                        m.insert(f.id.clone(), sounds.get(k).cloned().unwrap_or_else(|| format!("{feed}/no-sound/{k}")));
                        k += 1;
                    }
                    // Une mire donne son timecode.
                    Essence::Data if feed.starts_with("pattern/") => {
                        m.insert(f.id.clone(), crate::patterns::data_of(feed));
                    }
                    Essence::Data => {}
                }
            }
        }
        m
    }

    /// Les flux son MXL d'un flux du serveur, dans l'ordre : ceux de son groupe pour un flux ST 2110
    /// reçu (`2110/<vidéo>` : ses sons `2110/<son>`), sinon `<flux>/audio`.
    pub(crate) fn feed_sounds(&self, feed: &str) -> Vec<String> {
        if let Some(id) = feed.strip_prefix("2110/") {
            if let Some(v) = self.flows.iter().find(|f| f.id == id && f.direction == Direction::Input) {
                return self
                    .flows
                    .iter()
                    .filter(|f| f.direction == Direction::Input && f.essence == Essence::Audio && f.group_key() == v.group_key())
                    .map(|f| format!("2110/{}", f.id))
                    .collect();
            }
        }
        // Un flux d'appli (`uuid:<image>`) : ses sons, à part (`uuid:<son>`).
        if let Some(v) = crate::sources::app_sounds(feed) {
            return v;
        }
        vec![crate::streams::audio_of(feed)]
    }

    /// Les sons de chaque flux ST 2110 reçu, par le flux MXL de chacune de ses essences
    /// (`2110/<essence>` → `2110/<son>`… : ce qu'une sortie lit à la place de `<flux>/audio`).
    pub(crate) fn received_sounds(&self) -> std::collections::HashMap<String, Vec<String>> {
        self.flows.iter().filter(|f| f.direction == Direction::Input).map(|f| (format!("2110/{}", f.id), self.feed_sounds(&format!("2110/{}", f.id)))).collect()
    }
}

impl Default for Flow {
    fn default() -> Flow {
        Flow {
            id: String::new(),
            name: String::new(),
            direction: Direction::default(),
            essence: Essence::default(),
            red: SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0),
            blue: None,
            port: 1,
            format: String::new(),
            payload_type: 0,
            channels: 2,
            bits: 24,
            ptime_us: 1000,
            enabled: true,
            group: String::new(),
            label: String::new(),
            source: None,
            source_blue: None,
            pacing: String::new(),
            nmos_addresses: false,
            codec: String::new(),
            bpp: 0.0,
            set_by: String::new(),
            set_at: 0,
            sender: String::new(),
            feed: String::new(),
            plugin: String::new(),
            unused: false,
            num: 0,
        }
    }
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn yes() -> bool {
    true
}

fn two() -> u16 {
    2
}

fn l24() -> u8 {
    24
}

fn one_ms() -> u32 {
    1000
}

impl Flow {
    /// Le flux dont elle fait partie.
    pub fn group_id(&self) -> &str {
        if self.group.is_empty() {
            &self.id
        } else {
            &self.group
        }
    }

    /// Reçu sans adresse : en attente d'une connexion (NMOS ou ici).
    pub fn unset(&self) -> bool {
        self.red.ip().is_unspecified()
    }

    /// Son nom pour les autres appareils (NMOS, SAP) : le flux, puis l'essence.
    pub fn display_name(&self, nth_audio: usize) -> String {
        let what = match self.essence {
            Essence::Video => return self.name.clone(),
            Essence::Audio if nth_audio > 1 => format!("Audio {nth_audio}"),
            Essence::Audio => "Audio".to_string(),
            Essence::Data => "ANC".to_string(),
        };
        if self.label.is_empty() {
            format!("{} · {what}", self.name)
        } else {
            format!("{} · {what} ({})", self.name, self.label)
        }
    }

    /// Reçu, vidéo non compressée, sans format réglé : le Core le cherche dans les paquets (un
    /// flux branché par NMOS ou par un SDP a le format de son SDP ; le JPEG XS ne se lit pas dans
    /// les paquets).
    pub fn detects(&self) -> bool {
        self.direction == Direction::Input && self.essence == Essence::Video && self.codec.is_empty() && self.format.trim().is_empty()
    }

    /// JPEG XS (ST 2110-22) : ses bits par pixel ; None : non compressé.
    pub fn jpegxs(&self) -> Option<f32> {
        (self.essence == Essence::Video && self.codec == "jpegxs").then_some(if self.bpp > 0.0 { self.bpp } else { 4.0 })
    }

    /// Le cadencement réglé ; vide : N, et W en IPMX (VSF TR-10-1, émetteur large).
    pub fn pacing_or(&self, ipmx: bool) -> &str {
        match self.pacing.as_str() {
            "" if ipmx => "W",
            "" => "N",
            p => p,
        }
    }

    /// Le cadencement dans le SDP (`TP=`).
    pub fn tp(&self, ipmx: bool) -> &'static str {
        match self.pacing_or(ipmx) {
            "NL" => "2110TPNL",
            "W" => "2110TPW",
            _ => "2110TPN",
        }
    }

    /// Le cadencement pour MTL.
    pub fn mtl_pacing(&self) -> strata_mtl::Pacing {
        match self.pacing.as_str() {
            "NL" => strata_mtl::Pacing::NarrowLinear,
            "W" => strata_mtl::Pacing::Wide,
            _ => strata_mtl::Pacing::Narrow,
        }
    }

    /// Le type de charge RTP envoyé. 96 sur un flux de son ou de données vient de l'ancien
    /// défaut (vidéo) : pris comme « selon l'essence ».
    pub fn pt(&self) -> u8 {
        match (self.essence, self.payload_type) {
            (Essence::Video, 0) => 96,
            (Essence::Audio, 0 | 96) => 97,
            (Essence::Data, 0 | 96) => 100,
            (_, p) => p,
        }
    }
}

/// Une seule écriture de `hardware.json` à la fois (la page Matériel, NMOS, le mode des cartes).
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Prend le droit d'écrire `hardware.json` (le relire, le changer, l'écrire).
pub fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// La révision de `hardware.json` : change à chaque écriture. La page Matériel la renvoie en
/// enregistrant, pour ne pas écraser ce qu'un autre (NMOS, un autre admin) a écrit entre-temps.
pub fn revision(data_dir: &Path) -> String {
    match std::fs::metadata(HardwareConfig::path(data_dir)) {
        Ok(m) => {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
            format!("{}.{}-{}", t.as_secs(), t.subsec_nanos(), m.len())
        }
        Err(_) => "0".into(),
    }
}

impl HardwareConfig {
    /// Son rang parmi les audios de son flux (1 pour le premier).
    pub fn nth_audio(&self, f: &Flow) -> usize {
        self.flows
            .iter()
            .filter(|o| o.group_id() == f.group_id() && o.direction == f.direction && o.essence == Essence::Audio)
            .position(|o| o.id == f.id)
            .map_or(1, |i| i + 1)
    }

    /// Son nom pour les autres appareils, et son étiquette de groupe NMOS (BCP-002-01 :
    /// « flux:essence »), pour que les contrôleurs montrent ses essences ensemble.
    pub fn nmos_names(&self, f: &Flow) -> (String, String) {
        let n = self.nth_audio(f);
        let what = match f.essence {
            Essence::Video => "Video".to_string(),
            Essence::Audio => format!("Audio {n}"),
            Essence::Data => "ANC".to_string(),
        };
        (f.display_name(n), format!("{}:{what}", f.name))
    }

    /// La vidéo d'un flux : son format (vide : le format par défaut, voir `idle_video`).
    pub fn video_of(&self, f: &Flow) -> Option<(u32, u32, (u32, u32), bool)> {
        if f.format.trim().is_empty() {
            let v = self.idle_video();
            Some((v.width, v.height, v.rate, v.interlaced))
        } else {
            parse_format(&f.format)
        }
    }

    /// La cadence interne, quand elle compte : sans synchro externe, c'est-à-dire ni PTP (l'heure
    /// suit les serveurs NTP) ni référence suivie par une carte SDI (genlock). None : la synchro
    /// est externe, chaque flux suit sa propre cadence.
    pub fn internal_rate(&self) -> Option<strata_core::timecode::TcRate> {
        let external = self.clock.source == clock::TimeSource::Ptp || self.cards.iter().any(|c| c.genlock);
        (!external).then_some(self.clock.house.rate)
    }

    /// Le format du noir tenu tant que rien n'arrive (une sortie qu'aucune appli n'alimente
    /// encore, une source dont le format n'est pas encore connu), et d'un flux sans format :
    /// en 1080 à la cadence interne sans synchro externe (entrelacé à 25 et 29,97), 1080i50
    /// sinon. Dès qu'un flux arrive, c'est son format qui compte.
    pub fn idle_video(&self) -> strata_mxl::Video {
        let (n, d) = self.internal_rate().map_or((25, 1), |r| r.ratio());
        let interlaced = matches!((n, d), (25, 1) | (30000, 1001));
        strata_mxl::Video { width: 1920, height: 1080, rate: (n as u32, d as u32), interlaced }
    }

    /// Les adresses des deux ports média (en DPDK, leur adresse fixe : le noyau ne les voit plus).
    pub fn media_ips(&self) -> [Option<Ipv4Addr>; 2] {
        let r = &self.network;
        let one = |iface: &str, address: &str| -> Option<Ipv4Addr> {
            if r.media_io == MediaIo::Dpdk {
                if iface.is_empty() {
                    return None;
                }
                st2110io::dpdk_address_now(iface, address).and_then(|a| st2110io::media_cidr(&a)).map(|x| x.0)
            } else if iface.is_empty() {
                None
            } else {
                net::interface_ip(iface)
            }
        };
        [one(&r.media1, &r.media1_address), one(&r.media2, &r.media2_address)]
    }
}

/// Le nom du format ST 2110 d'une vidéo du serveur, si un flux envoyé peut la suivre : une taille
/// de diffusion (celles de `parse_format`) à une cadence que MTL sait envoyer.
pub fn followable(v: &strata_mxl::Video) -> Option<String> {
    let f = (v.width, v.height, v.rate, v.interlaced);
    let name = crate::nmos::sdp::format_name(f);
    (parse_format(&name) == Some(f) && strata_mtl::has_rate(&strata_mtl::Video { width: v.width, height: v.height, rate: v.rate, interlaced: v.interlaced }))
        .then_some(name)
}

/// Les flux ST 2110 envoyés suivent le format de ce qu'ils envoient (la source du Core réglée, ou
/// ce qu'une appli écrit) : celui dont la source est à un autre format le prend dans les réglages,
/// avec les données annexes de son flux (elles vont à la cadence de l'image). Le flux se rouvre
/// alors à ce format, son SDP et NMOS suivent. Sans source (rien d'écrit), le dernier format
/// reste. Rend les flux changés : (nom, format d'avant, format pris).
pub fn follow_sources(cfg: &mut HardwareConfig, video_of_source: impl Fn(&str) -> Option<strata_mxl::Video>) -> Vec<(String, String, String)> {
    let sent = cfg.send_flows();
    let mut changes = Vec::new();
    for f in cfg.flows.iter().filter(|f| f.enabled && f.direction == Direction::Output && f.essence == Essence::Video) {
        let Some(v) = sent.get(&f.id).and_then(|name| video_of_source(name)) else { continue };
        if cfg.video_of(f) == Some((v.width, v.height, v.rate, v.interlaced)) {
            continue;
        }
        if let Some(name) = followable(&v) {
            changes.push((f.group_key().to_string(), f.name.clone(), f.format.clone(), name));
        }
    }
    for (group, _, _, name) in &changes {
        for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.group_key() == group && f.essence != Essence::Audio) {
            f.format = name.clone();
        }
    }
    changes.into_iter().map(|(_, flow, before, now)| (flow, before, now)).collect()
}

/// Une vidéo d'après son nom : « 1080i50 », « 720p59.94 », « 2160p25 ».
pub fn parse_format(s: &str) -> Option<(u32, u32, (u32, u32), bool)> {
    let s = s.trim().to_ascii_lowercase();
    let (h, rest, interlaced) = if let Some((h, r)) = s.split_once('i') {
        (h, r, true)
    } else {
        let (h, r) = s.split_once('p')?;
        (h, r, false)
    };
    let height: u32 = h.parse().ok()?;
    let width = match height {
        480 => 720,
        576 => 720,
        720 => 1280,
        1080 => 1920,
        2160 => 3840,
        4320 => 7680,
        _ => return None,
    };
    // En entrelacé, le nom donne les trames par seconde (1080i50 : 25 images).
    let field_rate: f64 = rest.parse().ok()?;
    let frame_rate = if interlaced { field_rate / 2.0 } else { field_rate };
    let rate = if (frame_rate - frame_rate.round()).abs() < 0.001 { (frame_rate.round() as u32, 1) } else { ((frame_rate.ceil() as u32) * 1000, 1001) };
    Some((width, height, rate, interlaced))
}

fn first_port() -> u8 {
    1
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PtpSettings {
    /// Domaine PTP (SMPTE ST 2059-2 : 127 par défaut).
    pub domain: u8,
    /// TAI − UTC en secondes (37 depuis 2017) : l'horloge du système est en UTC, PTP et RTP en TAI.
    pub tai_offset: u32,
    /// Le transport des messages : UDP/IPv4 (ST 2059-2, AES67), ou Ethernet (L2).
    pub transport: PtpTransport,
    /// La mesure du délai : bout à bout (E2E, avec un grandmaster ou des switchs « boundary »),
    /// ou pair à pair (P2P, des switchs « transparent » P2P).
    pub delay: PtpDelay,
    /// Les intervalles, en log2 de secondes (-3 : 8 par seconde ; 0 : une ; 1 : toutes les 2 s).
    /// Ceux des annonces doivent être ceux du grandmaster : ptp4l en déduit le délai au-delà
    /// duquel un maître est perdu, et le temps qu'il faut pour en retenir un.
    pub log_announce: i8,
    pub log_sync: i8,
    pub log_delay_req: i8,
    /// Annonces manquées avant de tenir le maître pour perdu.
    pub announce_timeout: u8,
    /// L'horodatage : par la carte réseau (précis, sa propre horloge), par le système (une carte
    /// sans horloge, une VM : le PTP est alors mesuré, pas suivi), ou selon la carte.
    pub timestamping: PtpStamping,
    /// La version des messages : 0 pour PTP 2.0 (IEEE 1588-2008, celle de ST 2059-2 et AES67),
    /// 1 pour 2.1 (IEEE 1588-2019). linuxptp 4 envoie du 2.1 par défaut, que des grandmasters et
    /// des switchs plus anciens ignorent (ses demandes de délai restent sans réponse).
    pub minor_version: u8,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PtpTransport {
    #[default]
    Udpv4,
    L2,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PtpDelay {
    #[default]
    E2e,
    P2p,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PtpStamping {
    #[default]
    Auto,
    Hardware,
    Software,
}

impl Default for PtpSettings {
    fn default() -> Self {
        // SMPTE ST 2059-2.
        PtpSettings {
            domain: 127,
            tai_offset: 37,
            transport: PtpTransport::Udpv4,
            delay: PtpDelay::E2e,
            log_announce: -2,
            log_sync: -3,
            log_delay_req: -3,
            announce_timeout: 3,
            timestamping: PtpStamping::Auto,
            minor_version: 0,
        }
    }
}

fn is_multicast(a: &SocketAddrV4) -> bool {
    a.ip().is_multicast() && a.port() > 0
}

impl HardwareConfig {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("hardware.json")
    }

    /// Lu une fois par révision du fichier (le gardien, les alertes, NMOS et les pages le
    /// demandent souvent) : ensuite, une copie de ce qui est en mémoire.
    pub fn load(data_dir: &Path) -> Self {
        type Seen = std::collections::HashMap<PathBuf, (String, HardwareConfig)>;
        static CACHE: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
        let path = Self::path(data_dir);
        let rev = revision(data_dir);
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let map = cache.get_or_insert_with(Default::default);
        if let Some((r, cfg)) = map.get(&path) {
            if *r == rev {
                return cfg.clone();
            }
        }
        let mut cfg: HardwareConfig = strata_core::files::read_json(&path).unwrap_or_default();
        // Pas encore de réglages : aucune entrée NDI choisie (`ndi_in::migrate` reprend celles d'avant).
        if !path.exists() {
            cfg.ndi_inputs = Some(Vec::new());
        }
        // Les flux envoyés d'avant (son seul, un son…) : vus complets (vidéo, deux sons, ANC).
        cfg.ensure_ids();
        cfg.normalize_senders();
        cfg.adopt_convention();
        cfg.normalize_receivers();
        convention::fill_numbers(&mut cfg);
        map.insert(path, (rev, cfg.clone()));
        cfg
    }

    /// Un récepteur n'a plus d'interrupteur : il reçoit dès qu'il a des adresses (branché à la main
    /// ou par NMOS) et ne rejoint aucun groupe sans elles. Seul un contrôleur NMOS le débranche en
    /// gardant ses adresses ; un récepteur coupé à la main d'avant (adresses gardées) est rebranché.
    pub fn normalize_receivers(&mut self) {
        for f in self.flows.iter_mut().filter(|f| f.direction == Direction::Input) {
            if f.unset() {
                f.enabled = false;
            } else if !f.enabled && f.set_by != "nmos" {
                f.enabled = true;
            }
        }
    }

    /// Chaque flux envoyé est une vidéo (2110-20 ou -22), deux sons (2110-30) et une ANC (2110-40),
    /// allumée ou non (`unused`). Les réglages d'avant (son seul, un son, plusieurs ANC…) sont
    /// complétés ou réduits, toujours de la même façon (identifiants, adresses de la convention multicast)
    /// : relus deux fois, ils donnent les mêmes flux. Vrai si quelque chose a changé.
    pub fn normalize_senders(&mut self) -> bool {
        let out = |f: &Flow| f.direction == Direction::Output;
        let mut groups: Vec<String> = Vec::new();
        for f in self.flows.iter().filter(|f| out(f)) {
            if !groups.iter().any(|g| g == f.group_key()) {
                groups.push(f.group_key().to_string());
            }
        }
        let mut changed = false;
        // Les essences ajoutées prennent les adresses de la convention (sans elle, des réglages
        // d'avant : les adresses libres suivantes, que `adopt_convention` remplace ensuite).
        let conv = (self.convention.prefix != 0).then(|| self.convention.clone());
        let nums = convention::numbers(self);
        for g in groups {
            let at = self.flows.iter().position(|f| out(f) && f.group_key() == g).unwrap_or(0);
            let members: Vec<Flow> = self.flows.iter().filter(|f| out(f) && f.group_key() == g).cloned().collect();
            let pick = |e: Essence, n: usize| members.iter().filter(|f| f.essence == e).take(n).cloned().collect::<Vec<_>>();
            let (video, audio, data) = (pick(Essence::Video, 1), pick(Essence::Audio, 2), pick(Essence::Data, 1));
            if video.len() == 1 && audio.len() == 2 && data.len() == 1 && members.len() == 4 && members.iter().all(|f| f.group == g) {
                continue;
            }
            changed = true;
            let first = members[0].clone();
            let mut ids: HashSet<String> = self.flows.iter().map(|f| f.id.clone()).collect();
            let mut fresh = |stem: String| {
                let mut id = stem.clone();
                let mut n = 2;
                while ids.contains(&id) {
                    id = format!("{stem}{n}");
                    n += 1;
                }
                ids.insert(id.clone());
                id
            };
            // Les adresses libres suivantes, après la dernière du flux.
            let mut taken: HashSet<Ipv4Addr> = self.flows.iter().flat_map(|f| [Some(*f.red.ip()), f.blue.map(|b| *b.ip())]).flatten().collect();
            let mut red = members.iter().map(|f| *f.red.ip()).max().unwrap_or(Ipv4Addr::new(239, 30, 0, 0));
            let mut blue = members.iter().filter_map(|f| f.blue.map(|b| *b.ip())).max().unwrap_or(Ipv4Addr::new(239, 40, 0, 0));
            let port = first.red.port();
            let n = nums.get(&g).copied().unwrap_or(0);
            let mut next = |essence: Essence, slot: convention::Slot, id: String| {
                let planned = conv.as_ref().and_then(|c| convention::legs(c, slot, convention::part_of(&Flow { essence, ..Flow::default() }), &first, n));
                let (r, b) = match planned {
                    Some(p) => p,
                    None => {
                        red = next_free(red, &taken);
                        taken.insert(red);
                        let b = first.blue.is_some().then(|| {
                            blue = next_free(blue, &taken);
                            taken.insert(blue);
                            SocketAddrV4::new(blue, port)
                        });
                        (SocketAddrV4::new(red, port), b)
                    }
                };
                Flow {
                    id,
                    essence,
                    red: r,
                    blue: b,
                    label: String::new(),
                    format: if essence == Essence::Audio { String::new() } else { first.format.clone() },
                    payload_type: 0,
                    pacing: String::new(),
                    codec: String::new(),
                    bpp: 0.0,
                    unused: false,
                    ..first.clone()
                }
            };
            let mut video = video;
            if video.is_empty() {
                let mut v = next(Essence::Video, convention::Slot::Video, fresh(format!("{g}-video")));
                v.format = String::new();
                video.push(v);
            }
            let mut audio = audio;
            while audio.len() < 2 {
                let stem = if audio.is_empty() { format!("{g}-audio") } else { format!("{g}-audio2") };
                let slot = if audio.is_empty() { convention::Slot::Audio1 } else { convention::Slot::Audio2 };
                let mut a = next(Essence::Audio, slot, fresh(stem));
                if let Some(o) = audio.first() {
                    (a.channels, a.bits, a.ptime_us) = (o.channels, o.bits, o.ptime_us);
                }
                audio.push(a);
            }
            let mut data = data;
            if data.is_empty() {
                let mut d = next(Essence::Data, convention::Slot::Anc, fresh(format!("{g}-anc")));
                d.unused = true;
                data.push(d);
            }
            let mut set: Vec<Flow> = video.into_iter().chain(audio).chain(data).collect();
            for f in &mut set {
                f.group = g.clone();
                if f.essence != Essence::Data {
                    f.unused = false;
                }
            }
            self.flows.retain(|f| !(out(f) && f.group_key() == g));
            let at = at.min(self.flows.len());
            self.flows.splice(at..at, set);
        }
        changed
    }

    /// Des réglages d'avant la convention multicast (lus sans elle) : elle prend ses valeurs par
    /// défaut et les flux envoyés la suivent (rien n'était en production : pas de reprise).
    pub fn adopt_convention(&mut self) {
        if self.convention.prefix != 0 {
            return;
        }
        let c = convention::Convention::default();
        self.convention = c.clone();
        convention::reassign(self, &c, false);
    }

    /// Des identifiants à tous les flux (`flow-1`, `flow-2`…), uniques.
    fn ensure_ids(&mut self) {
        let mut taken = HashSet::new();
        for f in &mut self.flows {
            if f.id.trim().is_empty() || !taken.insert(f.id.clone()) {
                let mut n = 1;
                while taken.contains(&format!("flow-{n}")) {
                    n += 1;
                }
                f.id = format!("flow-{n}");
                taken.insert(f.id.clone());
            }
        }
    }

    /// Nettoie et vérifie ; `detected` : les cartes vues, pour ce que chaque connecteur peut faire.
    pub fn check(&mut self, detected: &[decklink::DetectedCard]) -> Result<(), String> {
        self.ensure_ids();
        self.normalize_senders();
        let mut ids = HashSet::new();
        for c in &mut self.cards {
            c.name = c.name.trim().to_string();
            if c.id.trim().is_empty() || !ids.insert(c.id.clone()) {
                return Err("each card is set once".into());
            }
            // Une demi-image du plus grand format calé sur une REF (1080 à 50 Hz : 2640 × 1125 / 2).
            if c.genlock_offset.abs() > 1_485_000 {
                return Err(format!("{}: the genlock offset is out of range", c.name));
            }
            if let Some(d) = detected.iter().find(|d| d.id == c.id) {
                if c.connectors.len() > d.connectors as usize {
                    return Err(format!("{} has {} connectors", d.model_name, d.connectors));
                }
                for (i, k) in c.connectors.iter().enumerate() {
                    let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
                    let ok = match k.function {
                        Function::Input => port != decklink::Port::Out,
                        Function::Output => port != decklink::Port::In,
                        Function::Unused => true,
                    };
                    if !ok {
                        return Err(format!(
                            "SDI {} of {} cannot be an {}",
                            i + 1,
                            d.model_name,
                            if k.function == Function::Input { "input" } else { "output" }
                        ));
                    }
                }
            }
            for k in &mut c.connectors {
                k.name = k.name.trim().to_string();
            }
        }
        let r = &self.network;
        // Des noms d'interface Linux : ils partent dans les fichiers de chrony et de ptp4l (root).
        for (role, name) in
            [("management", &r.management), ("NDI", &r.ndi), ("media 1", &r.media1), ("media 2", &r.media2), ("PTP", &r.ptp), ("NMOS", &self.nmos.interface)]
        {
            if name.len() > 15 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
                return Err(format!("the {role} interface is not an interface name: {name}"));
            }
        }
        if !r.media1.is_empty() && r.media1 == r.media2 {
            return Err("the two media ports need two different interfaces".into());
        }
        let redundant = r.media_mode == MediaMode::Redundant;
        let net_b = r.receives_b();
        let discovery = self.ndi.discovery.trim().to_string();
        if !discovery.chars().all(|c| c.is_ascii_alphanumeric() || ".-:, ".contains(c)) {
            return Err("the NDI discovery servers are addresses separated by commas".into());
        }
        self.ndi.discovery = discovery;
        self.ndi.machine = self.ndi.machine.trim().to_string();
        ndi_out::check(&mut self.ndi_outputs)?;
        if let Some(l) = &mut self.ndi_inputs {
            ndi_in::check(l)?;
        }
        let mut used = HashSet::new();
        for f in &mut self.flows {
            f.name = f.name.trim().to_string();
            f.label = f.label.trim().to_string();
            if f.name.is_empty() {
                return Err("each flow needs a name".into());
            }
            if !f.group.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) || f.group.len() > 64 {
                return Err(format!("{}: bad flow group", f.name));
            }
            if !["", "N", "NL", "W"].contains(&f.pacing.as_str()) {
                return Err(format!("{}: the pacing is N, NL or W", f.name));
            }
            if !["", "jpegxs"].contains(&f.codec.as_str()) {
                return Err(format!("{}: the codec is jpegxs, or none (uncompressed)", f.name));
            }
            if f.essence != Essence::Video {
                f.codec.clear();
            }
            f.bpp = if f.codec.is_empty() {
                0.0
            } else if f.bpp > 0.0 {
                f.bpp.clamp(0.5, 16.0)
            } else {
                0.0
            };
            if f.direction == Direction::Output {
                f.source = None;
                f.source_blue = None;
            } else {
                f.pacing.clear();
                f.nmos_addresses = false;
            }
            // Reçu sans adresse : en attente d'une connexion, donc ni reçu ni vérifié.
            // Son adresse sur le réseau B peut être préparée avant.
            if f.direction == Direction::Input && f.unset() {
                f.enabled = false;
                if f.blue.is_some_and(|b| b.ip().is_unspecified()) {
                    f.blue = None;
                }
                if f.blue.is_some_and(|b| !is_multicast(&b)) {
                    return Err(format!("{}: the blue address must be multicast (224.0.0.0 to 239.255.255.255) with a port", f.name));
                }
                continue;
            }
            if f.direction == Direction::Output {
                // Un flux envoyé choisit ses réseaux : A (rouge, port 1), B (bleu, port 2 : son
                // adresse dans `red`), ou A + B (2022-7, les deux adresses).
                if f.blue.is_some() {
                    f.port = 1;
                } else if !(1..=2).contains(&f.port) {
                    return Err(format!("{}: the media port is 1 or 2", f.name));
                }
            } else if redundant {
                // Un récepteur peut n'écouter que le rouge (branché par NMOS sur un émetteur sans 2022-7).
                f.port = 1;
            } else {
                // Une adresse écoutée, par le port choisi ; celle du réseau B (`blue`) attend le 2022-7.
                if !(1..=2).contains(&f.port) {
                    return Err(format!("{}: the media port is 1 or 2", f.name));
                }
            }
            for (leg, a) in [("red", Some(f.red)), ("blue", f.blue)] {
                let Some(a) = a else { continue };
                if !is_multicast(&a) {
                    return Err(format!("{}: the {leg} address must be multicast (224.0.0.0 to 239.255.255.255) with a port", f.name));
                }
                // Une adresse sert une fois par sens (un flux envoyé peut être reçu en retour). Un
                // récepteur éteint (débranché par NMOS) garde la sienne sans la réserver.
                // Une adresse préparée pour un réseau B absent non plus.
                let held = (f.enabled && (leg == "red" || net_b)) || f.direction == Direction::Output;
                if held && !used.insert((f.direction, a)) {
                    return Err(format!("{a} is used by two flows"));
                }
            }
        }
        for (v, what) in [(self.ptp.log_announce, "announce"), (self.ptp.log_sync, "sync"), (self.ptp.log_delay_req, "delay request")] {
            if !(-7..=4).contains(&v) {
                return Err(format!("the PTP {what} interval is out of range"));
            }
        }
        if self.ptp.minor_version > 1 {
            return Err("the PTP version is 2.0 or 2.1".into());
        }
        if !(2..=10).contains(&self.ptp.announce_timeout) {
            return Err("the PTP announce timeout is 2 to 10 announces".into());
        }
        if self.ptp.domain > 127 {
            return Err("the PTP domain goes from 0 to 127".into());
        }
        if self.ptp.tai_offset > 100 {
            return Err("the TAI offset is in seconds (37 since 2017)".into());
        }
        self.clock.check()?;
        Ok(())
    }
}

/// L'adresse multicast libre suivante après `ip` (dernier octet + 1, puis l'avant-dernier).
fn next_free(ip: Ipv4Addr, taken: &HashSet<Ipv4Addr>) -> Ipv4Addr {
    let mut p = ip.octets();
    for _ in 0..4096 {
        p[3] = p[3].wrapping_add(1);
        if p[3] == 0 || p[3] == 255 {
            p[3] = 1;
            p[2] = p[2].wrapping_add(1);
        }
        let a = Ipv4Addr::from(p);
        if !taken.contains(&a) {
            return a;
        }
    }
    ip
}

/// Les endroits où Desktop Video installe sa bibliothèque.
const DESKTOP_VIDEO: &[&str] = &[
    "/usr/lib/libDeckLinkAPI.so",
    "/usr/lib64/libDeckLinkAPI.so",
    "/usr/lib/x86_64-linux-gnu/libDeckLinkAPI.so",
    "/usr/lib/aarch64-linux-gnu/libDeckLinkAPI.so",
];

/// Un connecteur en entrée que la carte ne sait plus capter (passée en full duplex : la sortie
/// d'une paire) redevient une sortie ; une sortie qui ne sait plus envoyer, sans rôle. Vrai si
/// quelque chose a changé.
fn fit_to_cards(cfg: &mut HardwareConfig, cards: &[decklink::DetectedCard]) -> bool {
    let mut changed = false;
    for c in &mut cfg.cards {
        let Some(d) = cards.iter().find(|d| d.id == c.id) else { continue };
        for (i, k) in c.connectors.iter_mut().enumerate() {
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            if k.function == Function::Input && port == decklink::Port::Out {
                k.function = Function::Output;
                k.auto_since = None;
                changed = true;
            } else if k.function == Function::Output && port == decklink::Port::In {
                k.function = Function::Unused;
                changed = true;
            }
        }
    }
    changed
}

fn snapshot(s: &Shared) -> Value {
    let mut cfg = HardwareConfig::load(&s.data_dir);
    let (cards, version, fake) = decklink::detect();
    fit_to_cards(&mut cfg, &cards);
    let path = DESKTOP_VIDEO.iter().find(|p| Path::new(p).exists());
    let ndi = match ndi::runtime() {
        Ok((path, version)) => json!({"path": path, "version": version}),
        Err(e) => json!({"error": e}),
    };
    json!({
        "config": cfg,
        "revision": revision(&s.data_dir),
        "decklink": {
            "built": strata_decklink::BUILT,
            "driver": path.is_some() || fake,
            "driverPath": path,
            "version": version,
            "fake": fake,
            "cards": cards,
            "diagnosis": decklink::diagnose(),
        },
        "models": decklink::MODELS,
        "nics": media::nics_with_dpdk(&cfg),
        // L'horloge de l'hôte (ptp_kvm, dans une VM) : le PTP peut venir de lui.
        "ptpKvm": ptp_kvm::device(),
        // Les ports média tels que MTL les prend (leur adresse, ou ce qui manque), et pourquoi il
        // ne tourne pas.
        // Le mode sûr de MTL (DPDK) : noté (`safe`), et pris par ce lancement (`safeOpen`).
        "media": {
            "ports": st2110io::port_report(&cfg),
            "problem": s.st2110.problem(),
            "active": s.st2110.active(),
            "safe": mtl_safe::read(&s.data_dir),
            "safeOpen": s.st2110.safe_open(),
        },
        "gpus": gpu::detect(),
        "ndi": ndi,
    })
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
        .route("/api/hardware/outputs/{card}/{n}/source", axum::routing::put(set_output_source))
        .route("/api/hardware/flows/{id}/feed", axum::routing::put(set_flow_feed))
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
        .route("/api/hardware/sap", get(sap_state))
        .route("/api/hardware/ip", get(ip_state))
        .route("/api/hardware/ip/confirm", axum::routing::post(ip_confirm))
        .route("/api/hardware/ip/revert", axum::routing::post(ip_revert))
        .route("/api/hardware/ip/{name}", axum::routing::put(ip_set))
        .route("/api/hardware/flows/{id}/preview.jpg", get(flow_preview))
        .route("/api/hardware/flows/{id}/sdp", get(flow_sdp))
        .route("/api/hardware/sdp", axum::routing::post(read_sdp))
}

/// Tient les captures en accord avec les réglages et les cartes présentes (bloquant).
/// Une réconciliation à la fois (le gardien, un enregistrement, NMOS, le mode d'une carte).
static RECONCILE: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Avant d'arrêter les entrées et sorties : une réconciliation en cours finit, aucune ne suit.
pub fn stop_reconciling(s: &crate::state::AppState) {
    s.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    drop(RECONCILE.lock().unwrap_or_else(|e| e.into_inner()));
}

pub fn reconcile_inputs(s: &crate::state::AppState) {
    let _one = RECONCILE.lock().unwrap_or_else(|e| e.into_inner());
    if s.stopping.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mut cfg = HardwareConfig::load(&s.data_dir);
    // Les flux ST 2110 envoyés prennent le format de leur source (voir `follow_sources`).
    if let Some(mxl) = mxl_of(s) {
        let video = |name: &str| {
            let id = crate::sources::flow_of(name);
            mxl.is_active(id).then(|| mxl.video_of(id)).flatten()
        };
        if !follow_sources(&mut cfg, video).is_empty() {
            // Sur les réglages relus sous le verrou : un enregistrement fait entre-temps n'est pas perdu.
            let _w = write_lock();
            cfg = HardwareConfig::load(&s.data_dir);
            let followed = follow_sources(&mut cfg, video);
            match strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &cfg, false) {
                Ok(()) => {
                    s.revs.bump("hardware");
                    for (flow, before, now) in &followed {
                        tracing::info!(
                            "ST 2110 {flow} : sa source est en {now}, le flux la suit (avant {})",
                            if before.is_empty() { "the default format" } else { before }
                        );
                    }
                }
                // Pas enregistré : les réglages d'avant restent (le flux envoie du noir, et le dit).
                Err(e) => {
                    tracing::warn!("ST 2110 : impossible d'enregistrer le format des flux qui suivent leur source : {e}");
                    cfg = HardwareConfig::load(&s.data_dir);
                }
            }
        }
    }
    let (detected, _, simulated) = decklink::detect();
    let tz = s.config.load().timezone.clone();
    // Les connecteurs libres écoutent (avec MXL : le Core tient les entrées et les sorties).
    let mxl = mxl_of(s);
    let writing = |name: &str| mxl.as_ref().is_some_and(|m| m.is_active(crate::sources::flow_of(name)));
    // Le rôle de chaque connecteur, d'après ce qu'il reçoit et ce qu'il envoie.
    cfg = keep_roles_now(s, &detected, simulated, &writing).unwrap_or(cfg);
    // Une entrée rendue inactive (Sources) n'est pas captée ; un connecteur libre écoute toujours.
    let off = crate::sources::inactive_sdi(&s.data_dir);
    let is_input = |card: &str, n: u32| {
        cfg.cards.iter().find(|c| c.id == card).and_then(|c| c.connectors.get(n as usize - 1)).is_some_and(|k| k.function == Function::Input)
    };
    let listen: Option<&dyn Fn(&str) -> bool> = if mxl.is_some() { Some(&writing) } else { None };
    s.captures.reconcile(
        capture::wanted(&cfg, &detected, simulated, &tz, listen)
            .into_iter()
            .filter(|w| !(is_input(&w.card, w.connector) && off.contains(&format!("sdi/{}/{}", w.card, w.connector))))
            .collect(),
    );
    s.playouts.reconcile(playout::wanted(&cfg, &detected, simulated, &writing));
    // La règle d'activation (`flows::rule`) : ce qui tourne, d'après les réglages et les liens du
    // moment (les réglages ne sont pas réécrits).
    tell_missing_roles(&cfg);
    let rule = crate::flows::applying(s);
    crate::flows::effective_hw(&mut cfg, &rule, &crate::flows::dest_pins(&s.data_dir), &writing);
    let mtl = match s.mtl.get() {
        Some(Ok(_)) => Ok(()),
        Some(Err(e)) => Err(e.clone()),
        None => Err("not loaded yet".to_string()),
    };
    // ST 2110 coupé (Réglages › Fonctions) : MTL fermé, aucun flux. JPEG XS coupé : ses flux
    // arrêtés.
    let (st2110, jpegxs) = (s.features.on(crate::features::ST2110), s.features.on(crate::features::JPEGXS));
    // IPMX : les émetteurs sans cadencement réglé passent en W (VSF TR-10-1).
    let ipmx = s.features.on(crate::features::IPMX);
    let st2110_cfg = if st2110 && (jpegxs || cfg.flows.iter().all(|f| f.jpegxs().is_none())) && !ipmx {
        std::borrow::Cow::Borrowed(&cfg)
    } else {
        let mut c = cfg.clone();
        if !st2110 {
            c.network.media_io = MediaIo::Off;
        }
        if !jpegxs {
            for f in c.flows.iter_mut().filter(|f| f.jpegxs().is_some()) {
                f.enabled = false;
            }
        }
        if ipmx {
            for f in c.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.pacing.is_empty()) {
                f.pacing = "W".into();
            }
        }
        std::borrow::Cow::Owned(c)
    };
    let refclk = ipmx.then(|| crate::nmos::refclk(s, &cfg, &cfg.network.media1));
    // MTL n'a pas démarré en DPDK au lancement : le Core redémarre en mode sûr.
    if s.st2110.apply(&st2110_cfg, mtl, mxl_of(s), refclk, &s.data_dir, s.started_at.elapsed()) {
        s.ask_restart();
    }
    // NDI coupé (Réglages › Fonctions) : aucune destination.
    let ndi_wanted = if s.features.on(crate::features::NDI) { ndi_out::wanted(&cfg) } else { Vec::new() };
    s.ndi_outputs.reconcile(ndi_wanted, mxl_of(s));
    crate::patterns::reconcile(s);
    crate::streams::reconcile(s);
}

/// Met les entrées et les flux en accord avec les réglages, sans attendre : pour qui répond avant
/// (une route NMOS). Les demandes faites pendant qu'une attend encore n'en font qu'une, qui lit les
/// réglages en partant (donc les dernières).
pub fn reconcile_soon(s: &crate::state::Shared) {
    static PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if PENDING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let s = s.clone();
    let spawned = std::thread::Builder::new().name("reconcile".into()).spawn(move || {
        PENDING.store(false, std::sync::atomic::Ordering::SeqCst);
        reconcile_inputs(&s);
    });
    if spawned.is_err() {
        PENDING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Depuis quand chaque entrée est sans signal (ms), d'un tour du gardien à l'autre.
static QUIET: std::sync::Mutex<Option<HashMap<String, i64>>> = std::sync::Mutex::new(None);

/// Met le rôle des connecteurs à jour (`auto_roles`) d'après les captures et l'état des cartes ;
/// enregistré s'il change. Une entrée apparue est active : un « coupée » d'avant est oublié.
/// Rend les réglages relus (None : rien n'a changé).
fn keep_roles_now(s: &crate::state::AppState, detected: &[decklink::DetectedCard], simulated: bool, writing: &dyn Fn(&str) -> bool) -> Option<HardwareConfig> {
    let listened = s.captures.list();
    // Ses lecteurs : par la mémoire partagée, et par MXL (les plugins).
    let readers = crate::sources::quota::readers();
    let heard = |card: &str, n: u32| match listened.iter().find(|x| x.card == card && x.connector == n && !x.simulated && x.state != capture::CaptureState::Off)
    {
        Some(x) => Heard {
            signal: x.signal,
            pictures: x.signal == Some(true) && x.frames > 0,
            read: !x.readers.is_empty() || readers.contains_key(&format!("sdi/{card}/{n}")),
        },
        // Pas captée : ce que dit l'état de la carte.
        None => {
            let signal = detected.iter().find(|d| d.id == card).and_then(|d| d.signals.get(n as usize - 1).copied().flatten());
            Heard { signal, pictures: signal == Some(true), read: false }
        }
    };
    let _w = write_lock();
    let mut cfg = HardwareConfig::load(&s.data_dir);
    let mut quiet = QUIET.lock().unwrap_or_else(|e| e.into_inner());
    let (appeared, changed) = auto_roles(&mut cfg, detected, simulated, &heard, writing, quiet.get_or_insert_with(HashMap::new), crate::logs::now_ms());
    drop(quiet);
    if !changed {
        return None;
    }
    if let Err(e) = strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &cfg, false) {
        tracing::warn!("hardware.json : {e}");
        return None;
    }
    for key in &appeared {
        if let Err(e) = crate::sources::meta::update(&s.data_dir, key, |m| {
            if m.enabled == Some(false) {
                m.enabled = None;
            }
        }) {
            tracing::warn!("{key} : {e}");
        }
    }
    s.revs.bump("hardware");
    if !appeared.is_empty() {
        s.revs.bump("sources");
    }
    Some(cfg)
}

/// Les entrées captées : signal, format, images par seconde, applis qui les lisent.
async fn inputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    // Les connecteurs libres à l'écoute ne sont pas des entrées.
    let cfg = HardwareConfig::load(&s.data_dir);
    let is_input = |card: &str, n: u32| {
        cfg.cards.iter().find(|c| c.id == card).and_then(|c| c.connectors.get(n as usize - 1)).is_some_and(|k| k.function == Function::Input)
    };
    // Une carte qui n'est plus vue : ses entrées sont cachées (gardées dans les réglages).
    let seen = seen_cards();
    let mut list: Vec<_> = s.captures.list().into_iter().filter(|i| seen.contains(&i.card) && (i.simulated || is_input(&i.card, i.connector))).collect();
    // Les entrées coupées (Sources) : montrées, pour les rallumer.
    let off = crate::sources::inactive_sdi(&s.data_dir);
    for c in cfg.cards.iter().filter(|c| seen.contains(&c.id)) {
        for (i, k) in c.connectors.iter().enumerate() {
            let n = i as u32 + 1;
            if k.function == Function::Input && off.contains(&format!("sdi/{}/{n}", c.id)) && !list.iter().any(|x| x.card == c.id && x.connector == n) {
                list.push(capture::Status { card: c.id.clone(), connector: n, state: capture::CaptureState::Off, ..Default::default() });
            }
        }
    }
    list.sort_by(|a, b| (&a.card, a.connector).cmp(&(&b.card, b.connector)));
    for r in list.iter_mut().flat_map(|i| i.readers.iter_mut()) {
        r.name = s.apps.get(&r.app).map(|a| a.manifest.name);
    }
    Ok(Json(json!({ "inputs": list })))
}

/// MXL, s'il a été ouvert au démarrage.
pub fn mxl_of(s: &crate::state::AppState) -> Option<std::sync::Arc<strata_mxl::Mxl>> {
    s.mxl.get().and_then(|r| r.as_ref().ok().cloned())
}

/// Le flux MXL d'une sortie SDI ou d'un flux ST 2110 : écrit par l'appli qui envoie.
pub fn out_flow(name: &str) -> strata_mxl::Uuid {
    strata_mxl::flow_id(name)
}

/// Ce qu'une appli écrit dans un flux MXL de sortie : actif ou non, son format.
fn published_mxl(mxl: &strata_mxl::Mxl, id: strata_mxl::Uuid) -> Value {
    if !mxl.is_active(id) {
        return json!({"sending": false, "mxlFlow": id.to_string()});
    }
    // La description du flux suffit (pas de lecteur ouvert à chaque requête).
    let format = mxl.video_of(id).map(|v| {
        let rate = v.rate.0 as f64 / v.rate.1.max(1) as f64 * if v.interlaced { 2.0 } else { 1.0 };
        let rate = (rate * 100.0).round() / 100.0;
        format!("{}{}{}", v.height, if v.interlaced { 'i' } else { 'p' }, if rate.fract() == 0.0 { format!("{rate:.0}") } else { format!("{rate}") })
    });
    json!({"sending": true, "mxlFlow": id.to_string(), "format": format, "appName": mxl.flow_label(id)})
}

/// L'image la plus récente d'une entrée, en petit (JPEG), une par seconde pour tous.
async fn preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((card, n)): UrlPath<(String, u32)>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    let key = format!("in/{card}/{n}");
    preview::answer(q.on(), move || {
        let feed = match (s.captures.mxl_flow_of(&card, n).and_then(|f| f.parse().ok()), mxl_of(&s)) {
            (Some(id), Some(mxl)) => Some(preview::Feed::Mxl { mxl, id, reader: None, last: None }),
            _ => s.captures.share_of(&card, n).map(preview::Feed::share),
        };
        let feed = feed.ok_or("this input is not captured")?;
        s.previews.jpeg(&key, || feed)
    })
    .await
}

#[derive(Deserialize)]
struct ProfileBody {
    card: String,
    profile: String,
}

/// Change le mode des connecteurs d'une carte (half duplex : chacun à part ; full duplex : par
/// paires, une entrée et sa sortie). Les captures de la carte s'arrêtent le temps du changement.
async fn decklink_profile(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<ProfileBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let what = format!("{} passée en {}", b.card, b.profile);
    let v = blocking(move || {
        let (cards, _, simulated) = decklink::detect();
        let card = cards.iter().find(|c| c.id == b.card).ok_or("no such card")?;
        // Le gardien ne rouvre rien pendant le changement de mode.
        let one = RECONCILE.lock().unwrap_or_else(|e| e.into_inner());
        s2.captures.stop_all();
        s2.playouts.stop_all();
        let r = decklink::set_card_profile(card, &b.profile, simulated);
        drop(one);
        let (cards, _, _) = decklink::detect();
        {
            let _w = write_lock();
            let mut cfg = HardwareConfig::load(&s2.data_dir);
            if fit_to_cards(&mut cfg, &cards) {
                strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false)
                    .map_err(|e| format!("cannot save the hardware settings: {e}"))?;
            }
        }
        reconcile_inputs(&s2);
        r?;
        Ok::<_, String>(snapshot(&s2))
    })
    .await?
    .map_err(bad)?;
    tracing::info!("carte DeckLink {what} par {}", me.username);
    Ok(Json(v))
}

/// Ce qu'une appli publie dans un partage de sortie : qui, quel format, quel timecode.
fn published(path: &Path, s: &crate::state::AppState) -> Value {
    let Ok(r) = strata_share::Reader::observe(path) else {
        return json!({"sending": false, "share": path});
    };
    if r.gone() {
        return json!({"sending": false, "share": path});
    }
    let pid = r.writer_pid();
    // L'appli : STRATA_APP_ID dans l'environnement du processus (lancé par le Core).
    let app = std::fs::read(format!("/proc/{pid}/environ"))
        .ok()
        .and_then(|env| env.split(|&b| b == 0).find_map(|kv| kv.strip_prefix(b"STRATA_APP_ID=").map(|v| String::from_utf8_lossy(v).into_owned())));
    let name = app.as_deref().and_then(|a| s.apps.get(a)).map(|a| a.manifest.name);
    let f = r.info();
    json!({
        "sending": true,
        "share": path,
        "app": app,
        "appName": name,
        "format": f.map(|f| capture::format_name(&f.info)),
        "timecode": f.and_then(|f| f.info.timecode).map(|t| capture::tc_text(&t)),
    })
}

/// La référence d'une carte : présente, son format, calée depuis quand, ses pertes de calage
/// sur 24 h, et la gigue mesurée de ses sorties (µs, une valeur par seconde).
async fn card_reference(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(card): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let (cards, _, simulated) = decklink::detect();
        let d = cards.iter().find(|c| c.id == card).ok_or((StatusCode::NOT_FOUND, "no such card".to_string()))?;
        let genlock = HardwareConfig::load(&s2.data_dir).cards.iter().find(|c| c.id == card).is_some_and(|c| c.genlock);
        let (since, losses) = decklink::reference_history(&card);
        Ok::<_, (StatusCode, String)>(json!({
            "hasReference": d.has_reference,
            "locked": d.reference_locked,
            "kind": d.reference_kind,
            "format": d.reference_format,
            "since": since,
            "losses": losses,
            "genlock": genlock,
            "simulated": simulated,
        }))
    })
    .await??;
    Ok(Json(v))
}

#[derive(serde::Deserialize)]
struct OutputSource {
    /// Un flux du serveur (`pattern/<id>`…).
    source: String,
}

/// Ce que part sur une sortie SDI : une source du serveur (comme `/api/destinations/feed`, gardé
/// pour ce qui l'appelle encore).
async fn set_output_source(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((card, n)): UrlPath<(String, u32)>,
    Json(o): Json<OutputSource>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let source = o.source.trim().to_string();
    if source.len() > 200 || !source.chars().all(|c| c.is_ascii_alphanumeric() || "-_/:.".contains(c)) {
        return Err(bad("bad source"));
    }
    if source.is_empty() {
        return Err(bad("a source"));
    }
    let s2 = s.clone();
    let id = format!("sdi:{card}/{n}");
    blocking(move || {
        crate::dests::refuse_if_taken(&s2, &id)?;
        crate::dests::set_feed(&s2, &id, crate::dests::Feed::Source(source.clone()))
    })
    .await??;
    tracing::info!("sortie SDI {card}/{n} envoie {} (par {})", o.source.trim(), me.username);
    Ok(Json(json!({ "ok": true })))
}

/// Ce qu'envoie un flux ST 2110 (toutes ses essences) : un flux du serveur (comme
/// `/api/destinations/feed`, gardé pour ce qui l'appelle encore).
async fn set_flow_feed(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    Json(o): Json<OutputSource>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let source = o.source.trim().to_string();
    if source.is_empty() {
        return Err(bad("a source"));
    }
    let s2 = s.clone();
    let what = source.clone();
    blocking(move || {
        let group = HardwareConfig::load(&s2.data_dir)
            .flows
            .iter()
            .find(|f| f.id == id && f.direction == Direction::Output)
            .map(|f| f.group_key().to_string())
            .ok_or_else(|| bad("no such sent flow"))?;
        let dest = st2110_dest(&group);
        crate::dests::refuse_if_taken(&s2, &dest)?;
        crate::dests::set_feed(&s2, &dest, crate::dests::Feed::Source(source))
    })
    .await??;
    tracing::info!("flux ST 2110 envoie {what} (par {})", me.username);
    Ok(Json(json!({ "ok": true })))
}

/// Les sorties SDI réglées sur les cartes présentes, et ce que les applis y envoient.
/// Les connecteurs SDI qui envoient vraiment quelque chose (une sortie libre ne compte pas).
pub fn sdi_sending(s: &crate::state::AppState, cfg: &HardwareConfig) -> u32 {
    let mxl = mxl_of(s);
    let mut n = 0;
    for c in &cfg.cards {
        for (i, k) in c.connectors.iter().enumerate().filter(|(_, k)| k.function == Function::Output) {
            let v = match &mxl {
                Some(m) => published_mxl(m, crate::sources::flow_of(&k.out_flow(&c.id, i + 1))),
                None => published(&strata_share::sdi_out_path(&c.id, i as u32 + 1), s),
            };
            if v["sending"] == json!(true) {
                n += 1;
            }
        }
    }
    n
}

async fn outputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        let (detected, _, _) = decklink::detect();
        let mut out = Vec::new();
        for c in &cfg.cards {
            let Some(d) = detected.iter().find(|d| d.id == c.id) else { continue };
            for (i, k) in c.connectors.iter().enumerate() {
                if k.function != Function::Output || d.ports.get(i) == Some(&decklink::Port::In) {
                    continue;
                }
                let mut v = match mxl_of(&s2) {
                    Some(m) => published_mxl(&m, crate::sources::flow_of(&k.out_flow(&c.id, i + 1))),
                    None => published(&strata_share::sdi_out_path(&c.id, i as u32 + 1), &s2),
                };
                v["card"] = json!(c.id);
                v["connector"] = json!(i + 1);
                v["source"] = json!(k.source);
                // Réservée par les accès d'une appli : elle seule la pilote.
                v["heldBy"] = json!(crate::appconf::holders(&s2, &format!("sdi:{}/{}", c.id, i + 1)));
                // Avec MXL, le Core tient la sortie : ce qui part sur le câble.
                v["playout"] = json!(s2.playouts.status_of(&c.id, i as u32 + 1));
                out.push(v);
            }
        }
        // Ce qu'une sortie peut envoyer au lieu du flux d'une appli : les flux du serveur.
        let sources = crate::streams::api::sources(&s2, &crate::streams::StreamsConfig::load(&s2.data_dir));
        json!({ "outputs": out, "sources": sources })
    })
    .await?;
    Ok(Json(v))
}

async fn output_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((card, n)): UrlPath<(String, u32)>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    let flow = HardwareConfig::load(&s.data_dir)
        .cards
        .iter()
        .find(|c| c.id == card)
        .and_then(|c| c.connectors.get((n as usize).saturating_sub(1)))
        .map_or_else(|| format!("sdi-out/{card}/{n}"), |k| k.out_flow(&card, n as usize));
    let key = format!("out/{card}/{n}/{flow}");
    preview::answer(q.on(), move || {
        s.previews.jpeg(&key, || match mxl_of(&s) {
            Some(mxl) => preview::Feed::Mxl { mxl, id: crate::sources::flow_of(&flow), reader: None, last: None },
            None => preview::Feed::share(strata_share::sdi_out_path(&card, n)),
        })
    })
    .await
}

/// Les pattes d'un flux reçu : le réseau rouge par le port média 1 (ou le port choisi), le bleu
/// par le port 2.
fn legs(cfg: &HardwareConfig, f: &Flow) -> Vec<st2110::Leg> {
    let ip = |name: &str| net::interface_ip(name).unwrap_or(Ipv4Addr::UNSPECIFIED);
    let r = &cfg.network;
    match (r.media_mode, f.blue) {
        (MediaMode::Redundant, Some(blue)) if r.receives_b() => {
            vec![st2110::Leg { group: f.red, iface: ip(&r.media1), name: "red" }, st2110::Leg { group: blue, iface: ip(&r.media2), name: "blue" }]
        }
        (MediaMode::Redundant, _) => vec![st2110::Leg { group: f.red, iface: ip(&r.media1), name: "red" }],
        (MediaMode::Separate, _) => {
            vec![st2110::Leg { group: f.red, iface: ip(if f.port == 2 { &r.media2 } else { &r.media1 }), name: if f.port == 2 { "port2" } else { "port1" } }]
        }
    }
}

/// La clé de l'aperçu d'un flux : change avec ses adresses, pour qu'un flux modifié soit
/// rejoint à nouveau.
fn flow_key(cfg: &HardwareConfig, f: &Flow) -> String {
    let legs: Vec<String> = legs(cfg, f).iter().map(|l| format!("{}@{}", l.group, l.iface)).collect();
    format!("flow/{}/{:?}/{}", f.id, f.direction, legs.join(","))
}

/// Les flux ST 2110 : pour un flux sortant, ce que l'appli y envoie ; pour un flux entrant
/// regardé, la réception de l'aperçu.
/// Un ou plusieurs SDP collés dans la page (ceux d'un autre appareil), ou leurs adresses (http) :
/// chaque essence, son format, ses pattes.
async fn read_sdp(CurrentUser(me): CurrentUser, body: String) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let urls: Vec<String> = body.split_whitespace().map(str::to_string).collect();
    let body = if !urls.is_empty() && urls.len() <= 16 && urls.iter().all(|u| u.starts_with("http://") || u.starts_with("https://")) {
        blocking(move || urls.iter().map(|u| fetch_sdp(u)).collect::<Result<Vec<_>, _>>()).await?.map_err(bad)?.join("\n")
    } else {
        body
    };
    // Une essence illisible n'empêche pas de prendre les autres.
    let (mut essences, mut errors) = (Vec::new(), Vec::new());
    for one in crate::nmos::sdp::split(&body) {
        match sdp_essence(&one) {
            Ok(v) => essences.push(v),
            Err(e) => errors.push(e),
        }
    }
    if essences.is_empty() {
        return Err(bad(errors.into_iter().next().unwrap_or_else(|| "the SDP has no media (m=)".into())));
    }
    Ok(Json(json!({ "essences": essences, "errors": errors })))
}

/// Une essence d'un SDP, comme la page la lit.
fn sdp_essence(text: &str) -> Result<Value, String> {
    use crate::nmos::sdp::{self, Media};
    let p = sdp::parse(text)?;
    if let Some(e) = sdp::unsupported(text) {
        return Err(e);
    }
    let legs: Vec<Value> = p.legs.iter().map(|l| json!({ "group": l.group.to_string(), "port": l.port, "source": l.source.map(|x| x.to_string()) })).collect();
    let media = match p.media {
        Media::Video(v) => json!({ "essence": "video", "format": sdp::format_name(v) }),
        Media::JpegXs(v, bpp) => json!({ "essence": "video", "format": sdp::format_name(v), "codec": "jpegxs", "bpp": bpp }),
        Media::Audio { channels, bits, ptime_us } => json!({ "essence": "audio", "channels": channels, "bits": bits, "ptimeUs": ptime_us }),
        Media::Data { rate, interlaced } => json!({ "essence": "data", "format": rate.map(|r| sdp::format_name((1920, 1080, r, interlaced))) }),
        Media::Other(m) => return Err(format!("not an ST 2110 flow: {m}")),
    };
    Ok(json!({ "media": media, "legs": legs, "payloadType": p.payload_type, "sender": sdp::session_name(text) }))
}

/// Un SDP lu à son adresse (le fichier de transport d'un émetteur NMOS, souvent) : 3 s, 64 Ko au
/// plus.
fn fetch_sdp(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
        .timeout_global(Some(std::time::Duration::from_secs(3)))
        .build()
        .into();
    let res = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let bytes = res.into_body().with_config().limit(64 * 1024).read_to_vec().map_err(|e| format!("{url}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{url}: not an SDP"))
}

/// Le SDP d'un flux envoyé (à copier ou télécharger pour un appareil sans NMOS).
async fn flow_sdp(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    let s2 = s.clone();
    let text = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        crate::nmos::is05::sender_sdp(&s2, &cfg, &id)
    })
    .await?
    .ok_or((StatusCode::NOT_FOUND, "no such sent flow".to_string()))?;
    Ok(([(header::CONTENT_TYPE, "application/sdp")], text).into_response())
}

async fn flows(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        // Ce que lit chaque flux envoyé : le flux de l'appli, ou le flux du serveur réglé.
        let sent = cfg.send_flows();
        let read = |f: &Flow| crate::sources::flow_of(sent.get(&f.id).map_or(&format!("2110/{}", f.id), |x| x));
        // Les applis qui lisent chaque flux reçu (sa source `2110in/<flux>`).
        let readers = crate::sources::quota::readers();
        let list: Vec<Value> = cfg
            .flows
            .iter()
            .map(|f| {
                let mut v = match f.direction {
                    // Tenu par le Core (MTL) : ce qui arrive ou part vraiment.
                    _ if s2.st2110.active() => json!({ "io": s2.st2110.status_of(&f.id) }),
                    Direction::Output => match mxl_of(&s2) {
                        Some(m) => published_mxl(&m, read(f)),
                        None => published(&strata_share::flow_path(&f.id), &s2),
                    },
                    Direction::Input => json!({ "reception": s2.previews.flow_status(&flow_key(&cfg, f)) }),
                };
                // Un flux envoyé : l'appli qui écrit son flux MXL, même quand MTL l'envoie.
                if f.direction == Direction::Output && s2.st2110.active() {
                    if let Some(m) = mxl_of(&s2) {
                        if let Value::Object(extra) = published_mxl(&m, read(f)) {
                            for (k, x) in extra {
                                v[k] = x;
                            }
                        }
                    }
                }
                v["id"] = json!(f.id);
                if f.direction == Direction::Input {
                    v["usedBy"] = json!(readers.get(&format!("2110in/{}", f.group_key())).cloned().unwrap_or_default());
                }
                // Réservé par les accès d'une appli : elle seule le pilote.
                if f.direction == Direction::Output {
                    v["heldBy"] = json!(crate::appconf::holders(&s2, &st2110_dest(f.group_key())));
                }
                v
            })
            .collect();
        // Ce qu'un flux envoyé peut envoyer au lieu du flux d'une appli : les flux du serveur. La
        // révision : la page relit les réglages quand NMOS (ou un autre) les a changés.
        let mut sources = crate::streams::api::sources(&s2, &crate::streams::StreamsConfig::load(&s2.data_dir));
        // Un son seul peut aussi envoyer un son seul reçu (ses sons, dans l'ordre).
        sources.extend(audio_only_inputs(&cfg).map(|f| json!({ "flow": format!("2110/{}", f.id), "label": f.name, "kind": "audio" })));
        json!({ "flows": list, "sources": sources, "revision": revision(&s2.data_dir), "io": { "active": s2.st2110.active(), "problem": s2.st2110.problem(), "capacity": s2.st2110.capacity(&cfg) } })
    })
    .await?;
    Ok(Json(v))
}

/// Les rôles des cartes réseau (gestion, ports média, PTP, NDI, NMOS) donnés à une interface que le
/// serveur n'a pas (renommée, retirée) : (rôle, interface). `present` : le noyau la voit ;
/// `dpdk` : un port média passé en DPDK, retrouvé par son adresse PCI.
pub fn missing_roles(cfg: &HardwareConfig, present: &dyn Fn(&str) -> bool, dpdk: &dyn Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    let r = &cfg.network;
    let media = |i: &str| r.media_io == MediaIo::Dpdk && (i == r.media1 || i == r.media2);
    [("gestion", &r.management), ("média 1", &r.media1), ("média 2", &r.media2), ("PTP", &r.ptp), ("NDI", &r.ndi), ("NMOS", &cfg.nmos.interface)]
        .into_iter()
        .filter(|(role, i)| !i.trim().is_empty() && !present(i) && !(media(i) && dpdk(i)) && !(*role == "PTP" && i.trim() == ptp_kvm::KVM))
        .map(|(role, i)| (role, i.clone()))
        .collect()
}

/// Les rôles sans carte, dits au journal une fois (à chaque changement).
fn tell_missing_roles(cfg: &HardwareConfig) {
    static TOLD: std::sync::Mutex<Vec<(&'static str, String)>> = std::sync::Mutex::new(Vec::new());
    let nics = net::nics();
    let known = media::read_wanted();
    let missing = missing_roles(cfg, &|i| nics.iter().any(|n| n.name == i), &|i| media::pci_of(i, &known).is_some());
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if *told == missing {
        return;
    }
    for (role, iface) in missing.iter().filter(|m| !told.contains(m)) {
        tracing::warn!("réseau : le rôle {role} est donné à {iface}, qui n'existe pas sur ce serveur (carte renommée ?) : choisissez-la dans Système › Réseau");
    }
    *told = missing;
}

/// DPDK : chaque port média a une adresse (une seule : son adresse fixe, Système › Réseau ›
/// Interfaces). Sans adresse fixe, celle que le noyau lui voit encore est gardée dans les réglages
/// (il ne la verra plus) ; aucune : refusé, MTL ne pourrait pas s'ouvrir.
fn settle_dpdk_addresses(cfg: &mut HardwareConfig, fixed: &ip::Wanted, kernel: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let r = &mut cfg.network;
    if r.media_io != MediaIo::Dpdk {
        return Ok(());
    }
    for (iface, address) in [(&r.media1, &mut r.media1_address), (&r.media2, &mut r.media2_address)] {
        if iface.is_empty() {
            continue;
        }
        // Son adresse fixe : la seule (celle gardée d'avant n'a plus lieu d'être).
        if st2110io::dpdk_address(iface, "", fixed, None).is_some() {
            address.clear();
            continue;
        }
        if !address.trim().is_empty() && st2110io::media_cidr(address).is_none() {
            return Err(format!("{iface}: not an address with its prefix: {address} (10.0.0.2/24)"));
        }
        match st2110io::dpdk_address(iface, address, fixed, kernel(iface).as_deref()) {
            None => return Err(st2110io::no_address(iface)),
            Some(a) if address.trim().is_empty() => *address = a,
            Some(_) => {}
        }
    }
    Ok(())
}

/// Les flux reçus sans image (son seul) : le premier son de chacun.
fn audio_only_inputs(cfg: &HardwareConfig) -> impl Iterator<Item = &Flow> {
    let input = |f: &&Flow| f.direction == Direction::Input && !f.unset();
    cfg.flows
        .iter()
        .enumerate()
        .filter(move |(i, f)| {
            input(f)
                && f.essence == Essence::Audio
                && !cfg.flows.iter().any(|x| input(&x) && x.group_key() == f.group_key() && x.essence == Essence::Video)
                && !cfg.flows[..*i].iter().any(|x| input(&x) && x.group_key() == f.group_key() && x.essence == Essence::Audio)
        })
        .map(|(_, f)| f)
}

/// Les crêtes du son des flux audio tenus par le Core (dBFS par canal, par flux), relues souvent.
async fn flow_levels(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(json!({ "levels": s.st2110.levels() })))
}

/// L'aperçu d'un flux vidéo : publié par l'appli qui l'envoie, ou reçu pendant qu'on le regarde.
async fn flow_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    preview::answer(q.on(), move || flow_jpeg(&s, &id)).await
}

/// Le Core tient (ou va tenir) les flux ST 2110 par MTL : MTL ouvert, ou voulu par les réglages,
/// chargé, et encore ouvrable dans ce processus.
fn by_core(s: &Shared) -> bool {
    s.st2110.active() || (s.st2110.wanted() && matches!(s.mtl.get(), Some(Ok(_))) && s.st2110.may_open())
}

/// L'aperçu d'un flux ST 2110 vidéo (bloquant).
fn flow_jpeg(s: &Shared, id: &str) -> Result<std::sync::Arc<Vec<u8>>, String> {
    let cfg = HardwareConfig::load(&s.data_dir);
    let f = cfg.flows.iter().find(|f| f.id == id).ok_or("no such flow")?;
    if f.essence != Essence::Video {
        return Err("only video flows have a picture".to_string());
    }
    let key = flow_key(&cfg, f);
    // Ce qu'il lit : son flux MXL (reçu, ou écrit par l'appli), ou le flux du serveur envoyé.
    let read = crate::sources::flow_of(cfg.send_flows().get(&f.id).map_or(&format!("2110/{}", f.id), |x| x));
    // Le Core tient le flux (MTL) : ce flux MXL. Un receiver en veille (règle d'activation) est
    // reçu le temps qu'on le regarde : réveillé, et MTL ouvert s'il ne l'est pas encore (en DPDK,
    // le noyau ne voit plus le port : seul MTL peut le recevoir).
    if let (true, Some(mxl)) = (by_core(s), mxl_of(s)) {
        if f.direction == Direction::Input {
            let src = format!("2110in/{}", f.group_key());
            crate::sources::quota::note_read(crate::sources_api::PREVIEW, &src);
            crate::flows::wake(s, &src);
        }
        let key = format!("{key}/mxl/{read}");
        return s.previews.jpeg(&key, || preview::Feed::Mxl { mxl, id: read, reader: None, last: None });
    }
    match f.direction {
        Direction::Output => s.previews.jpeg(&key, || match mxl_of(s) {
            Some(mxl) => preview::Feed::Mxl { mxl, id: read, reader: None, last: None },
            None => preview::Feed::share(strata_share::flow_path(&f.id)),
        }),
        Direction::Input => {
            let legs = legs(&cfg, f);
            s.previews.jpeg(&key, || preview::Feed::Flow(st2110::Receiver::start(legs)))
        }
    }
}

/// SAP : les flux de son annoncés sur le réseau (Dante, AES67), et les nôtres annoncés.
async fn sap_state(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(json!({
        "heard": s.sap.heard(),
        "announced": s.sap.announced.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        // Nos flux annoncés d'eux-mêmes : un appareil AES67 est entendu.
        "auto": s.sap.others_heard(),
        "listening": s.sap.listening(),
        "error": s.sap.error(),
    })))
}

/// Les adresses IP réglées par Strata, et un changement qui attend d'être confirmé.
async fn ip_state(CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let v = blocking(|| {
        let w = ip::read_wanted();
        let o = ip::read_outcome();
        json!({
            "interfaces": w.interfaces,
            "pendingUntil": ip::pending(),
            "reverted": o.as_ref().is_some_and(|o| o.reverted),
            "error": ip::last_error().or_else(|| o.and_then(|o| o.error)),
            "defaultRoute": ip::default_route_iface(),
        })
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IpBody {
    /// system (rendue à Ubuntu), dhcp, static.
    mode: String,
    #[serde(default)]
    addresses: Vec<String>,
    gateway: Option<String>,
    #[serde(default)]
    dns: Vec<String>,
    mtu: Option<u32>,
}

/// Un changement d'adresses à la fois, de la lecture de la demande jusqu'à son application (même
/// différée) : deux interfaces changées coup sur coup ne s'effacent pas l'une l'autre.
static IP_ONE: std::sync::LazyLock<std::sync::Arc<tokio::sync::Mutex<()>>> = std::sync::LazyLock::new(Default::default);

/// Les ports média qui ne sont pas aussi celui de la gestion.
fn media_only(r: &NetworkRoles) -> Vec<&str> {
    [r.media1.as_str(), r.media2.as_str()].into_iter().filter(|m| !m.is_empty() && *m != r.management).collect()
}

/// Retire la passerelle qu'un port média aurait gardée (réglée avant, ou avant d'être port média).
/// `failed` : la demande déjà refusée, qu'on ne relance pas.
fn heal_media_gateways(cfg: &HardwareConfig, failed: &mut Option<ip::Wanted>) {
    let media = media_only(&cfg.network);
    if media.is_empty() {
        return;
    }
    let Ok(_one) = IP_ONE.try_lock() else { return };
    let mut w = ip::read_wanted();
    let gone = ip::without_media_gateways(&mut w, &media);
    // Le serveur se joint par une autre interface, qui garde sa route : pas de retour arrière.
    w.guard = false;
    if gone.is_empty() || failed.as_ref() == Some(&w) || ip::pending().is_some() {
        return;
    }
    match ip::apply(&w) {
        Ok(_) => tracing::warn!("passerelle retirée du port média {} : le serveur répond par son port d'administration", gone.join(", ")),
        Err(e) => {
            tracing::warn!("passerelle du port média {} : {e}", gone.join(", "));
            *failed = Some(w);
        }
    }
}

/// Règle une interface. Quand c'est celle par laquelle on joint le serveur, le changement est
/// appliqué une demi-seconde après la réponse, et défait au bout de 2 min sans confirmation.
async fn ip_set(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    headers: HeaderMap,
    UrlPath(name): UrlPath<String>,
    Json(b): Json<IpBody>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let one = IP_ONE.clone().lock_owned().await;
    let mut w = ip::read_wanted();
    w.interfaces.retain(|i| i.name != name);
    let clean = |v: Vec<String>| v.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
    let gateway = b.gateway.map(|g| g.trim().to_string()).filter(|g| !g.is_empty());
    let new_ip = match b.mode.as_str() {
        "system" => None,
        "dhcp" | "static" => {
            let mode = if b.mode == "dhcp" { ip::Mode::Dhcp } else { ip::Mode::Static };
            let addresses = if mode == ip::Mode::Static { clean(b.addresses) } else { Vec::new() };
            let first = addresses.first().and_then(|a| ip::parse_cidr(a)).map(|(a, _)| a);
            w.interfaces.push(ip::IfaceIp { name: name.clone(), mode, addresses, gateway, dns: clean(b.dns), mtu: b.mtu });
            first
        }
        _ => return Err(bad("mode is system, dhcp or static")),
    };
    ip::check(&w).map_err(bad)?;
    let cfg = HardwareConfig::load(&s.data_dir);
    // Un port média en DPDK n'est plus vu du noyau, mais il est bien là.
    let mut present: Vec<String> = net::nics().into_iter().map(|n| n.name).collect();
    present.extend([cfg.network.media1.clone(), cfg.network.media2.clone()]);
    if let Some((ip, other)) = ip::taken_by(&w, &name, &present) {
        return Err(bad(format!("{ip} is on both {other} and {name}: each port needs its own address")));
    }
    ip::without_media_gateways(&mut w, &media_only(&cfg.network));
    // Joint-on le serveur par cette interface ? (route par défaut, port de gestion, ou l'adresse
    // tapée dans le navigateur)
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).map(|h| h.rsplit_once(':').map_or(h, |(a, _)| a).to_string()).unwrap_or_default();
    let host_ip: Option<std::net::Ipv4Addr> = host.parse().ok();
    let nic_ips: Vec<std::net::Ipv4Addr> =
        net::nics().into_iter().filter(|n| n.name == name).flat_map(|n| n.ipv4).filter_map(|a| a.split('/').next().and_then(|x| x.parse().ok())).collect();
    let via_host = host_ip.is_some_and(|h| nic_ips.contains(&h));
    w.guard = via_host || ip::default_route_iface().as_deref() == Some(name.as_str()) || cfg.network.management == name;
    let moved_to = if via_host { new_ip.filter(|n| Some(*n) != host_ip).map(|n| n.to_string()) } else { None };
    tracing::info!("réglages IP de {name} changés par {} ({})", me.username, b.mode);
    if w.guard {
        // Répondre d'abord : la page qui l'a demandé peut perdre la liaison.
        tokio::spawn(async move {
            let _one = one;
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let r = tokio::task::spawn_blocking(move || ip::apply(&w)).await;
            if let Ok(Err(e)) = r {
                tracing::warn!("réglages IP : {e}");
            }
        });
        return Ok(Json(json!({ "guard": true, "movedTo": moved_to, "seconds": ip::REVERT_SECS })));
    }
    blocking(move || ip::apply(&w)).await?.map_err(bad)?;
    Ok(Json(json!({ "guard": false })))
}

async fn ip_confirm(CurrentUser(me): CurrentUser) -> ApiResult<StatusCode> {
    require(me.admin)?;
    blocking(ip::confirm).await?.map_err(bad)?;
    tracing::info!("réglages IP gardés par {}", me.username);
    Ok(StatusCode::NO_CONTENT)
}

async fn ip_revert(CurrentUser(me): CurrentUser) -> ApiResult<StatusCode> {
    require(me.admin)?;
    blocking(ip::revert_now).await?.map_err(bad)?;
    tracing::info!("réglages IP annulés par {}", me.username);
    Ok(StatusCode::NO_CONTENT)
}

/// Les ports média : débit mesuré et prévu, place restante par format.
async fn ports(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<capacity::Capacity>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || capacity::evaluate(&s2)).await?))
}

/// Le débit de chaque interface que voit le noyau (bits/s), relevé ici.
async fn traffic_now(CurrentUser(me): CurrentUser) -> ApiResult<Json<std::collections::BTreeMap<String, traffic::Rate>>> {
    require(me.admin)?;
    Ok(Json(blocking(traffic::now).await?))
}

/// Quitte le mode sûr de MTL : pris au prochain redémarrage du Core.
async fn leave_safe(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<StatusCode> {
    require(me.admin)?;
    if mtl_safe::clear(&s.data_dir) {
        tracing::info!("MTL : mode sûr retiré par {} (pris au prochain redémarrage du Core)", me.username);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// NMOS : marche-t-il, où, et ce qui est branché.
async fn nmos_status(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || s2.nmos.status(&s2)).await?))
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || snapshot(&s2)).await?))
}

#[derive(Deserialize)]
struct WriteQuery {
    /// La révision lue par la page ; absente : écrase sans vérifier.
    rev: Option<String>,
}

/// Le rôle des connecteurs est tenu par le Core (`auto_roles`) : ce que la page envoie est
/// ignoré, il reste tel qu'enregistré.
fn keep_roles(cfg: &mut HardwareConfig, before: &HardwareConfig) {
    for c in cfg.cards.iter_mut() {
        let Some(was) = before.cards.iter().find(|b| b.id == c.id) else { continue };
        for (i, k) in c.connectors.iter_mut().enumerate() {
            if let Some(o) = was.connectors.get(i) {
                k.function = o.function;
                k.auto_since = o.auto_since;
            }
        }
    }
}

/// Qui a connecté chaque flux reçu en dernier : le compte qui en change les adresses ici ; sinon
/// ce qui était noté (NMOS, ou un réglage d'avant). Ce que la page envoie n'est pas cru.
fn note_who_set(cfg: &mut HardwareConfig, before: &HardwareConfig, user: &str) {
    // Une adresse préparée pour un réseau B absent ne branche rien.
    let net_b = cfg.network.receives_b();
    for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Input) {
        let old = before.flows.iter().find(|o| o.id == f.id && o.direction == Direction::Input);
        let same = old.is_some_and(|o| (o.red, o.source) == (f.red, f.source) && (!net_b || (o.blue, o.source_blue) == (f.blue, f.source_blue)));
        match old {
            // Mêmes adresses : connecté ou non comme avant (NMOS a pu le débrancher).
            Some(o) if same => {
                f.set_by = o.set_by.clone();
                f.set_at = o.set_at;
                f.enabled = o.enabled;
            }
            _ if f.unset() => {
                f.set_by.clear();
                f.set_at = 0;
                f.sender.clear();
            }
            // Adresses données ici : branché à la main, donc reçu.
            _ => {
                f.enabled = true;
                f.set_by = user.to_string();
                f.set_at = crate::logs::now_ms();
                // Adresses changées à la main (pas d'un SDP importé) : l'émetteur n'est plus connu.
                if old.is_some_and(|o| o.sender == f.sender) {
                    f.sender.clear();
                }
            }
        }
    }
}

/// Ce qui alimente une destination (son plugin, sa source) ne change que par
/// `/api/destinations/feed` ou son plugin, et une sortie SDI ne se coupe que par son interrupteur :
/// gardés tels qu'enregistrés. Une sortie réservée garde aussi son état (le plugin la lance et
/// l'arrête). Une nouvelle destination n'envoie rien.
fn keep_feeds(cfg: &mut HardwareConfig, before: &HardwareConfig) {
    for o in &mut cfg.ndi_outputs {
        o.app = None;
        match before.ndi_outputs.iter().find(|b| b.id == o.id) {
            Some(was) => {
                o.plugin = was.plugin.clone();
                o.source = was.source.clone();
                o.key = was.key.clone();
                if !was.plugin.is_empty() {
                    o.enabled = was.enabled;
                }
            }
            None => {
                o.plugin.clear();
                o.source.clear();
                o.key.clear();
            }
        }
    }
    for c in &mut cfg.cards {
        let old = before.cards.iter().find(|b| b.id == c.id);
        for (i, k) in c.connectors.iter_mut().enumerate() {
            match old.and_then(|b| b.connectors.get(i)).filter(|b| b.function == Function::Output && k.function == Function::Output) {
                Some(was) => {
                    k.plugin = was.plugin.clone();
                    k.source = was.source.clone();
                    k.key = was.key.clone();
                    k.off = was.off;
                }
                None => {
                    k.plugin.clear();
                    k.source.clear();
                    k.key.clear();
                    k.off = false;
                }
            }
        }
    }
    for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Output) {
        let was = before.flows.iter().find(|b| b.direction == Direction::Output && b.group_key() == f.group_key());
        f.plugin = was.map(|b| b.plugin.clone()).unwrap_or_default();
        f.feed = was.map(|b| b.feed.clone()).unwrap_or_default();
    }
}

async fn write(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    axum::extract::Query(q): axum::extract::Query<WriteQuery>,
    Json(mut cfg): Json<HardwareConfig>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let who = me.username.clone();
    let saved = blocking(move || {
        let (cards, _, _) = decklink::detect();
        cfg.check(&cards).map_err(bad)?;
        settle_dpdk_addresses(&mut cfg, &ip::read_wanted(), &|iface| net::nics().into_iter().find(|n| n.name == iface).and_then(|n| n.ipv4.first().cloned()))
            .map_err(bad)?;
        let before = {
            let _w = write_lock();
            if q.rev.as_deref().is_some_and(|r| r != revision(&s2.data_dir)) {
                return Err((StatusCode::CONFLICT, "the hardware settings changed meanwhile (NMOS or another administrator)".to_string()));
            }
            let before = HardwareConfig::load(&s2.data_dir);
            note_who_set(&mut cfg, &before, &who);
            keep_roles(&mut cfg, &before);
            keep_feeds(&mut cfg, &before);
            // La convention multicast ne change que par sa route (`convention_put`).
            cfg.convention = before.convention.clone();
            // Qui ne connaît pas les entrées NDI choisies ne les efface pas.
            cfg.ndi_inputs = cfg.ndi_inputs.take().or_else(|| before.ndi_inputs.clone()).or(Some(Vec::new()));
            convention::fill_numbers(&mut cfg);
            // La répartition appliquée (Réglages › Tests) : pas au-delà de la réserve d'un élément.
            crate::loadtest::plan::check_core(&s2, Some(&cfg), None, &[])?;
            strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false)
                .map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
            before
        };
        reconcile_inputs(&s2);
        let ndi_changed = ndi::write_settings(&s2.data_dir, &cfg.ndi, &cfg.network.ndi);
        // L'heure : remise en place quand ce qui la règle change.
        let files = clock::files(&cfg);
        let applied = (files != clock::files(&before)).then(|| clock::apply(&s2.data_dir, &files, false));
        Ok::<_, (StatusCode, String)>((snapshot(&s2), ndi_changed, applied))
    })
    .await??;
    crate::nmos::apply(&s).await;
    tracing::info!("réglages du matériel changés par {}", me.username);
    let (mut v, ndi_changed, applied) = saved;
    // NDI se lit au lancement : les applis en marche qui lisent les sources le reprendront en
    // redémarrant (le bandeau le dit jusque-là).
    if ndi_changed {
        let running = s.supervisor.running();
        s.revs.need_app_restart(s.apps.list().into_iter().filter(|a| a.manifest.scopes.sources && running.contains(&a.manifest.id)).map(|a| a.manifest.id));
    }
    v["ndiChanged"] = json!(ndi_changed);
    v["clockApplied"] = json!(applied);
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBody {
    /// `flow` (un flux ST 2110 et ses essences : `id` est son groupe), `ndi` (une destination NDI),
    /// `sdi` (une sortie SDI : `<carte>/<n>`), `sap` (l'annonce AES67), `nmos`.
    kind: String,
    #[serde(default)]
    id: String,
    on: bool,
}

/// Un interrupteur du matériel, appliqué aussitôt (sans passer par l'enregistrement de la page) :
/// seul ce réglage change dans `hardware.json`, le reste reste tel quel.
async fn switch(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<SwitchBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let (kind, id, on) = (b.kind.clone(), b.id.clone(), b.on);
    blocking(move || {
        let _w = write_lock();
        let mut cfg = HardwareConfig::load(&s2.data_dir);
        match kind.as_str() {
            "flow" => {
                // Un récepteur suit sa connexion (NMOS, ou ses adresses) : pas d'interrupteur.
                if cfg.flows.iter().any(|f| f.group_key() == id && f.direction == Direction::Input) {
                    return Err(bad("a receiver follows its connection (NMOS or its addresses)"));
                }
                let mut found = false;
                for f in cfg.flows.iter_mut().filter(|f| f.group_key() == id) {
                    f.enabled = on;
                    found = true;
                }
                if !found {
                    return Err((StatusCode::NOT_FOUND, "no such flow".to_string()));
                }
            }
            // Même réservée à un plugin (et qu'il s'en sert) : une coupure doit toujours passer.
            "ndi" => {
                let o = cfg.ndi_outputs.iter_mut().find(|o| o.id == id).ok_or_else(|| (StatusCode::NOT_FOUND, "no such NDI destination".to_string()))?;
                o.enabled = on;
            }
            // Une sortie SDI (`<carte>/<n>`) : coupée, rien n'est envoyé.
            "sdi" => {
                let (card, n) = id.rsplit_once('/').ok_or_else(|| bad("no such SDI output"))?;
                let n: usize = n.parse().map_err(|_| bad("no such SDI output"))?;
                let k = cfg
                    .cards
                    .iter_mut()
                    .find(|c| c.id == card)
                    .and_then(|c| c.connectors.get_mut(n.saturating_sub(1)))
                    .filter(|k| k.function == Function::Output)
                    .ok_or_else(|| (StatusCode::NOT_FOUND, "no such SDI output".to_string()))?;
                k.off = !on;
            }
            "nmos" => cfg.nmos.enabled = on,
            _ => return Err(bad("unknown switch")),
        }
        if on {
            crate::loadtest::plan::check_core(&s2, Some(&cfg), None, &[])?;
        }
        strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false).map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
        Ok(())
    })
    .await??;
    let s2 = s.clone();
    blocking(move || {
        reconcile_inputs(&s2);
        sap::apply(&s2);
    })
    .await?;
    crate::nmos::apply(&s).await;
    tracing::info!("matériel {} {} {} par {}", b.kind, b.id, if b.on { "allumé" } else { "coupé" }, me.username);
    Ok(Json(json!({ "on": b.on })))
}

/// L'horloge : l'état de NTP et de PTP (lu avec leurs outils, quelques secondes au plus), le
/// timecode maison, le bilan, les fichiers que le Core écrit pour le système.
async fn clock(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        s2.clock.set_domain(cfg.ptp.domain);
        let st = s2.clock.read();
        let tz = s2.config.load().timezone.clone();
        let (cards, _, _) = decklink::detect();
        let checks = clock::checks(&cfg, &st, &cards, &s2.captures.list(), &s2.playouts.list(), &tz);
        let mut v = serde_json::to_value(&st).unwrap_or_default();
        v["house"] = clock::house_now(&cfg, &tz);
        v["timezone"] = json!(tz);
        v["checks"] = json!(checks);
        v["files"] = json!(clock::files(&cfg));
        v["linuxptp"] = json!(clock::linuxptp_version());
        v
    })
    .await?;
    Ok(Json(v))
}

/// La fluidité : les mesures de chaque fil média en marche (images répétées, sautées, perdues, par
/// cause ; gigue d'ordonnancement ; file et horloge des cartes), le témoin de la machine, et ce
/// qui tient l'heure du serveur. Sur un site où la REF des cartes et le PTP viennent du même
/// générateur, tout doit rester à zéro : `referenceLocked` vrai et `driftPpm` nul sur chaque
/// sortie SDI, `clock.source` « PTP » verrouillé.
async fn fluidity_state(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        s2.clock.set_domain(cfg.ptp.domain);
        let st = s2.clock.read();
        let mxl = mxl_of(&s2);
        json!({
            "points": fluidity::rows(&s2),
            "machine": fluidity::machine(),
            // Ce qui tient l'heure du serveur (celle des index MXL) : lu par la page Horloge.
            "clock": {
                "wanted": cfg.clock.source,
                "source": st.ntp.source,
                "synced": st.ntp.synced,
                "offsetMs": st.ntp.offset_ms,
                "ptpLocked": st.ptp.locked,
                "ptpSetsClock": st.ptp.sets_clock,
                "ptpOffsetNs": st.ptp.offset_ns,
                "grandmaster": st.ptp.grandmaster,
            },
            "mxl": mxl.as_ref().map(|m| json!({ "historyMs": m.history_ns() / 1_000_000, "wantedMs": strata_mxl::HISTORY_MS })),
            "thresholds": { "slipsPerTenMinutes": fluidity::SLIPS_ALERT, "driftPpm": fluidity::DRIFT_ALERT_PPM },
        })
    })
    .await?;
    Ok(Json(v))
}

/// Les dernières secondes du PTP (décalage, délai, état), pour le graphique de la page.
async fn ptp_history(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(json!({ "samples": s.clock.history() })))
}

/// Les horloges PTP du réseau, écoutées quelques secondes sur la carte du PTP (sinon toutes).
async fn ptp_scan(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let cfg = HardwareConfig::load(&s.data_dir);
    let ip = Some(cfg.network.ptp.trim()).filter(|i| !i.is_empty()).and_then(net::interface_ip);
    let scan = blocking(move || ptpscan::scan(ip, 5)).await?;
    Ok(Json(json!(scan)))
}

/// Lit le PTP une fois par seconde tant qu'il est réglé (le graphique de la page Synchro).
pub fn start_ptp_sampler(s: &Shared) {
    let s = s.clone();
    let _ = std::thread::Builder::new().name("ptp-sampler".into()).spawn(move || {
        if let Some(steps) = clock::catch_up(&s.data_dir, &HardwareConfig::load(&s.data_dir)) {
            tracing::info!("réglages de l'horloge mis à jour au démarrage : {steps:?}");
        }
        // La dernière fois que chrony a été relancé pour faire sauter l'heure sur le PTP.
        let mut stepped: Option<std::time::Instant> = None;
        let mut tick = 0u32;
        let (mut healed, mut failed) = (None::<std::time::Instant>, None);
        loop {
            let cfg = HardwareConfig::load(&s.data_dir);
            if healed.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(30)) {
                healed = Some(std::time::Instant::now());
                heal_media_gateways(&cfg, &mut failed);
            }
            mtl_ptp::configure(&cfg);
            ptp_kvm::configure(&cfg);
            // PTP source de l'heure, ou seulement mesuré contre elle : dès qu'une carte a le rôle PTP.
            if !cfg.network.ptp.trim().is_empty() {
                s.clock.sample(cfg.ptp.domain);
                // Toutes les 5 s, l'heure sur le PTP : loin de lui (plus d'une seconde), chrony la
                // ferait glisser de longues secondes (le 2110 coupe toutes les 12 s environ) ;
                // relancé, il la fait sauter. Pas plus d'une fois toutes les deux minutes.
                tick = tick.wrapping_add(1);
                if cfg.clock.source == clock::TimeSource::Ptp
                    && tick.is_multiple_of(5)
                    && stepped.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(120))
                {
                    if let Some(gap) = clock::far_from_ptp(&s.clock.read()) {
                        stepped = Some(std::time::Instant::now());
                        match clock::step_to_ptp() {
                            None => tracing::warn!("horloge du système à {:.0} ms du PTP : chrony relancé pour la recaler d'un coup", gap),
                            Some(e) => tracing::warn!("horloge du système à {:.0} ms du PTP, chrony non relancé : {e}", gap),
                        }
                    }
                }
            } else {
                s.clock.forget_history();
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

/// Remet en place les fichiers de l'heure et relance chrony (et ptp4l).
async fn clock_apply(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let steps = blocking(move || clock::apply(&s2.data_dir, &clock::files(&HardwareConfig::load(&s2.data_dir)), true)).await?;
    tracing::info!("réglages de l'horloge appliqués par {}", me.username);
    Ok(Json(json!({ "steps": steps })))
}

/// Les sources NDI vues sur le réseau.
async fn ndi_sources(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if !s.features.on(crate::features::NDI) {
        return Ok(Json(json!({ "sources": [] })));
    }
    // La liste tenue à jour en fond (fil `ndi-find`) ; vide (au démarrage, ou rien vu), on
    // cherche ici, ce qui dit aussi pourquoi quand la bibliothèque NDI manque.
    let known = crate::sources::ondemand::ndi_names();
    let list = if known.is_empty() { blocking(|| ndi::sources(3000)).await?.map_err(bad)? } else { known };
    Ok(Json(json!({ "sources": list })))
}

/// L'aperçu d'une source NDI (reçue pendant qu'on la regarde).
async fn ndi_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(source): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    if !s.features.on(crate::features::NDI) {
        return Err((StatusCode::NOT_FOUND, "NDI is off (Settings › Features)".into()));
    }
    preview::answer(q.on(), move || s.previews.jpeg(&format!("ndi/{source}"), || preview::Feed::Ndi(None, source.clone()))).await
}

/// Les destinations NDI : réglages, état, et les flux du serveur qu'elles peuvent envoyer.
async fn ndi_outputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        let on = s2.features.on(crate::features::NDI);
        let outputs: Vec<Value> = cfg
            .ndi_outputs
            .iter()
            .map(|o| {
                let mut v = json!(o);
                v["flow"] = json!(o.flow());
                v["status"] = json!(s2.ndi_outputs.status_of(&o.id));
                v["heldBy"] = json!(crate::appconf::holders(&s2, &format!("ndi:{}", o.id)));
                if !o.plugin.is_empty() {
                    v["mxlFlow"] = json!(out_flow(&ndi_out::out_flow(&o.id)).to_string());
                    v["audioFlow"] = json!(out_flow(&crate::streams::audio_of(&ndi_out::out_flow(&o.id))).to_string());
                }
                v
            })
            .collect();
        // Les flux du serveur, et ceux qu'un plugin écrit pour une autre destination NDI.
        let mut sources = crate::streams::api::sources(&s2, &crate::streams::StreamsConfig::load(&s2.data_dir));
        for o in cfg.ndi_outputs.iter().filter(|o| !o.plugin.is_empty()) {
            sources.push(json!({"flow": ndi_out::out_flow(&o.id), "label": o.name, "kind": "ndi", "output": o.id}));
        }
        json!({
            "outputs": outputs,
            "sources": sources,
            "on": on,
            "mxl": mxl_of(&s2).is_some(),
            // Sans bibliothèque (ou une qui n'envoie pas) : rien ne part, la page le dit.
            "sendError": ndi::can_send().err(),
        })
    })
    .await?;
    Ok(Json(v))
}

/// L'aperçu de ce qui part en NDI (le flux MXL envoyé).
async fn ndi_output_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    preview::answer(q.on(), move || {
        let cfg = HardwareConfig::load(&s.data_dir);
        let o = cfg.ndi_outputs.iter().find(|o| o.id == id).ok_or("no such NDI destination")?;
        let mxl = mxl_of(&s).ok_or("no MXL")?;
        let flow = o.flow();
        s.previews.jpeg(&format!("ndi-out/{id}"), || preview::Feed::Mxl { mxl, id: strata_mxl::flow_id(&flow), reader: None, last: None })
    })
    .await
}

/// La convention multicast et les flux envoyés du Core (leurs adresses, celles saisies à la main) :
/// pour la page et pour les plugins de la machine (Network), sans session (docs/APPLIS.md).
async fn convention_get(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server and its administrators".into()));
    }
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        json!({
            "convention": cfg.convention,
            "pattern": cfg.convention.pattern(),
            "secondBytes": cfg.convention.second_bytes(),
            "senders": convention::senders(&cfg),
            "revision": revision(&s2.data_dir),
            // Le plugin qui la tient (son id) ; absent : le Core garde la sienne.
            "from": convention::provider(&s2).map(|p| p.0),
        })
    })
    .await?;
    Ok(Json(v))
}

/// Le plugin qui tient la convention (Network) l'a changée : relue chez lui aussitôt. Depuis la
/// machine seulement (ou un administrateur).
async fn convention_changed(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server and its administrators".into()));
    }
    convention::sync(&s).await;
    let s2 = s.clone();
    let v = blocking(move || json!({ "convention": HardwareConfig::load(&s2.data_dir).convention, "revision": revision(&s2.data_dir) })).await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConventionBody {
    convention: convention::Convention,
    /// Garder les adresses saisies à la main (oui par défaut).
    #[serde(default = "yes")]
    keep_manual: bool,
    /// Compter seulement ce qui changerait, sans rien écrire.
    #[serde(default)]
    dry: bool,
}

/// Change la convention : les adresses des flux envoyés qui la suivaient prennent celles de la
/// nouvelle (celles saisies à la main restent si `keepManual`), enregistré et appliqué aussitôt.
/// `dry` : ce qui changerait, par flux (`moved`, et `manual` : les adresses à la main).
async fn convention_put(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    axum::extract::Query(q): axum::extract::Query<WriteQuery>,
    Json(b): Json<ConventionBody>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    // Tenue par un plugin (Network) : elle se change chez lui.
    if let Some((_, name, _, _)) = convention::provider(&s) {
        return Err((StatusCode::CONFLICT, format!("the multicast convention is set in {name}")));
    }
    let issues = b.convention.issues();
    if !issues.is_empty() {
        return Err(bad(issues.join(", ")));
    }
    let s2 = s.clone();
    let (dry, keep) = (b.dry, b.keep_manual);
    let moved = blocking(move || {
        let _w = write_lock();
        if q.rev.as_deref().is_some_and(|r| r != revision(&s2.data_dir)) {
            return Err((StatusCode::CONFLICT, "the hardware settings changed meanwhile (NMOS or another administrator)".to_string()));
        }
        let mut cfg = HardwareConfig::load(&s2.data_dir);
        let moved = convention::reassign(&mut cfg, &b.convention, b.keep_manual);
        if !dry {
            let (cards, _, _) = decklink::detect();
            cfg.check(&cards).map_err(bad)?;
            strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false)
                .map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
        }
        Ok::<_, (StatusCode, String)>(moved)
    })
    .await??;
    if !dry {
        let s3 = s.clone();
        blocking(move || reconcile_inputs(&s3)).await?;
        crate::nmos::apply(&s).await;
        tracing::info!("convention multicast changée par {}", me.username);
    }
    let total: usize = moved.iter().map(|m| m.moved + if keep { 0 } else { m.manual }).sum();
    Ok(Json(json!({ "moved": total, "emitters": moved })))
}

/// Ce que les applis lisent du matériel : réservé à la machine elle-même (les applis, lancées
/// par le Core) et aux administrateurs. Chaque connecteur porte le numéro d'appareil Desktop Video
/// à ouvrir.
async fn shared(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, MaybeUser(user): MaybeUser) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server and its administrators".into()));
    }
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        let (detected, _, _) = decklink::detect();
        let mxl = mxl_of(&s2);
        let sdi: Vec<Value> = cfg
            .cards
            .iter()
            .map(|c| {
                let d = detected.iter().find(|d| d.id == c.id);
                json!({
                    "id": c.id,
                    "name": c.name,
                    "model": d.map_or(c.model_name.as_str(), |d| d.model_name.as_str()),
                    "present": d.is_some(),
                    "genlock": c.genlock,
                    "genlockOffset": c.genlock_offset,
                    "connectors": c.connectors.iter().enumerate().map(|(i, k)| json!({
                        "number": i + 1,
                        "name": k.name,
                        "function": k.function,
                        "device": d.and_then(|d| d.devices.get(i)),
                        "share": match k.function {
                            Function::Input => s2.captures.share_of(&c.id, i as u32 + 1),
                            Function::Output if mxl.is_none() => Some(strata_share::sdi_out_path(&c.id, i as u32 + 1)),
                            _ => None,
                        },
                        // Avec MXL : le flux à lire (entrée) ou à écrire (sortie).
                        "mxlFlow": match k.function {
                            Function::Input => s2.captures.mxl_flow_of(&c.id, i as u32 + 1),
                            Function::Output if mxl.is_some() => Some(out_flow(&format!("sdi-out/{}/{}", c.id, i + 1)).to_string()),
                            _ => None,
                        },
                        // Le son embarqué d'une entrée (float32 48 kHz, les canaux de la carte).
                        "audioFlow": match k.function {
                            Function::Input if mxl.is_some() => Some(out_flow(&format!("sdi/{}/{}/audio", c.id, i + 1)).to_string()),
                            // Ce que l'appli écrit pour la sortie (float32 48 kHz) : embarqué.
                            Function::Output if mxl.is_some() => Some(out_flow(&format!("sdi-out/{}/{}/audio", c.id, i + 1)).to_string()),
                            _ => None,
                        },
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let ip = |name: &str| net::interface_ip(name).map(|ip: Ipv4Addr| ip.to_string());
        let r = &cfg.network;
        let gpu_set = gpu_tasks::settings();
        json!({
            "sdi": sdi,
            "network": {
                "management": {"interface": r.management, "ip": ip(&r.management)},
                "ndi": {"interface": r.ndi, "ip": ip(&r.ndi)},
                "mediaMode": r.media_mode,
                "media1": {"interface": r.media1, "ip": ip(&r.media1)},
                "media2": {"interface": r.media2, "ip": ip(&r.media2)},
                "ptp": {"interface": r.ptp, "ip": ip(&r.ptp)},
            },
            "ndi": {"configDir": ndi::config_dir(&s2.data_dir), "discovery": cfg.ndi.discovery, "machine": cfg.ndi.machine},
            // Les destinations NDI réservées à un plugin : le flux MXL qu'il peut écrire (image et son).
            "ndiOutputs": if s2.features.on(crate::features::NDI) && mxl.is_some() {
                cfg.ndi_outputs.iter().filter(|o| !o.plugin.is_empty()).map(|o| {
                    let st = s2.ndi_outputs.status_of(&o.id);
                    let own = ndi_out::out_flow(&o.id);
                    json!({
                        "id": o.id,
                        "name": o.name,
                        "app": o.plugin,
                        "mxlFlow": out_flow(&own).to_string(),
                        "audioFlow": out_flow(&crate::streams::audio_of(&own)).to_string(),
                        "connections": st.as_ref().and_then(|x| x.connections),
                    })
                }).collect::<Vec<_>>()
            } else {
                Vec::new()
            },
            // Un flux sortant : où l'appli qui l'envoie publie aussi ses images (pour l'aperçu).
            "flows": cfg.flows.iter().map(|f| {
                let mut v = json!(f);
                if mxl.is_some() {
                    v["mxlFlow"] = json!(out_flow(&format!("2110/{}", f.id)).to_string());
                } else if f.direction == Direction::Output {
                    v["share"] = json!(strata_share::flow_path(&f.id));
                }
                v
            }).collect::<Vec<_>>(),
            "ptp": cfg.ptp,
            // Les GPU : où encoder, décoder ou rendre ; leur rôle (`all`, `encode`, `decode`, `off` :
            // une appli n'y met que ce travail) et leur numéro NVIDIA (`-gpu`, `-hwaccel_device`).
            "gpus": gpu::detect().into_iter().map(|g| json!({"pci": g.pci, "vendor": g.vendor, "name": g.name, "driver": g.driver, "renderNode": g.render_node, "api": g.api, "encode": g.encode, "decode": g.decode, "ready": g.ready, "role": gpu_set.role(&g.pci), "index": g.index})).collect::<Vec<_>>(),
            "gpuMode": gpu_set.mode,
            "clock": {"source": cfg.clock.source, "house": cfg.clock.house, "timezone": s2.config.load().timezone},
            // MXL : le domaine où sont les flux (null : pas de MXL, le partage strata-share).
            "mxl": mxl.as_ref().map(|m| json!({"domain": m.domain(), "version": m.version})),
            // Les flux réseau tenus par le Core : entrées à lire, sorties à écrire.
            "streams": crate::streams::api::shared(&s2),
            // Les fonctions du Core actives (Réglages › Fonctions) : une appli n'offre que celles-là.
            "features": crate::features::DEFS.iter().map(|d| (d.id, s2.features.on(d.id))).collect::<std::collections::BTreeMap<_, _>>(),
        })
    })
    .await?;
    Ok(Json(v))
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
