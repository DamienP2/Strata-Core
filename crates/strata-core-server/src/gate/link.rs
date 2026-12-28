//! Une liaison avec un Gate : ouverte par le Core, tenue, rouverte quand elle tombe.
use super::{lock, unix, want, AppSide, GateCfg, Seen};
use crate::state::Shared;
use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode},
    response::IntoResponse,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use strata_gate_link::{flows, flows::Flows, read, tls, write, Open, Opened, State, ToCore, ToGate, Want, PORT, VERSION};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::mpsc,
};

/// Ce qui passe : un flux UDP ou une connexion.
struct Use {
    /// `in:<entrée>`.
    line: String,
    since: u64,
    born: Instant,
    /// Son flux UDP (sinon une connexion, comptée ici).
    flow: Option<u32>,
    count: Arc<AtomicU64>,
    last: u64,
    kbps: f32,
}

/// Une ligne de « En cours ».
pub struct Line {
    pub line: String,
    pub since: u64,
    pub kbps: f32,
}

pub struct Link {
    conn: quinn::Connection,
    tx: mpsc::UnboundedSender<ToGate>,
    flows: Arc<Flows>,
    state: Mutex<State>,
    pub version: String,
    /// Son système (« linux-x86_64 ») ; vide : un Gate d'avant, sous Linux.
    pub system: String,
    uses: Mutex<HashMap<u64, Use>>,
    next_use: AtomicU64,
    /// Les flux ouverts par le Core ont un numéro impair.
    next_flow: AtomicU32,
    /// Le débit de la liaison (kb/s) : reçu, envoyé.
    rate: Mutex<(f32, f32)>,
}

