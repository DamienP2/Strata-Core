//! Les entrées SRT reçues par le Core lui-même (libsrt, celle de ffmpeg), puis passées à ffmpeg
//! sur un port local.
//!
//! Avant, ffmpeg ouvrait la connexion SRT : elle tombait à chaque relance de la lecture (un format
//! qui change, un programme), et rien de ce que SRT sait du lien n'était lisible. Ici :
//! - la connexion tient tant que l'entrée est réglée ainsi, ffmpeg peut repartir sans la couper ;
//! - les mesures du lien (aller-retour, débit, paquets perdus, retransmis, arrivés trop tard,
//!   latence négociée, chiffrement) sont relevées chaque seconde, avec 5 minutes d'historique ;
//! - les paquets reçus servent aussi le flux d'origine aux applis qui analysent le transport
//!   (Probe : TR 101 290), comme pour une entrée multicast.
//!
//! Sans libsrt sur la machine, ffmpeg reçoit l'entrée lui-même, comme avant.
use std::{
    collections::{HashMap, VecDeque},
    ffi::{c_char, c_int, c_void, CStr},
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use serde::Serialize;

use super::InputCfg;

type Sock = c_int;

// Les options de libsrt (srt.h, stables d'une version à l'autre).
const SRTO_RCVSYN: c_int = 2;
const SRTO_RENDEZVOUS: c_int = 12;
const SRTO_RCVTIMEO: c_int = 14;
const SRTO_LATENCY: c_int = 23;
const SRTO_PASSPHRASE: c_int = 26;
const SRTO_PBKEYLEN: c_int = 27;
const SRTO_PEERVERSION: c_int = 35;
const SRTO_RCVKMSTATE: c_int = 41;
const SRTO_STREAMID: c_int = 46;
const SRTS_CONNECTED: c_int = 5;

/// Les mesures d'une seconde (`srt_bistats`), lues à leur place dans la structure de libsrt 1.5
/// (`CBytePerfMon` : 496 octets ; les versions suivantes ajoutent à la fin).
mod at {
    pub const PKT_RCV_UNDECRYPT_TOTAL: usize = 72;
    pub const PKT_RECV: usize = 144;
    pub const PKT_RCV_LOSS: usize = 156;
    pub const PKT_RCV_RETRANS: usize = 164;
    pub const MBPS_RECV_RATE: usize = 192;
    pub const PKT_RCV_BELATED: usize = 224;
    pub const PKT_RCV_DROP: usize = 236;
    pub const MS_RTT: usize = 328;
    pub const MBPS_BANDWIDTH: usize = 336;
    pub const MS_RCV_BUF: usize = 388;
    pub const MS_RCV_TSBPD_DELAY: usize = 392;
}

#[repr(C, align(8))]
struct PerfMon([u8; 2048]);

impl PerfMon {
    fn i32(&self, at: usize) -> i64 {
        i64::from(i32::from_ne_bytes(self.0[at..at + 4].try_into().unwrap_or_default()))
    }
    fn i64(&self, at: usize) -> i64 {
        i64::from_ne_bytes(self.0[at..at + 8].try_into().unwrap_or_default())
    }
    fn f64(&self, at: usize) -> f64 {
        f64::from_ne_bytes(self.0[at..at + 8].try_into().unwrap_or_default())
    }
}

struct Lib {
    _lib: libloading::Library,
    create: unsafe extern "C" fn() -> Sock,
    bind: unsafe extern "C" fn(Sock, *const libc::sockaddr, c_int) -> c_int,
    listen: unsafe extern "C" fn(Sock, c_int) -> c_int,
    accept: unsafe extern "C" fn(Sock, *mut libc::sockaddr, *mut c_int) -> Sock,
    connect: unsafe extern "C" fn(Sock, *const libc::sockaddr, c_int) -> c_int,
    close: unsafe extern "C" fn(Sock) -> c_int,
    setflag: unsafe extern "C" fn(Sock, c_int, *const c_void, c_int) -> c_int,
    getflag: unsafe extern "C" fn(Sock, c_int, *mut c_void, *mut c_int) -> c_int,
    recvmsg: unsafe extern "C" fn(Sock, *mut c_char, c_int) -> c_int,
    bistats: unsafe extern "C" fn(Sock, *mut c_void, c_int, c_int) -> c_int,
    state: unsafe extern "C" fn(Sock) -> c_int,
    lasterror: unsafe extern "C" fn() -> *const c_char,
    rejectreason: unsafe extern "C" fn(Sock) -> c_int,
    rejectstr: unsafe extern "C" fn(c_int) -> *const c_char,
}

/// libsrt, chargée une fois (celle que ffmpeg utilise : GnuTLS sur Ubuntu).
fn lib() -> Option<&'static Lib> {
    static L: OnceLock<Option<Lib>> = OnceLock::new();
    L.get_or_init(|| {
        let names = ["libsrt-gnutls.so.1.5", "libsrt-openssl.so.1.5", "libsrt.so.1.5", "libsrt.so.1", "libsrt.so"];
        // SAFETY: loading libsrt runs its initialisers only; the symbols are looked up with the
        // C signatures of srt.h (1.5).
        let l = names.iter().find_map(|n| unsafe { libloading::Library::new(n) }.ok())?;
        unsafe {
            macro_rules! sym {
                ($n:literal) => {
                    *l.get(concat!($n, "\0").as_bytes()).ok()?
                };
            }
            let startup: unsafe extern "C" fn() -> c_int = sym!("srt_startup");
            let loglevel: unsafe extern "C" fn(c_int) = sym!("srt_setloglevel");
            let lib = Lib {
                create: sym!("srt_create_socket"),
                bind: sym!("srt_bind"),
                listen: sym!("srt_listen"),
                accept: sym!("srt_accept"),
                connect: sym!("srt_connect"),
                close: sym!("srt_close"),
                setflag: sym!("srt_setsockflag"),
                getflag: sym!("srt_getsockflag"),
                recvmsg: sym!("srt_recvmsg"),
                bistats: sym!("srt_bistats"),
                state: sym!("srt_getsockstate"),
                lasterror: sym!("srt_getlasterror_str"),
                rejectreason: sym!("srt_getrejectreason"),
                rejectstr: sym!("srt_rejectreason_str"),
                _lib: l,
            };
            if startup() < 0 {
                return None;
            }
            // Ses erreurs sont dites dans l'état de l'entrée, pas dans le journal (LOG_CRIT).
            loglevel(2);
            Some(lib)
        }
    })
    .as_ref()
}

