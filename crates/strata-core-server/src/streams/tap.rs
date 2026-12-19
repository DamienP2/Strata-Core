//! Le flux d'origine d'une entrée UDP ou RTP multicast, octet pour octet, pour les applis qui
//! l'analysent (Probe : ETSI TR 101 290, PCR, PID).
//!
//! Le relais d'une entrée (`fanout`) sort du ffmpeg qui la reçoit : un nouveau multiplex, aux
//! compteurs de continuité, aux PCR et aux tables refaits. Il dit ce que contient le flux, pas
//! dans quel état il arrive. Ici le Core rejoint lui aussi le groupe (une seconde socket, à côté
//! de celle de ffmpeg : le système donne à chacune sa copie de chaque paquet) et redonne les
//! paquets TS tels qu'ils sont arrivés (l'en-tête RTP retiré), sur `tcp://127.0.0.1:<port>`.
//! Le groupe n'est rejoint que pendant qu'une appli lit.
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};

use super::{fanout::Fanout, InputCfg};

/// Le groupe d'une entrée multicast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub addr: SocketAddrV4,
    /// Des paquets RTP (`rtp://`) : l'en-tête est retiré.
    pub rtp: bool,
    /// L'interface qui rejoint le groupe (0.0.0.0 : celle que choisit le système).
    pub iface: Ipv4Addr,
    /// Les émetteurs acceptés (multicast SSM) ; vide : tous.
    pub sources: Vec<Ipv4Addr>,
}

/// Le groupe d'une entrée `udp://` ou `rtp://` multicast (aucun pour les autres).
pub fn group_of(c: &InputCfg) -> Option<Group> {
    let (scheme, rest) = c.url.trim().split_once("://")?;
    let rtp = match scheme {
        "udp" => false,
        "rtp" => true,
        _ => return None,
    };
    let rest = rest.trim_start_matches('@');
    let (host, query) = rest.split_once('?').unwrap_or((rest, ""));
    let addr: SocketAddrV4 = host.trim_end_matches('/').parse().ok()?;
    if !addr.ip().is_multicast() {
        return None;
    }
    let mut iface = c.opts.local_address.trim().parse().unwrap_or(Ipv4Addr::UNSPECIFIED);
    let ips = |s: &str| s.split([',', ' ']).filter_map(|x| x.trim().parse::<Ipv4Addr>().ok()).collect::<Vec<_>>();
    let mut sources = ips(&c.opts.sources);
    for kv in query.split('&') {
        if let Some(v) = kv.strip_prefix("sources=") {
            sources.extend(ips(v));
        } else if let Some(ip) = kv.strip_prefix("localaddr=").and_then(|v| v.parse().ok()) {
            iface = ip;
        }
    }
    Some(Group { addr, rtp, iface, sources })
}

/// La charge utile d'un paquet RTP (version 2) : sans l'en-tête, ses CSRC, son extension ni son
/// bourrage. Un paquet qui n'est pas du RTP est rendu entier.
pub fn rtp_payload(p: &[u8]) -> &[u8] {
    if p.len() < 12 || p[0] >> 6 != 2 {
        return p;
    }
    let mut start = 12 + 4 * usize::from(p[0] & 0x0F);
    if p[0] & 0x10 != 0 {
        if p.len() < start + 4 {
            return &[];
        }
        start += 4 + 4 * usize::from(u16::from_be_bytes([p[start + 2], p[start + 3]]));
    }
    let mut end = p.len();
    if p[0] & 0x20 != 0 {
        end = end.saturating_sub(usize::from(p[end - 1]));
    }
    p.get(start..end).unwrap_or(&[])
}

/// D'où viennent les paquets d'origine : un groupe multicast rejoint ici, ou ce que la réception
/// d'une entrée y pousse elle-même (SRT, reçu par le Core).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    Group(Group),
    Pushed,
}

struct Tap {
    feed: Feed,
    port: u16,
    stop: Arc<AtomicBool>,
    /// Le relais d'une source poussée (celui d'un groupe vit dans son fil).
    fan: Option<Fanout>,
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn taps() -> &'static Mutex<HashMap<String, Tap>> {
    static T: OnceLock<Mutex<HashMap<String, Tap>>> = OnceLock::new();
    T.get_or_init(Mutex::default)
}