impl Link {
    pub fn close(&self) {
        self.conn.close(0u32.into(), b"");
    }
    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }
    pub fn rate(&self) -> (f32, f32) {
        *lock(&self.rate)
    }
    pub fn rtt_ms(&self) -> f32 {
        self.conn.rtt().as_secs_f32() * 1000.0
    }
    pub fn port_error(&self, id: &str) -> Option<String> {
        lock(&self.state).ports.iter().find(|p| p.id == id).and_then(|p| p.error.clone())
    }
    /// Oublié par Gate : il faudra un nouveau code.
    pub async fn forget(&self) {
        let _ = self.tx.send(ToGate::Forget);
        let _ = tokio::time::timeout(Duration::from_secs(3), self.conn.closed()).await;
    }
    pub fn lines(&self) -> Vec<Line> {
        lock(&self.uses).values().map(|u| Line { line: u.line.clone(), since: u.since, kbps: u.kbps }).collect()
    }

    fn enter(&self, line: &str, flow: Option<u32>) -> (u64, Arc<AtomicU64>) {
        let n = self.next_use.fetch_add(1, Relaxed);
        let count = Arc::new(AtomicU64::new(0));
        lock(&self.uses).insert(n, Use { line: line.into(), since: unix(), born: Instant::now(), flow, count: count.clone(), last: 0, kbps: 0.0 });
        (n, count)
    }

    /// Un flux UDP que le Core va chercher dehors : son numéro.
    pub fn dial(&self, line: &str, host: &str, port: u16) -> u32 {
        let flow = self.next_flow.fetch_add(2, Relaxed);
        self.enter(line, Some(flow));
        let _ = self.tx.send(ToGate::Dial { flow, host: host.into(), port });
        flow
    }
    pub fn flows(&self) -> (quinn::Connection, Arc<Flows>) {
        (self.conn.clone(), self.flows.clone())
    }
    pub fn same(&self, o: &Link) -> bool {
        self.conn.stable_id() == o.conn.stable_id()
    }

    /// Une connexion TCP que le Core va chercher dehors.
    pub async fn connect(&self, host: &str, port: u16) -> Result<(quinn::SendStream, quinn::RecvStream), String> {
        let lost = |_| "Gate: the link was lost".to_string();
        let (mut w, mut r) = self.conn.open_bi().await.map_err(|_| "Gate: the link was lost".to_string())?;
        write(&mut w, &Open::Connect { host: host.into(), port }).await.map_err(lost)?;
        let a: Opened = tokio::time::timeout(Duration::from_secs(20), read(&mut r)).await.map_err(|_| "Gate: no answer".to_string())?.map_err(lost)?;
        match a.error {
            Some(e) => Err(e),
            None => Ok((w, r)),
        }
    }

    /// Porte une connexion locale et un flux de la liaison l'un vers l'autre, comptés à cette ligne.
    pub async fn carry(&self, line: &str, mut near: impl AsyncRead + AsyncWrite + Unpin, w: quinn::SendStream, r: quinn::RecvStream) {
        let (n, count) = self.enter(line, None);
        let mut far = tokio::io::join(Counted(r, count.clone()), Counted(w, count));
        let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
        lock(&self.uses).remove(&n);
    }

    /// Une version neuve de Gate.
    pub async fn program(&self, version: &str, bytes: &[u8], sha256: &str) -> Result<(), String> {
        let e = |e: std::io::Error| e.to_string();
        let (mut w, mut r) = self.conn.open_bi().await.map_err(|e| e.to_string())?;
        write(&mut w, &Open::Program { version: version.into(), size: bytes.len() as u64, sha256: sha256.into() }).await.map_err(e)?;
        w.write_all(bytes).await.map_err(|e| e.to_string())?;
        let _ = w.finish();
        let a: Opened = tokio::time::timeout(Duration::from_secs(60), read(&mut r)).await.map_err(|_| "Gate does not answer")?.map_err(e)?;
        a.error.map_or(Ok(()), Err)
    }

    /// Une seconde de plus : les débits, ce qui est fini.
    fn tick(&self, was: &mut (u64, u64, Instant), alive: impl Fn(&str) -> bool) {
        let s = self.conn.stats();
        let t = was.2.elapsed().as_secs_f32().max(0.1);
        let kbps = |now: u64, before: u64| now.saturating_sub(before) as f32 * 8.0 / 1000.0 / t;
        *lock(&self.rate) = (kbps(s.udp_rx.bytes, was.0), kbps(s.udp_tx.bytes, was.1));
        *was = (s.udp_rx.bytes, s.udp_tx.bytes, Instant::now());
        // Une entrée coupée : son flux finit tout de suite.
        let cut: Vec<u32> = lock(&self.uses).values().filter(|u| !alive(&u.line)).filter_map(|u| u.flow).collect();
        let cut: Vec<u32> = cut.into_iter().filter(|f| self.flows.remove(*f).is_some()).collect();
        for flow in self.flows.sweep().into_iter().chain(cut) {
            let _ = self.tx.send(ToGate::FlowEnd { flow });
        }
        lock(&self.uses).retain(|_, u| {
            let now = match u.flow {
                None => u.count.load(Relaxed),
                Some(id) => match self.flows.get(id) {
                    Some(f) => f.got.load(Relaxed) + f.sent.load(Relaxed),
                    // Tout juste demandé, ou fini.
                    None => return alive(&u.line) && u.born.elapsed() < Duration::from_secs(3),
                },
            };
            u.kbps = kbps(now, u.last);
            u.last = now;
            true
        });
    }
}

/// Compte ce qui passe.
struct Counted<T>(T, Arc<AtomicU64>);

impl<T: AsyncRead + Unpin> AsyncRead for Counted<T> {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, b: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let n = b.filled().len();
        let r = std::pin::Pin::new(&mut self.0).poll_read(cx, b);
        self.1.fetch_add((b.filled().len() - n) as u64, Relaxed);
        r
    }
}

impl AsyncWrite for Counted<quinn::SendStream> {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, b: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let r = AsyncWrite::poll_write(std::pin::Pin::new(&mut self.0), cx, b);
        if let std::task::Poll::Ready(Ok(n)) = &r {
            self.1.fetch_add(*n as u64, Relaxed);
        }
        r
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        AsyncWrite::poll_flush(std::pin::Pin::new(&mut self.0), cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut self.0), cx)
    }
}