/// libsrt est là : le Core reçoit les entrées SRT lui-même.
pub fn available() -> bool {
    lib().is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Caller,
    Listener,
    Rendezvous,
}

/// Ce qu'il faut pour ouvrir la connexion (l'adresse et les réglages de l'entrée).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub mode: Mode,
    pub host: String,
    pub port: u16,
    pub latency_ms: Option<u32>,
    pub passphrase: String,
    pub key_len: u8,
    pub stream_id: String,
    pub local: Option<IpAddr>,
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Les réglages d'une entrée `srt://` : ceux de l'entrée, puis ceux de l'adresse
/// (`?mode=…&latency=…`, à la façon de ffmpeg : la latence y est en µs).
pub fn params_of(c: &InputCfg) -> Option<Params> {
    let rest = c.url.trim().strip_prefix("srt://")?;
    let (hostport, query) = rest.split_once('?').unwrap_or((rest, ""));
    let hostport = hostport.trim_end_matches('/').trim_start_matches('@');
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
        let (h, p) = h.split_once("]:")?;
        (h.to_string(), p)
    } else {
        let (h, p) = hostport.rsplit_once(':')?;
        (h.to_string(), p)
    };
    let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
    let o = &c.opts;
    let mut p = Params {
        mode: match o.srt_mode.as_str() {
            "listener" => Mode::Listener,
            "rendezvous" => Mode::Rendezvous,
            "caller" => Mode::Caller,
            _ if host.is_empty() || host == "0.0.0.0" || host == "::" => Mode::Listener,
            _ => Mode::Caller,
        },
        host,
        port,
        latency_ms: (o.srt_latency_ms > 0).then_some(o.srt_latency_ms),
        passphrase: o.srt_passphrase.clone(),
        key_len: o.srt_key_len,
        stream_id: o.srt_stream_id.clone(),
        local: o.local_address.trim().parse().ok(),
    };
    for kv in query.split('&').filter(|kv| !kv.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        let v = unescape(v);
        match k {
            "mode" => {
                p.mode = match v.as_str() {
                    "listener" => Mode::Listener,
                    "rendezvous" => Mode::Rendezvous,
                    _ => Mode::Caller,
                }
            }
            "latency" | "rcvlatency" => p.latency_ms = v.parse::<u64>().ok().map(|us| (us / 1000) as u32),
            "passphrase" => p.passphrase = v,
            "pbkeylen" => p.key_len = v.parse().unwrap_or(p.key_len),
            "streamid" => p.stream_id = v,
            "localaddr" => p.local = v.parse().ok(),
            _ => {}
        }
    }
    Some(p)
}

