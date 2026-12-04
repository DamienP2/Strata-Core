//! Les horloges PTP du réseau : écoutées quelques secondes (les messages PTP sur UDP, ports 319 et
//! 320, groupes 224.0.1.129 et 224.0.0.107), sans rien envoyer. Pour chaque grandmaster annoncé :
//! son domaine, ses priorités, sa classe, et les intervalles qu'il emploie vraiment (annonces,
//! sync) ; la mesure du délai qu'on voit passer (E2E ou P2P). De quoi régler ptp4l comme le
//! réseau, au lieu de deviner : un domaine ou un intervalle d'annonce qui ne sont pas ceux du
//! grandmaster, et ptp4l ne le retient jamais.
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

use serde::Serialize;

/// Les groupes PTP sur IPv4 : tous les messages, et ceux pair à pair.
const GROUPS: [Ipv4Addr; 2] = [Ipv4Addr::new(224, 0, 1, 129), Ipv4Addr::new(224, 0, 0, 107)];

/// Un grandmaster vu sur le réseau (d'après ses annonces).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub domain: u8,
    /// Son identité (`ac1f6b.fffe.0a0b0c`, comme ptp4l l'écrit).
    pub grandmaster: String,
    /// Qui l'annonce : lui, ou un switch « boundary » qui le relaie (identité et adresse).
    pub announcers: Vec<Announcer>,
    pub priority1: u8,
    pub priority2: u8,
    /// 6 : calé sur une source primaire (GPS) ; 7 : l'a perdue, tient l'heure ; 248 : par défaut.
    pub clock_class: u8,
    /// La précision annoncée (0x20 : 25 ns ; 0x21 : 100 ns ; 0xFE : inconnue).
    pub clock_accuracy: u8,
    pub variance: u16,
    pub steps_removed: u16,
    /// D'où il tient l'heure (0x20 : GPS ; 0x10 : horloge atomique ; 0xA0 : son oscillateur).
    pub time_source: u8,
    pub utc_offset: i16,
    /// Les intervalles vus, en log2 de secondes : annonces, sync.
    pub log_announce: Option<i8>,
    pub log_sync: Option<i8>,
    /// Sync en deux temps (Follow_Up) : la plupart des grandmasters.
    pub two_step: Option<bool>,
    /// `e2e` (Delay_Resp vus), `p2p` (Pdelay vus), ou inconnu.
    pub delay: Option<&'static str>,
    pub announces: u32,
    pub syncs: u32,
    /// La version de ses messages : `2.0` (IEEE 1588-2008) ou `2.1` (IEEE 1588-2019).
    pub version: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Announcer {
    pub identity: String,
    pub address: String,
}

/// Ce que l'écoute a vu.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub found: Vec<Found>,
    /// Les messages PTP reçus, et ceux d'autres versions ou illisibles.
    pub messages: u32,
    /// Des messages PTP version 1 (IEEE 1588-2002) : ptp4l ne les comprend pas.
    pub v1_messages: u32,
    /// Ce qui a empêché d'écouter (un port pris, pas de droits).
    pub errors: Vec<String>,
    pub seconds: u64,
}

/// Une identité d'horloge comme ptp4l l'écrit : `xxxxxx.xxxx.xxxxxx`.
fn identity(b: &[u8]) -> String {
    let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}.{}.{}", h[..3].concat(), h[3..5].concat(), h[5..8].concat())
}

/// Un message PTP v2 lu : (domaine, type, identité de l'envoyeur, intervalle, deux temps).
struct Header {
    kind: u8,
    domain: u8,
    source: String,
    log_interval: i8,
    two_step: bool,
    /// 0 : PTP 2.0 ; 1 : PTP 2.1 (le quartet haut du 2e octet).
    minor: u8,
}

fn header(b: &[u8]) -> Option<Header> {
    if b.len() < 34 || b[1] & 0x0f != 2 {
        return None;
    }
    Some(Header { kind: b[0] & 0x0f, domain: b[4], source: identity(&b[20..28]), log_interval: b[33] as i8, two_step: b[6] & 0x02 != 0, minor: b[1] >> 4 })
}

/// Un message PTP version 1 (IEEE 1588-2002) : sa version sur les deux premiers octets.
fn is_v1(b: &[u8]) -> bool {
    b.len() >= 2 && b[0] == 0 && b[1] == 1
}

/// Ajoute un message vu à ce que l'on sait des horloges.
fn take(
    found: &mut BTreeMap<(u8, String), Found>,
    sync_of: &mut BTreeMap<(u8, String), (i8, bool, u32)>,
    delay: &mut BTreeMap<u8, &'static str>,
    b: &[u8],
    from: SocketAddr,
) -> bool {
    let Some(h) = header(b) else { return false };
    match h.kind {
        // Announce.
        0x0b if b.len() >= 64 => {
            let gm = identity(&b[53..61]);
            let f = found.entry((h.domain, gm.clone())).or_insert_with(|| Found { domain: h.domain, grandmaster: gm, ..Found::default() });
            f.utc_offset = i16::from_be_bytes([b[44], b[45]]);
            f.priority1 = b[47];
            f.clock_class = b[48];
            f.clock_accuracy = b[49];
            f.variance = u16::from_be_bytes([b[50], b[51]]);
            f.priority2 = b[52];
            f.steps_removed = u16::from_be_bytes([b[61], b[62]]);
            f.time_source = b[63];
            f.log_announce = Some(h.log_interval);
            f.version = format!("2.{}", h.minor);
            f.announces += 1;
            if !f.announcers.iter().any(|a| a.identity == h.source) {
                f.announcers.push(Announcer { identity: h.source, address: from.ip().to_string() });
            }
        }
        // Sync.
        0x00 => {
            let e = sync_of.entry((h.domain, h.source)).or_insert((h.log_interval, h.two_step, 0));
            *e = (h.log_interval, h.two_step, e.2 + 1);
        }
        // Delay_Resp : bout à bout ; Pdelay_Req / Pdelay_Resp : pair à pair.
        0x09 => {
            delay.entry(h.domain).or_insert("e2e");
        }
        0x02 | 0x03 => {
            delay.insert(h.domain, "p2p");
        }
        _ => {}
    }
    true
}