async fn address(host: &str) -> Result<SocketAddr, String> {
    let host = host.trim();
    let (name, port) = match host.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') || h.starts_with('[') => (h.trim_matches(['[', ']']), p.parse().map_err(|_| "this address is not valid".to_string())?),
        _ => (host, PORT),
    };
    tokio::time::timeout(Duration::from_secs(8), tokio::net::lookup_host((name, port)))
        .await
        .ok()
        .and_then(|r| r.ok())
        .and_then(|mut l| l.next())
        .ok_or_else(|| format!("{name}: unknown address"))
}

type Joined = (quinn::Connection, quinn::SendStream, quinn::RecvStream, (String, String));

/// Ouvre la liaison ; avec un code, l'appairage. Rend l'empreinte de Gate avec elle.
async fn open(id: &tls::Identity, name: &str, host: &str, pin: Option<String>, code: Option<&str>) -> Result<(Joined, String), String> {
    let to = address(host).await?;
    let any: SocketAddr = if to.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    let sock = flows::bind(any).and_then(|s| s.into_std()).map_err(|e| e.to_string())?;
    let ep = quinn::Endpoint::new(quinn::EndpointConfig::default(), None, sock, Arc::new(quinn::TokioRuntime)).map_err(|e| e.to_string())?;
    let pinned = pin.is_some();
    let conn = tokio::time::timeout(Duration::from_secs(8), ep.connect_with(tls::client(id, pin)?, to, "gate").map_err(|e| e.to_string())?)
        .await
        .map_err(|_| format!("no answer from {to} (UDP)"))?
        .map_err(|e| match e {
            quinn::ConnectionError::TimedOut => format!("no answer from {to} (UDP)"),
            quinn::ConnectionError::TransportError(_) if pinned => "this is not the Gate that was paired: remove it, then add it again".into(),
            e => e.to_string(),
        })?;
    let talk = async {
        let lost = |e: std::io::Error| e.to_string();
        let (mut w, mut r) = conn.open_bi().await.map_err(|e| e.to_string())?;
        let proof = match code {
            Some(k) => Some(tls::hex(tls::proof(&conn, k, tls::Side::Core).ok_or("the code cannot be checked")?)),
            None => None,
        };
        write(&mut w, &ToGate::Hello { v: VERSION, name: name.into(), proof }).await.map_err(lost)?;
        match read::<ToCore>(&mut r).await.map_err(lost)? {
            ToCore::Welcome { version, system, proof, .. } => {
                if let Some(k) = code {
                    if !proof.is_some_and(|p| tls::proven(&conn, k, tls::Side::Gate, &p)) {
                        return Err("this server is not the one that gave the code".into());
                    }
                }
                Ok((w, r, (version, system)))
            }
            ToCore::Refused { why } => Err(match why.as_str() {
                "code" => "the code is wrong or expired: ask for another with `sudo strata-gate code`".to_string(),
                "unknown" => "this Gate no longer knows this Core: remove it, then add it again".into(),
                "version" => "this Gate speaks another version: update it".into(),
                _ => why,
            }),
            _ => Err("unexpected answer".into()),
        }
    };
    let (w, r, version) = tokio::time::timeout(Duration::from_secs(10), talk).await.map_err(|_| "Gate does not answer".to_string())??;
    let pin = tls::peer(&conn).ok_or("no certificate")?;
    Ok(((conn, w, r, version), pin))
}

/// L'appairage : l'empreinte à garder.
pub async fn pair(s: &Shared, host: &str, code: &str) -> Result<String, String> {
    let id = s.gates.identity()?;
    let name = s.config.load().name.clone();
    let (j, pin) = open(&id, &name, host, None, Some(code)).await?;
    j.0.close(0u32.into(), b"");
    Ok(pin)
}