/// Une seconde du lien, pour le graphique.
#[derive(Serialize, Clone, Copy, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    /// Secondes depuis l'époque Unix.
    pub t: u64,
    pub rtt_ms: f32,
    pub mbps: f32,
    pub lost: u32,
    pub retransmitted: u32,
    pub dropped: u32,
    pub buffer_ms: u32,
}

/// L'état du lien SRT d'une entrée, tel que libsrt le mesure.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub mode: Mode,
    /// `connecting`, `listening` (en attente d'un appelant) ou `connected`.
    pub state: &'static str,
    pub error: Option<String>,
    /// L'autre bout (adresse:port), et son identifiant de flux (`streamid`).
    pub peer: Option<String>,
    pub stream_id: Option<String>,
    pub peer_version: Option<String>,
    /// Depuis quand connecté (ms Unix), combien de connexions depuis le départ.
    pub connected_since: Option<u64>,
    pub connections: u32,
    /// `none`, `secured`, `securing`, `no passphrase` ou `bad passphrase`.
    pub encryption: Option<&'static str>,
    pub rtt_ms: f64,
    /// Le débit reçu, et la capacité du lien estimée par SRT.
    pub rate_mbps: f64,
    pub link_mbps: f64,
    /// La latence négociée (le retard de livraison), et ce que la réserve tient en ce moment.
    pub latency_ms: u32,
    pub buffer_ms: u32,
    /// Depuis le départ de l'entrée (toutes connexions) : paquets reçus, perdus en route,
    /// retransmis, arrivés trop tard (après la latence : manquants pour le décodeur), en retard
    /// mais ignorés, illisibles (mauvaise clé).
    pub received: u64,
    pub lost: u64,
    pub retransmitted: u64,
    pub dropped: u64,
    pub belated: u64,
    pub undecrypted: u64,
    /// Les 5 dernières minutes, une mesure par seconde.
    pub history: VecDeque<Sample>,
}

const HISTORY: usize = 300;

impl Stats {
    fn new(mode: Mode) -> Stats {
        Stats {
            mode,
            state: "connecting",
            error: None,
            peer: None,
            stream_id: None,
            peer_version: None,
            connected_since: None,
            connections: 0,
            encryption: None,
            rtt_ms: 0.0,
            rate_mbps: 0.0,
            link_mbps: 0.0,
            latency_ms: 0,
            buffer_ms: 0,
            received: 0,
            lost: 0,
            retransmitted: 0,
            dropped: 0,
            belated: 0,
            undecrypted: 0,
            history: VecDeque::with_capacity(HISTORY),
        }
    }