/// Écoute `secs` secondes sur l'interface d'adresse `ip` (None : toutes).
pub fn scan(ip: Option<Ipv4Addr>, secs: u64) -> Scan {
    let mut errors = Vec::new();
    let mut socks: Vec<UdpSocket> = Vec::new();
    for port in [319u16, 320] {
        match super::sap::shared_socket(port) {
            Ok(s) => {
                for g in GROUPS {
                    let _ = s.join_multicast_v4(&g, &ip.unwrap_or(Ipv4Addr::UNSPECIFIED));
                }
                let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                socks.push(s);
            }
            Err(e) => errors.push(format!("port {port}: {e}")),
        }
    }
    let (mut found, mut sync_of, mut delay) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    let (mut messages, mut v1) = (0u32, 0u32);
    let end = Instant::now() + Duration::from_secs(secs);
    let mut buf = [0u8; 1500];
    while Instant::now() < end && !socks.is_empty() {
        for s in &socks {
            while let Ok((n, from)) = s.recv_from(&mut buf) {
                if take(&mut found, &mut sync_of, &mut delay, &buf[..n], from) {
                    messages += 1;
                } else if is_v1(&buf[..n]) {
                    v1 += 1;
                }
                if Instant::now() >= end {
                    break;
                }
            }
        }
    }
    let mut out: Vec<Found> = found.into_values().collect();
    for f in &mut out {
        // Les sync de ceux qui l'annoncent (le grandmaster, ou le switch qui le relaie).
        if let Some((log, two, n)) = f.announcers.iter().find_map(|a| sync_of.get(&(f.domain, a.identity.clone()))) {
            (f.log_sync, f.two_step, f.syncs) = (Some(*log), Some(*two), *n);
        }
        f.delay = delay.get(&f.domain).copied();
    }
    // Le meilleur d'abord, comme le choisirait PTP : priorité 1, classe, précision, priorité 2.
    out.sort_by_key(|f| (f.domain, f.priority1, f.clock_class, f.clock_accuracy, f.priority2));
    Scan { found: out, messages, v1_messages: v1, errors, seconds: secs }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn announce(domain: u8, gm: [u8; 8], log: i8) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[0] = 0x0b;
        b[1] = 0x02;
        b[4] = domain;
        b[20..28].copy_from_slice(&gm);
        b[33] = log as u8;
        b[44..46].copy_from_slice(&37i16.to_be_bytes());
        b[47] = 128;
        b[48] = 6;
        b[49] = 0x21;
        b[52] = 128;
        b[53..61].copy_from_slice(&gm);
        b[63] = 0x20;
        b
    }

    #[test]
    fn a_grandmaster_and_its_intervals_are_read_from_what_passes() {
        let gm = [0xac, 0x1f, 0x6b, 0xff, 0xfe, 0x0a, 0x0b, 0x0c];
        let from: SocketAddr = "10.0.0.1:320".parse().unwrap();
        let (mut found, mut sync_of, mut delay) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        assert!(take(&mut found, &mut sync_of, &mut delay, &announce(0, gm, 0), from));
        // Un sync en deux temps, 8 par seconde ; une réponse de délai (E2E).
        let mut sync = vec![0u8; 44];
        (sync[0], sync[1], sync[4], sync[6], sync[33]) = (0x00, 0x02, 0, 0x02, (-3i8) as u8);
        sync[20..28].copy_from_slice(&gm);
        take(&mut found, &mut sync_of, &mut delay, &sync, from);
        let mut resp = vec![0u8; 54];
        (resp[0], resp[1]) = (0x09, 0x02);
        take(&mut found, &mut sync_of, &mut delay, &resp, from);
        // Un PTP v1 : ignoré.
        assert!(!take(&mut found, &mut sync_of, &mut delay, &[0u8; 40], from));
        let f = found.get(&(0, "ac1f6b.fffe.0a0b0c".to_string())).unwrap();
        assert_eq!(f.version, "2.0");
        // Un message PTP 2.1 (quartet haut du 2e octet) ; un PTP v1.
        let mut v21 = announce(4, gm, -2);
        v21[1] = 0x12;
        take(&mut found, &mut sync_of, &mut delay, &v21, from);
        assert_eq!(found.get(&(4, "ac1f6b.fffe.0a0b0c".to_string())).unwrap().version, "2.1");
        assert!(is_v1(&[0, 1, 0, 0]) && !is_v1(&announce(0, gm, 0)));
        let f = found.get(&(0, "ac1f6b.fffe.0a0b0c".to_string())).unwrap();
        assert_eq!((f.domain, f.priority1, f.clock_class, f.utc_offset, f.log_announce), (0, 128, 6, 37, Some(0)));
        assert_eq!(f.announcers, vec![Announcer { identity: "ac1f6b.fffe.0a0b0c".into(), address: "10.0.0.1".into() }]);
        assert_eq!(sync_of.get(&(0, "ac1f6b.fffe.0a0b0c".to_string())), Some(&(-3, true, 1)));
        assert_eq!(delay.get(&0), Some(&"e2e"));
    }

    #[test]
    fn nothing_on_the_network_is_an_empty_scan() {
        let s = scan(Some(Ipv4Addr::LOCALHOST), 1);
        assert!(s.found.is_empty());
    }
}