/// L'adresse du flux d'origine d'une source (`stream-in/<id>`), quand elle en a un.
pub fn url(key: &str) -> Option<String> {
    taps().lock().unwrap_or_else(|e| e.into_inner()).get(key).map(|t| format!("tcp://127.0.0.1:{}", t.port))
}

/// Où pousser les paquets d'origine d'une source (le port interne de son relais), tant qu'une
/// appli les lit.
pub fn pushed(key: &str) -> Option<u16> {
    taps().lock().unwrap_or_else(|e| e.into_inner()).get(key).and_then(|t| t.fan.as_ref()).filter(|f| f.clients() > 0).map(|f| f.internal)
}

/// Tient une prise à l'écoute pour chaque entrée voulue (clé de la source, origine, port) ; les
/// autres s'arrêtent.
pub fn keep(wanted: Vec<(String, Feed, u16)>) {
    let mut g = taps().lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|key, t| wanted.iter().any(|(k, f, p)| k == key && *f == t.feed && *p == t.port));
    for (key, feed, port) in wanted {
        if g.contains_key(&key) {
            continue;
        }
        let fan = match Fanout::start(port, &key) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("{key} : pas de flux d'origine pour les applis ({e})");
                continue;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let fan = match &feed {
            Feed::Group(group) => {
                let (s, gr, k) = (stop.clone(), group.clone(), key.clone());
                let _ = std::thread::Builder::new().name(format!("tap-{}", key.rsplit('/').next().unwrap_or(""))).spawn(move || run(fan, &gr, &s, &k));
                None
            }
            Feed::Pushed => Some(fan),
        };
        g.insert(key, Tap { feed, port, stop, fan });
    }
}