    /// Une seconde de plus (`m` : les compteurs remis à zéro à chaque lecture).
    fn add(&mut self, m: &PerfMon, undecrypted_total: &mut i64) {
        let n = |v: i64| v.max(0) as u64;
        let (lost, retrans, dropped) = (n(m.i32(at::PKT_RCV_LOSS)), n(m.i32(at::PKT_RCV_RETRANS)), n(m.i32(at::PKT_RCV_DROP)));
        self.received += n(m.i64(at::PKT_RECV));
        self.lost += lost;
        self.retransmitted += retrans;
        self.dropped += dropped;
        self.belated += n(m.i64(at::PKT_RCV_BELATED));
        // Ce compteur-là n'a pas de version « depuis la dernière lecture ».
        let u = m.i32(at::PKT_RCV_UNDECRYPT_TOTAL);
        self.undecrypted += n(u - *undecrypted_total);
        *undecrypted_total = u;
        self.rtt_ms = m.f64(at::MS_RTT);
        self.rate_mbps = m.f64(at::MBPS_RECV_RATE);
        self.link_mbps = m.f64(at::MBPS_BANDWIDTH);
        self.latency_ms = m.i32(at::MS_RCV_TSBPD_DELAY).max(0) as u32;
        self.buffer_ms = m.i32(at::MS_RCV_BUF).max(0) as u32;
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(Sample {
            t: now_ms() / 1000,
            rtt_ms: self.rtt_ms as f32,
            mbps: self.rate_mbps as f32,
            lost: lost as u32,
            retransmitted: retrans as u32,
            dropped: dropped as u32,
            buffer_ms: self.buffer_ms,
        });
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

struct Gateway {
    params: Params,
    /// Le port local où ffmpeg lit (`udp://127.0.0.1:<port>`).
    port: u16,
    stop: Arc<AtomicBool>,
    stats: Arc<Mutex<Stats>>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn gateways() -> &'static Mutex<HashMap<String, Gateway>> {
    static G: OnceLock<Mutex<HashMap<String, Gateway>>> = OnceLock::new();
    G.get_or_init(Mutex::default)
}

/// Tient une réception pour chaque entrée SRT voulue (identifiant, réglages, nom, clé de la
/// source pour son flux d'origine) ; les autres s'arrêtent.
pub fn keep(wanted: Vec<(String, Params, String, String)>) {
    let Some(lib) = lib() else { return };
    let mut g = gateways().lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|id, gw| wanted.iter().any(|(i, p, _, _)| i == id && *p == gw.params));
    for (id, params, name, key) in wanted {
        if g.contains_key(&id) {
            continue;
        }
        let Ok(port) = UdpSocket::bind("127.0.0.1:0").and_then(|s| s.local_addr()).map(|a| a.port()) else { continue };
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(Stats::new(params.mode)));
        let (p, s, st) = (params.clone(), stop.clone(), stats.clone());
        let spawned = std::thread::Builder::new().name(format!("srt-{id}")).spawn(move || run(lib, &p, port, &s, &st, &name, &key));
        if spawned.is_ok() {
            g.insert(id, Gateway { params, port, stop, stats });
        }
    }
}

/// L'adresse locale où ffmpeg lit une entrée SRT reçue par le Core.
pub fn local_url(id: &str) -> Option<String> {
    gateways().lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|g| format!("udp://127.0.0.1:{}", g.port))
}

/// L'état du lien d'une entrée SRT reçue par le Core.
pub fn stats(id: &str) -> Option<Stats> {
    gateways().lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|g| g.stats.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

fn error_text(lib: &Lib) -> String {
    // SAFETY: srt_getlasterror_str returns a thread-local NUL-terminated string.
    unsafe { CStr::from_ptr((lib.lasterror)()) }.to_string_lossy().into_owned()
}

fn set_int(lib: &Lib, s: Sock, opt: c_int, v: c_int) {
    // SAFETY: the option takes an int; the pointer is valid for the call.
    unsafe { (lib.setflag)(s, opt, (&v as *const c_int).cast(), 4) };
}

fn set_str(lib: &Lib, s: Sock, opt: c_int, v: &str) -> Result<(), String> {
    // SAFETY: string options take a byte buffer and its length.
    if unsafe { (lib.setflag)(s, opt, v.as_ptr().cast(), v.len() as c_int) } < 0 {
        return Err(error_text(lib));
    }
    Ok(())
}

fn get_int(lib: &Lib, s: Sock, opt: c_int) -> Option<c_int> {
    let mut v: c_int = 0;
    let mut len: c_int = 4;
    // SAFETY: int-sized option read into an int.
    (unsafe { (lib.getflag)(s, opt, (&mut v as *mut c_int).cast(), &mut len) } == 0).then_some(v)
}

fn get_str(lib: &Lib, s: Sock, opt: c_int) -> Option<String> {
    let mut buf = [0u8; 600];
    let mut len = buf.len() as c_int;
    // SAFETY: the buffer and its length are given to libsrt, which writes at most `len` bytes.
    if unsafe { (lib.getflag)(s, opt, buf.as_mut_ptr().cast(), &mut len) } != 0 {
        return None;
    }
    let s = String::from_utf8_lossy(&buf[..(len.max(0) as usize).min(buf.len())]).trim_end_matches('\0').to_string();
    (!s.is_empty()).then_some(s)
}

/// Une adresse en `sockaddr` pour libsrt.
fn sockaddr(a: SocketAddr) -> (libc::sockaddr_storage, c_int) {
    // SAFETY: sockaddr_storage is plain old data, valid when zeroed.
    let mut ss: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let len = match a {
        SocketAddr::V4(v) => {
            let sin = libc::sockaddr_in {
                sin_family: libc::AF_INET as libc::sa_family_t,
                sin_port: v.port().to_be(),
                sin_addr: libc::in_addr { s_addr: u32::from(*v.ip()).to_be() },
                sin_zero: [0; 8],
            };
            // SAFETY: sockaddr_in fits in sockaddr_storage.
            unsafe { std::ptr::write((&mut ss as *mut libc::sockaddr_storage).cast(), sin) };
            std::mem::size_of::<libc::sockaddr_in>()
        }
        SocketAddr::V6(v) => {
            let sin6 = libc::sockaddr_in6 {
                sin6_family: libc::AF_INET6 as libc::sa_family_t,
                sin6_port: v.port().to_be(),
                sin6_flowinfo: 0,
                sin6_addr: libc::in6_addr { s6_addr: v.ip().octets() },
                sin6_scope_id: v.scope_id(),
            };
            // SAFETY: sockaddr_in6 fits in sockaddr_storage.
            unsafe { std::ptr::write((&mut ss as *mut libc::sockaddr_storage).cast(), sin6) };
            std::mem::size_of::<libc::sockaddr_in6>()
        }
    };
    (ss, len as c_int)
}

fn peer_of(ss: &libc::sockaddr_storage) -> Option<String> {
    match ss.ss_family as c_int {
        libc::AF_INET => {
            // SAFETY: the family says it is a sockaddr_in.
            let sin: &libc::sockaddr_in = unsafe { &*(ss as *const libc::sockaddr_storage).cast() };
            Some(SocketAddrV4::new(Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)), u16::from_be(sin.sin_port)).to_string())
        }
        libc::AF_INET6 => {
            // SAFETY: the family says it is a sockaddr_in6.
            let sin6: &libc::sockaddr_in6 = unsafe { &*(ss as *const libc::sockaddr_storage).cast() };
            Some(SocketAddr::new(IpAddr::from(sin6.sin6_addr.s6_addr), u16::from_be(sin6.sin6_port)).to_string())
        }
        _ => None,
    }
}

