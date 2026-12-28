//! Les flux UDP : chacun a un numéro, et ses paquets passent en datagrammes QUIC.
//!
//! Un paquet trop grand pour un datagramme (le SRT en a de 1332 octets) part en deux morceaux,
//! recollés à l'arrivée ; un morceau perdu est un paquet perdu.
use bytes::{BufMut, Bytes, BytesMut};
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    sync::{
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::net::UdpSocket;

/// Sans un paquet dans un sens ni dans l'autre, un flux est fini.
pub const IDLE: Duration = Duration::from_secs(45);
/// Ce qu'on garde d'un flux que l'autre côté n'a pas encore branché.
const WAITING: usize = 64;
const HEAD: usize = 7;

/// Un flux : où partent les paquets qui arrivent de l'autre côté de la liaison.
pub struct Flow {
    pub id: u32,
    sock: Arc<UdpSocket>,
    to: SocketAddr,
    born: Instant,
    last: AtomicU64,
    pub ready: AtomicBool,
    waiting: Mutex<VecDeque<Bytes>>,
    seq: AtomicU16,
    halves: Mutex<VecDeque<(u16, u8, Bytes)>>,
    /// Octets partis par la liaison, et arrivés par elle.
    pub sent: AtomicU64,
    pub got: AtomicU64,
}

impl Flow {
    pub fn new(id: u32, sock: Arc<UdpSocket>, to: SocketAddr, ready: bool) -> Arc<Flow> {
        Arc::new(Flow {
            id,
            sock,
            to,
            born: Instant::now(),
            last: AtomicU64::new(0),
            ready: AtomicBool::new(ready),
            waiting: Mutex::default(),
            seq: AtomicU16::new(0),
            halves: Mutex::default(),
            sent: AtomicU64::new(0),
            got: AtomicU64::new(0),
        })
    }

    fn touch(&self) {
        self.last.store(self.born.elapsed().as_millis() as u64, Relaxed);
    }

    pub fn idle(&self) -> bool {
        self.born.elapsed().saturating_sub(Duration::from_millis(self.last.load(Relaxed))) > IDLE
    }

    /// Un paquet à envoyer par la liaison (gardé un instant si l'autre côté n'est pas prêt).
    pub fn send(&self, c: &quinn::Connection, b: &[u8]) {
        self.touch();
        self.sent.fetch_add(b.len() as u64, Relaxed);
        if !self.ready.load(Relaxed) {
            let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
            // L'autre côté a pu se brancher entre-temps.
            if !self.ready.load(Relaxed) {
                if w.len() < WAITING {
                    w.push_back(Bytes::copy_from_slice(b));
                }
                return;
            }
        }
        self.push(c, b);
    }

    /// L'autre côté est branché : ce qui attendait part.
    pub fn go(&self, c: &quinn::Connection) {
        let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        for b in w.drain(..) {
            self.push(c, &b);
        }
        self.ready.store(true, Relaxed);
    }

    fn push(&self, c: &quinn::Connection, b: &[u8]) {
        let max = c.max_datagram_size().unwrap_or(0);
        let whole = b.len() + HEAD <= max;
        let n = if whole { 0 } else { self.seq.fetch_add(1, Relaxed) };
        let one = |part: u8, b: &[u8]| {
            let mut d = BytesMut::with_capacity(b.len() + HEAD);
            d.put_u32(self.id);
            d.put_u8(part);
            d.put_u16(n);
            d.put_slice(b);
            let _ = c.send_datagram(d.freeze());
        };
        if whole {
            one(0, b);
        } else {
            let (x, y) = b.split_at(b.len() / 2);
            one(1, x);
            one(2, y);
        }
    }

    /// Un datagramme arrivé pour ce flux : le paquet entier part vers sa destination.
    async fn deliver(&self, part: u8, n: u16, b: Bytes) {
        self.touch();
        let whole = if part == 0 {
            b
        } else {
            let mut h = self.halves.lock().unwrap_or_else(|e| e.into_inner());
            let Some(i) = h.iter().position(|(m, p, _)| *m == n && *p != part) else {
                h.push_back((n, part, b));
                if h.len() > 32 {
                    h.pop_front();
                }
                return;
            };
            let (_, _, other) = h.remove(i).expect("found");
            let (x, y) = if part == 1 { (b, other) } else { (other, b) };
            [x, y].concat().into()
        };
        self.got.fetch_add(whole.len() as u64, Relaxed);
        let _ = self.sock.send_to(&whole, self.to).await;
    }
}

/// Les flux d'une liaison.
#[derive(Default)]
pub struct Flows(Mutex<HashMap<u32, Arc<Flow>>>);

impl Flows {
    fn all(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Arc<Flow>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn add(&self, f: Arc<Flow>) {
        f.touch();
        self.all().insert(f.id, f);
    }
    pub fn get(&self, id: u32) -> Option<Arc<Flow>> {
        self.all().get(&id).cloned()
    }
    pub fn remove(&self, id: u32) -> Option<Arc<Flow>> {
        self.all().remove(&id)
    }
    /// Le port se ferme : ses flux aussi (ils le tiendraient ouvert).
    pub fn close(&self, sock: &Arc<UdpSocket>) {
        self.all().retain(|_, f| !Arc::ptr_eq(&f.sock, sock));
    }
    /// Les flux finis, retirés.
    pub fn sweep(&self) -> Vec<u32> {
        let mut m = self.all();
        let ids: Vec<u32> = m.values().filter(|f| f.idle()).map(|f| f.id).collect();
        for i in &ids {
            m.remove(i);
        }
        ids
    }
    pub fn len(&self) -> usize {
        self.all().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Un datagramme de la liaison.
    pub async fn deliver(&self, mut d: Bytes) {
        if d.len() < HEAD {
            return;
        }
        let h = d.split_to(HEAD);
        let id = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
        if let Some(f) = self.get(id) {
            f.deliver(h[4], u16::from_be_bytes([h[5], h[6]]), d).await;
        }
    }
}

/// Écoute un port : chaque adresse qui y parle est un flux. `admit` donne le numéro d'un nouveau
/// flux (et l'annonce à l'autre côté), ou refuse.
pub async fn listen(sock: Arc<UdpSocket>, c: quinn::Connection, flows: Arc<Flows>, admit: impl Fn(SocketAddr) -> Option<u32>) {
    let mut from: HashMap<SocketAddr, Arc<Flow>> = HashMap::new();
    let mut b = vec![0; 65536];
    loop {
        // Une erreur ICMP d'un paquet d'avant : on continue.
        let Ok((n, a)) = sock.recv_from(&mut b).await else { continue };
        let known = from.get(&a).filter(|f| flows.get(f.id).is_some_and(|g| Arc::ptr_eq(&g, f))).cloned();
        let f = match known {
            Some(f) => f,
            None => {
                from.retain(|_, f| flows.get(f.id).is_some());
                let Some(id) = admit(a) else { continue };
                let f = Flow::new(id, sock.clone(), a, false);
                flows.add(f.clone());
                from.insert(a, f.clone());
                f
            }
        };
        f.send(&c, &b[..n]);
    }
}

/// Lit le socket d'un flux (à lui seul), jusqu'à ce que le flux soit fini.
pub async fn back(f: Arc<Flow>, c: quinn::Connection, flows: Arc<Flows>) {
    let mut b = vec![0; 65536];
    while flows.get(f.id).is_some_and(|g| Arc::ptr_eq(&g, &f)) {
        match tokio::time::timeout(Duration::from_secs(2), f.sock.recv_from(&mut b)).await {
            Ok(Ok((n, a))) if a == f.to => f.send(&c, &b[..n]),
            Ok(Err(_)) => tokio::time::sleep(Duration::from_millis(20)).await,
            _ => {}
        }
    }
}

/// Un port UDP avec de grands tampons (une image de vidéo arrive d'un coup).
pub fn bind(at: SocketAddr) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::for_address(at), Type::DGRAM, Some(Protocol::UDP))?;
    if at.is_ipv6() {
        let _ = s.set_only_v6(false);
    }
    // Le plus grand que le système accepte : Linux rogne, macOS refuse ce qui dépasse.
    for mb in [8, 6, 4, 2] {
        if s.set_recv_buffer_size(mb << 20).is_ok() {
            break;
        }
    }
    for mb in [8, 6, 4, 2] {
        if s.set_send_buffer_size(mb << 20).is_ok() {
            break;
        }
    }
    s.set_nonblocking(true)?;
    s.bind(&at.into())?;
    UdpSocket::from_std(s.into())
}