/// Une tâche arrêtée avec la liaison.
struct Task(tokio::task::JoinHandle<()>);
impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Tient la liaison avec ce Gate jusqu'à l'arrêt de la tâche.
pub async fn keep(s: Shared, id: String, seen: Arc<Seen>) {
    let mut wait = 1;
    loop {
        let Some(g) = s.gates.get(&id) else { return };
        let r = match s.gates.identity() {
            Ok(me) => {
                let name = s.config.load().name.clone();
                open(&me, &name, &g.host, Some(g.pin.clone()), None).await
            }
            Err(e) => Err(e),
        };
        match r {
            Ok((j, _)) => {
                wait = 1;
                let (version, _) = &j.3;
                tracing::info!("Gate {} relié ({version})", g.name);
                *lock(&seen.error) = None;
                serve(&s, &id, j, &seen).await;
                *lock(&seen.link) = None;
                *lock(&seen.error) = Some("the link was lost".into());
                tracing::warn!("Gate {} : liaison perdue", g.name);
            }
            Err(e) => {
                if lock(&seen.error).as_ref() != Some(&e) {
                    tracing::warn!("Gate {} : {e}", g.name);
                }
                *lock(&seen.error) = Some(e);
            }
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
        wait = (wait * 2).min(10);
    }
}

async fn serve(s: &Shared, id: &str, (conn, mut w, mut r, (version, system)): Joined, seen: &Arc<Seen>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<ToGate>();
    let link = Arc::new(Link {
        conn: conn.clone(),
        tx,
        flows: Default::default(),
        state: Default::default(),
        version,
        system,
        uses: Default::default(),
        next_use: Default::default(),
        next_flow: AtomicU32::new(1),
        rate: Default::default(),
    });
    let _writer = Task(tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if write(&mut w, &m).await.is_err() {
                break;
            }
        }
    }));
    let _datagrams = Task(tokio::spawn({
        let (c, f) = (conn.clone(), link.flows.clone());
        async move {
            while let Ok(d) = c.read_datagram().await {
                f.deliver(d).await;
            }
        }
    }));
    let _streams = Task(tokio::spawn(streams(s.clone(), id.to_string(), link.clone())));
    let _ticks = Task(tokio::spawn({
        let (s, link, id) = (s.clone(), link.clone(), id.to_string());
        async move {
            let (mut said, mut was) = (None::<Want>, (0, 0, Instant::now()));
            loop {
                if let Some(g) = s.gates.get(&id) {
                    let now = want(&s, &g);
                    if said.as_ref() != Some(&now) {
                        let _ = link.tx.send(ToGate::Want(now.clone()));
                        said = Some(now);
                    }
                }
                link.tick(&mut was, |line| line.strip_prefix("in:").is_none_or(|i| lock(&s.gates.ends).contains_key(i)));
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }));
    *lock(&seen.link) = Some(link.clone());
    while let Ok(m) = read::<ToCore>(&mut r).await {
        match m {
            ToCore::State(st) => *lock(&link.state) = st,
            ToCore::Flow { flow, id: port, .. } => match arrive(s, id, &port) {
                Some(to) => {
                    if let Err(e) = plug(&link, flow, to, &port) {
                        tracing::warn!("Gate : {e}");
                        let _ = link.tx.send(ToGate::FlowEnd { flow });
                    }
                }
                None => {
                    let _ = link.tx.send(ToGate::FlowEnd { flow });
                }
            },
            ToCore::FlowOk { flow } => {
                if let Some(f) = link.flows.get(flow) {
                    f.go(&conn);
                }
            }
            ToCore::FlowEnd { flow, why } => {
                let line = lock(&link.uses).values().find(|u| u.flow == Some(flow)).map(|u| u.line.clone());
                if why != "idle" {
                    if let Some(e) = line.as_deref().and_then(|l| l.strip_prefix("in:")).and_then(|i| lock(&s.gates.ends).get(i).cloned()) {
                        *lock(&e.error) = Some(why);
                    }
                }
                link.flows.remove(flow);
            }
            ToCore::Welcome { .. } | ToCore::Refused { .. } => break,
        }
    }
    conn.close(0u32.into(), b"");
}

/// L'appli est autorisée sur ce Gate.
fn allowed(s: &Shared, gate: &str, app: &str) -> Option<AppSide> {
    s.gates.get(gate).filter(|g| g.apps.contains(app) && !g.paused)?;
    lock(&s.gates.apps).get(app).cloned()
}

/// Où va ce qui arrive sur ce port de Gate ; rien : on n'en veut pas.
fn arrive(s: &Shared, gate: &str, port: &str) -> Option<SocketAddr> {
    if let Some(app) = port.strip_prefix("app:") {
        return allowed(s, gate, app)?.udp;
    }
    let input = port.strip_prefix("in:")?;
    let g: GateCfg = s.gates.get(gate).filter(|g| g.sources && !g.paused)?;
    let end = lock(&s.gates.ends).get(input).cloned()?;
    (g.spare || end.gate == gate).then_some(([127, 0, 0, 1], end.port).into())
}

fn plug(link: &Arc<Link>, flow: u32, to: SocketAddr, port: &str) -> std::io::Result<()> {
    let sock = Arc::new(flows::bind(SocketAddr::new(to.ip(), 0))?);
    let f = flows::Flow::new(flow, sock, to, true);
    link.flows.add(f.clone());
    if port.starts_with("in:") {
        link.enter(port, Some(flow));
    }
    tokio::spawn(flows::back(f, link.conn.clone(), link.flows.clone()));
    let _ = link.tx.send(ToGate::FlowOk { flow });
    Ok(())
}

/// Les connexions qui arrivent d'Internet.
async fn streams(s: Shared, gate: String, link: Arc<Link>) {
    while let Ok((w, mut r)) = link.conn.accept_bi().await {
        let (s, gate, link) = (s.clone(), gate.clone(), link.clone());
        tokio::spawn(async move {
            let Ok(Ok(o)) = tokio::time::timeout(Duration::from_secs(10), read::<Open>(&mut r)).await else { return };
            match o {
                Open::Web { id, from, turn } => {
                    let Some(side) = allowed(&s, &gate, &id) else { return };
                    let from = from.parse().unwrap_or_else(|_| ([0, 0, 0, 0], 0).into());
                    if turn {
                        let Some(to) = side.tcp else { return };
                        if let Ok(mut near) = TcpStream::connect(to).await {
                            let _ = near.set_nodelay(true);
                            let _ = tokio::io::copy_bidirectional(&mut near, &mut tokio::io::join(r, w)).await;
                        }
                    } else {
                        web(s, id, from, w, r).await;
                    }
                }
                Open::Tcp { id, .. } if id == "rtmp" => super::rtmp::receive(&s, &gate, &link, w, r).await,
                _ => {}
            }
        });
    }
}

/// Une page d'une appli, demandée depuis Internet.
async fn web(s: Shared, app: String, from: SocketAddr, w: quinn::SendStream, r: quinn::RecvStream) {
    let svc = hyper::service::service_fn(move |mut req: Request<hyper::body::Incoming>| {
        let (s, app) = (s.clone(), app.clone());
        req.extensions_mut().insert(ConnectInfo(from));
        async move {
            let r = tokio::spawn(async move { crate::relay::from_gate(&s, &app, req.map(Body::new)).await }).await;
            Ok::<_, std::convert::Infallible>(r.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
        }
    });
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(15))
        .serve_connection(TokioIo::new(tokio::io::join(r, w)), svc)
        .with_upgrades()
        .await;
}

/// Lit exactement `n` octets, 10 s au plus.
pub(super) async fn take(r: &mut (impl AsyncRead + Unpin), n: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; n];
    tokio::time::timeout(Duration::from_secs(10), r.read_exact(&mut b)).await.ok()?.ok()?;
    Some(b)
}

pub(super) async fn send(w: &mut (impl AsyncWrite + Unpin), b: &[u8]) -> Option<()> {
    w.write_all(b).await.ok()?;
    w.flush().await.ok()
}