/// Une socket aux réglages de l'entrée.
fn socket(lib: &Lib, p: &Params) -> Result<Sock, String> {
    // SAFETY: creates a socket owned by the caller (closed by it).
    let s = unsafe { (lib.create)() };
    if s < 0 {
        return Err(error_text(lib));
    }
    set_int(lib, s, SRTO_RCVSYN, 1);
    set_int(lib, s, SRTO_RCVTIMEO, 500);
    if let Some(l) = p.latency_ms {
        set_int(lib, s, SRTO_LATENCY, l as c_int);
    }
    if !p.passphrase.is_empty() {
        // Refusée (10 à 79 caractères) : jamais ouvert sans le chiffrement demandé.
        if let Err(e) = set_str(lib, s, SRTO_PASSPHRASE, &p.passphrase) {
            close(lib, s);
            return Err(format!("the SRT passphrase is refused: {e}"));
        }
        if p.key_len > 0 {
            set_int(lib, s, SRTO_PBKEYLEN, c_int::from(p.key_len));
        }
    }
    if !p.stream_id.is_empty() && p.mode != Mode::Listener {
        let _ = set_str(lib, s, SRTO_STREAMID, &p.stream_id);
    }
    if p.mode == Mode::Rendezvous {
        set_int(lib, s, SRTO_RENDEZVOUS, 1);
    }
    Ok(s)
}

fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host, port).to_socket_addrs().map_err(|e| format!("cannot resolve {host}: {e}"))?.next().ok_or_else(|| format!("cannot resolve {host}"))
}

fn close(lib: &Lib, s: Sock) {
    // SAFETY: closes a socket this module created.
    unsafe { (lib.close)(s) };
}