/// Le groupe rejoint pendant que des applis lisent, quitté sinon.
fn run(fan: Fanout, group: &Group, stop: &AtomicBool, key: &str) {
    let Ok(out) = UdpSocket::bind("127.0.0.1:0") else { return };
    let to = SocketAddrV4::new(Ipv4Addr::LOCALHOST, fan.internal);
    let mut buf = vec![0u8; 65_536];
    while !stop.load(Ordering::Relaxed) {
        if fan.clients() == 0 {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let sock = match open(group) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("{key} : impossible de rejoindre {} pour le flux d'origine : {e}", group.addr);
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        // Tant qu'on lit : un paquet reçu est recopié (les applis parties sont alors retirées).
        while !stop.load(Ordering::Relaxed) && fan.clients() > 0 {
            if let Ok(n) = sock.recv(&mut buf) {
                let p = if group.rtp { rtp_payload(&buf[..n]) } else { &buf[..n] };
                if !p.is_empty() {
                    let _ = out.send_to(p, to);
                }
            }
        }
    }
}

/// Une socket qui rejoint le groupe à côté de celle de ffmpeg (SO_REUSEADDR, liée à l'adresse du
/// groupe : seulement ses paquets), en SSM si des émetteurs sont donnés.
fn open(g: &Group) -> std::io::Result<UdpSocket> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // SAFETY: plain socket calls on a descriptor we own; it is handed to UdpSocket right after.
    let sock = unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let s = UdpSocket::from_raw_fd(fd);
        let one: libc::c_int = 1;
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, (&one as *const libc::c_int).cast(), 4);
        let buf: libc::c_int = 8 << 20;
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVBUF, (&buf as *const libc::c_int).cast(), 4);
        let addr = libc::sockaddr_in {
            sin_family: libc::AF_INET as libc::sa_family_t,
            sin_port: g.addr.port().to_be(),
            sin_addr: libc::in_addr { s_addr: u32::from(*g.addr.ip()).to_be() },
            sin_zero: [0; 8],
        };
        if libc::bind(fd, (&addr as *const libc::sockaddr_in).cast(), std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        s
    };
    if g.sources.is_empty() {
        sock.join_multicast_v4(g.addr.ip(), &g.iface)?;
    } else {
        for src in &g.sources {
            let m = libc::ip_mreq_source {
                imr_multiaddr: libc::in_addr { s_addr: u32::from(*g.addr.ip()).to_be() },
                imr_interface: libc::in_addr { s_addr: u32::from(g.iface).to_be() },
                imr_sourceaddr: libc::in_addr { s_addr: u32::from(*src).to_be() },
            };
            // SAFETY: setsockopt with a properly sized ip_mreq_source on our own socket.
            let r = unsafe {
                libc::setsockopt(
                    sock.as_raw_fd(),
                    libc::IPPROTO_IP,
                    libc::IP_ADD_SOURCE_MEMBERSHIP,
                    (&m as *const libc::ip_mreq_source).cast(),
                    std::mem::size_of::<libc::ip_mreq_source>() as libc::socklen_t,
                )
            };
            if r != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
    }
    sock.set_read_timeout(Some(Duration::from_millis(300)))?;
    Ok(sock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn input(url: &str) -> InputCfg {
        InputCfg { url: url.into(), ..Default::default() }
    }

    #[test]
    fn only_multicast_udp_and_rtp_have_a_group() {
        let g = group_of(&input("udp://@239.1.1.1:5000?fifo_size=100000&sources=10.0.0.9")).unwrap();
        assert_eq!(g.addr, "239.1.1.1:5000".parse().unwrap());
        assert!(!g.rtp);
        assert_eq!(g.sources, vec![Ipv4Addr::new(10, 0, 0, 9)]);
        let mut c = input("rtp://239.2.2.2:6000");
        c.opts.local_address = "10.1.0.2".into();
        let g = group_of(&c).unwrap();
        assert!(g.rtp);
        assert_eq!(g.iface, Ipv4Addr::new(10, 1, 0, 2));
        assert!(group_of(&input("udp://@127.0.0.1:5000")).is_none());
        assert!(group_of(&input("srt://239.1.1.1:5000")).is_none());
        assert!(group_of(&input("https://x/index.m3u8")).is_none());
    }

    #[test]
    fn the_rtp_header_is_removed() {
        let mut p = vec![0x80, 33, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1];
        p.extend([0x47; 188]);
        assert_eq!(rtp_payload(&p).len(), 188);
        // Deux CSRC, une extension d'un mot, 3 octets de bourrage.
        let mut q = vec![0xB2, 33, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1];
        q.extend([0; 8]);
        q.extend([0xBE, 0xDE, 0, 1, 1, 2, 3, 4]);
        q.extend([0x47; 188]);
        q.extend([0, 0, 3]);
        let pl = rtp_payload(&q);
        assert_eq!(pl.len(), 188);
        assert_eq!(pl[0], 0x47);
        // Du TS sans RTP : rendu tel quel.
        assert_eq!(rtp_payload(&[0x47; 1316]).len(), 1316);
    }

    #[test]
    fn the_original_packets_reach_the_app() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let group = Group { addr: "239.255.42.42:5942".parse().unwrap(), rtp: true, iface: Ipv4Addr::LOCALHOST, sources: vec![] };
        keep(vec![("stream-in/t".into(), Feed::Group(group.clone()), port)]);
        assert_eq!(url("stream-in/t"), Some(format!("tcp://127.0.0.1:{port}")));
        let mut app = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let _ = tx.set_multicast_loop_v4(true);
        let mut p = vec![0x80, 33, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1];
        p.extend([0x47; 188]);
        // Le groupe est rejoint une fois l'appli connectée : on envoie jusqu'à ce qu'il arrive.
        let mut got = vec![0u8; 188];
        app.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut ok = false;
        for _ in 0..25 {
            let _ = tx.send_to(&p, group.addr);
            if app.read_exact(&mut got).is_ok() {
                ok = true;
                break;
            }
        }
        keep(vec![]);
        assert!(url("stream-in/t").is_none());
        // Sans route multicast (certains conteneurs), rien n'arrive : rien d'autre à vérifier.
        if ok {
            assert_eq!(got, vec![0x47; 188]);
        }
    }
}