/// La connexion ouverte (appelant, rendez-vous), ou le premier appelant accepté (écoute).
fn open(lib: &Lib, p: &Params, stop: &AtomicBool, stats: &Mutex<Stats>) -> Result<Sock, String> {
    let any = |port| match p.local {
        Some(ip) => SocketAddr::new(ip, port),
        None => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port),
    };
    let s = socket(lib, p)?;
    let fail = |e: String| {
        close(lib, s);
        Err(e)
    };
    match p.mode {
        Mode::Caller | Mode::Rendezvous => {
            let to = match resolve(&p.host, p.port) {
                Ok(a) => a,
                Err(e) => return fail(e),
            };
            let from = if p.mode == Mode::Rendezvous { Some(any(p.port)) } else { p.local.map(|ip| SocketAddr::new(ip, 0)) };
            if let Some(a) = from {
                let (ss, len) = sockaddr(a);
                // SAFETY: a valid sockaddr of `len` bytes.
                if unsafe { (lib.bind)(s, (&ss as *const libc::sockaddr_storage).cast(), len) } < 0 {
                    return fail(error_text(lib));
                }
            }
            stats.lock().unwrap_or_else(|e| e.into_inner()).state = "connecting";
            let (ss, len) = sockaddr(to);
            // SAFETY: a valid sockaddr of `len` bytes; blocks until connected or refused.
            if unsafe { (lib.connect)(s, (&ss as *const libc::sockaddr_storage).cast(), len) } < 0 {
                // SAFETY: reads the rejection of this socket.
                let why = unsafe { (lib.rejectreason)(s) };
                let text = if why > 1 {
                    // SAFETY: a static string from libsrt.
                    unsafe { CStr::from_ptr((lib.rejectstr)(why)) }.to_string_lossy().into_owned()
                } else {
                    error_text(lib)
                };
                return fail(text);
            }
            stats.lock().unwrap_or_else(|e| e.into_inner()).peer = Some(to.to_string());
            Ok(s)
        }
        Mode::Listener => {
            let host = if p.host.is_empty() { None } else { p.host.parse::<IpAddr>().ok() };
            let at = host.map_or_else(|| any(p.port), |ip| SocketAddr::new(ip, p.port));
            let (ss, len) = sockaddr(at);
            // SAFETY: a valid sockaddr of `len` bytes.
            if unsafe { (lib.bind)(s, (&ss as *const libc::sockaddr_storage).cast(), len) } < 0 {
                return fail(format!("cannot listen on port {}: {}", p.port, error_text(lib)));
            }
            // SAFETY: plain calls on our own socket.
            if unsafe { (lib.listen)(s, 1) } < 0 {
                return fail(format!("cannot listen on port {}: {}", p.port, error_text(lib)));
            }
            // L'attente d'un appelant, sans bloquer : l'arrêt de l'entrée reste entendu.
            set_int(lib, s, SRTO_RCVSYN, 0);
            {
                let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
                st.state = "listening";
                st.error = None;
            }
            loop {
                if stop.load(Ordering::Relaxed) {
                    close(lib, s);
                    return Err("stopped".into());
                }
                // SAFETY: sockaddr_storage is plain old data.
                let mut peer: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
                let mut plen = std::mem::size_of::<libc::sockaddr_storage>() as c_int;
                // SAFETY: the buffer and its length are valid for the call.
                let c = unsafe { (lib.accept)(s, (&mut peer as *mut libc::sockaddr_storage).cast(), &mut plen) };
                if c >= 0 {
                    close(lib, s);
                    set_int(lib, c, SRTO_RCVSYN, 1);
                    set_int(lib, c, SRTO_RCVTIMEO, 500);
                    stats.lock().unwrap_or_else(|e| e.into_inner()).peer = peer_of(&peer);
                    return Ok(c);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// La réception d'une entrée : connexion (refaite quand elle tombe), paquets vers ffmpeg et vers
/// le flux d'origine, mesures chaque seconde.
fn run(lib: &'static Lib, p: &Params, port: u16, stop: &AtomicBool, stats: &Mutex<Stats>, name: &str, key: &str) {
    let Ok(out) = UdpSocket::bind("127.0.0.1:0") else { return };
    let to_ffmpeg = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    let mut buf = vec![0u8; 1500];
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) {
        let s = match open(lib, p, stop, stats) {
            Ok(s) => s,
            Err(e) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                {
                    let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
                    if st.error.as_deref() != Some(e.as_str()) {
                        tracing::info!("entrée réseau {name} : SRT : {e}");
                    }
                    st.error = Some(e);
                    st.state = "connecting";
                }
                failures += 1;
                // 1 s, puis jusqu'à 5 s entre deux essais.
                let wait = Duration::from_secs(u64::from(failures.min(5)));
                let t = Instant::now();
                while t.elapsed() < wait && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                continue;
            }
        };
        failures = 0;
        {
            let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
            st.state = "connected";
            st.error = None;
            st.connections += 1;
            st.connected_since = Some(now_ms());
            st.stream_id = get_str(lib, s, SRTO_STREAMID);
            st.peer_version = get_int(lib, s, SRTO_PEERVERSION).filter(|v| *v > 0).map(|v| format!("{}.{}.{}", v >> 16, (v >> 8) & 0xFF, v & 0xFF));
            tracing::info!("entrée réseau {name} : SRT connecté ({})", st.peer.clone().unwrap_or_default());
        }
        // La première lecture compte depuis la connexion, les suivantes depuis la précédente.
        let mut perf = PerfMon([0; 2048]);
        let mut undecrypted = 0i64;
        let mut measured = Instant::now();
        let mut tap: Option<SocketAddrV4> = None;
        let mut tap_checked = Instant::now() - Duration::from_secs(1);
        while !stop.load(Ordering::Relaxed) {
            // SAFETY: the buffer and its length are valid for the call.
            let n = unsafe { (lib.recvmsg)(s, buf.as_mut_ptr().cast(), buf.len() as c_int) };
            if n > 0 {
                let packet = &buf[..n as usize];
                let _ = out.send_to(packet, to_ffmpeg);
                if let Some(t) = tap {
                    let _ = out.send_to(packet, t);
                }
            } else {
                // SAFETY: state of our own socket.
                let state = unsafe { (lib.state)(s) };
                if state != SRTS_CONNECTED {
                    let e = error_text(lib);
                    tracing::info!("entrée réseau {name} : connexion SRT perdue ({e})");
                    stats.lock().unwrap_or_else(|e| e.into_inner()).error = Some(format!("connection lost ({e})"));
                    break;
                }
            }
            if tap_checked.elapsed() >= Duration::from_millis(500) {
                tap_checked = Instant::now();
                tap = super::tap::pushed(key).map(|port| SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
            }
            if measured.elapsed() >= Duration::from_secs(1) {
                measured = Instant::now();
                // SAFETY: the buffer is larger than CBytePerfMon of any libsrt version, aligned to 8.
                if unsafe { (lib.bistats)(s, perf.0.as_mut_ptr().cast(), 1, 1) } == 0 {
                    let km = get_int(lib, s, SRTO_RCVKMSTATE);
                    let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
                    st.add(&perf, &mut undecrypted);
                    st.encryption = km.map(|k| match k {
                        1 => "securing",
                        2 => "secured",
                        3 => "no passphrase",
                        4 => "bad passphrase",
                        _ => "none",
                    });
                }
            }
        }
        close(lib, s);
        let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
        st.state = "connecting";
        st.connected_since = None;
        st.peer = None;
        st.stream_id = None;
        st.peer_version = None;
        st.encryption = None;
        st.rtt_ms = 0.0;
        st.rate_mbps = 0.0;
        st.buffer_ms = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(url: &str) -> InputCfg {
        InputCfg { id: "t".into(), url: url.into(), ..Default::default() }
    }

    #[test]
    fn the_settings_come_from_the_input_then_the_address() {
        let mut c = input("srt://10.0.0.1:9000");
        c.opts.srt_latency_ms = 200;
        c.opts.srt_passphrase = "0123456789".into();
        let p = params_of(&c).unwrap();
        assert_eq!((p.mode, p.host.as_str(), p.port, p.latency_ms), (Mode::Caller, "10.0.0.1", 9000, Some(200)));
        assert_eq!(p.passphrase, "0123456789");
        // Sans hôte : on attend l'appelant.
        assert_eq!(params_of(&input("srt://:9000")).unwrap().mode, Mode::Listener);
        assert_eq!(params_of(&input("srt://@:9000")).unwrap().mode, Mode::Listener);
        // L'adresse à la façon de ffmpeg : latence en µs, streamid encodé.
        let p = params_of(&input("srt://cdn.example.com:7001?mode=caller&latency=500000&streamid=%23!%3A%3Ar%3Dlive%2Cm%3Drequest")).unwrap();
        assert_eq!((p.host.as_str(), p.latency_ms, p.stream_id.as_str()), ("cdn.example.com", Some(500), "#!::r=live,m=request"));
        let p = params_of(&input("srt://[::1]:9000?mode=listener")).unwrap();
        assert_eq!((p.host.as_str(), p.mode), ("::1", Mode::Listener));
        assert!(params_of(&input("srt://10.0.0.1")).is_none());
        assert!(params_of(&input("udp://239.1.1.1:5000")).is_none());
    }

    #[test]
    fn a_second_adds_to_the_totals() {
        let mut m = PerfMon([0; 2048]);
        let put32 = |m: &mut PerfMon, at: usize, v: i32| m.0[at..at + 4].copy_from_slice(&v.to_ne_bytes());
        let put64 = |m: &mut PerfMon, at: usize, v: i64| m.0[at..at + 8].copy_from_slice(&v.to_ne_bytes());
        let putf = |m: &mut PerfMon, at: usize, v: f64| m.0[at..at + 8].copy_from_slice(&v.to_ne_bytes());
        put64(&mut m, at::PKT_RECV, 1000);
        put32(&mut m, at::PKT_RCV_LOSS, 7);
        put32(&mut m, at::PKT_RCV_RETRANS, 6);
        put32(&mut m, at::PKT_RCV_DROP, 1);
        putf(&mut m, at::MS_RTT, 12.5);
        putf(&mut m, at::MBPS_RECV_RATE, 8.2);
        put32(&mut m, at::MS_RCV_TSBPD_DELAY, 120);
        put32(&mut m, at::PKT_RCV_UNDECRYPT_TOTAL, 3);
        let mut s = Stats::new(Mode::Caller);
        let mut u = 0;
        s.add(&m, &mut u);
        s.add(&m, &mut u);
        assert_eq!((s.received, s.lost, s.retransmitted, s.dropped, s.undecrypted), (2000, 14, 12, 2, 3));
        assert_eq!((s.rtt_ms, s.latency_ms, s.history.len()), (12.5, 120, 2));
        assert_eq!(s.history[1].lost, 7);
    }

    /// Un vrai lien SRT en local (quand libsrt est là) : un appelant envoie, l'entrée écoute et
    /// passe les paquets à « ffmpeg », et mesure le lien.
    #[test]
    fn a_caller_reaches_ffmpeg_through_the_core() {
        let Some(l) = lib() else { return };
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut c = input(&format!("srt://:{port}"));
        c.id = "srt-test".into();
        let p = params_of(&c).unwrap();
        keep(vec![("srt-test".into(), p, "test".into(), "stream-in/srt-test".into())]);
        let ffmpeg = UdpSocket::bind(local_url("srt-test").unwrap().trim_start_matches("udp://")).unwrap();
        ffmpeg.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let caller = Params {
            mode: Mode::Caller,
            host: "127.0.0.1".into(),
            port,
            latency_ms: None,
            passphrase: String::new(),
            key_len: 0,
            stream_id: "cam1".into(),
            local: None,
        };
        let mine = Mutex::new(Stats::new(Mode::Caller));
        let stop = AtomicBool::new(false);
        let mut s = None;
        for _ in 0..20 {
            if let Ok(x) = open(l, &caller, &stop, &mine) {
                s = Some(x);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let s = s.expect("connected");
        // SAFETY: srt_send(SRTSOCKET, const char*, int) of srt.h.
        let send: unsafe extern "C" fn(Sock, *const c_char, c_int) -> c_int = unsafe { *l._lib.get(b"srt_send\0").unwrap() };
        let packet = [0x47u8; 1316];
        let mut got = vec![0u8; 2048];
        let mut ok = false;
        for _ in 0..30 {
            // SAFETY: a valid buffer and its length.
            unsafe { send(s, packet.as_ptr().cast(), packet.len() as c_int) };
            if let Ok(n) = ffmpeg.recv(&mut got) {
                ok = n == 1316 && got[0] == 0x47;
                if ok {
                    break;
                }
            }
        }
        // Une seconde de flux, pour une mesure.
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(1300) {
            // SAFETY: a valid buffer and its length.
            unsafe { send(s, packet.as_ptr().cast(), packet.len() as c_int) };
            std::thread::sleep(Duration::from_millis(10));
        }
        let st = stats("srt-test").unwrap();
        close(l, s);
        keep(vec![]);
        assert!(ok, "the packets reach ffmpeg");
        assert_eq!((st.state, st.connections, st.stream_id.as_deref()), ("connected", 1, Some("cam1")));
        assert!(st.received > 0 && st.latency_ms > 0, "{st:?}");
    }
}
