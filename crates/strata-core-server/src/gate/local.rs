//! Les entrées par Gate, rendues en local : l'entrée reçue attend sur un port de 127.0.0.1 où la
//! liaison porte ce qui arrive ; l'entrée cherchée s'adresse à un port de 127.0.0.1 que la liaison
//! porte jusqu'au partenaire. Le reste du Core n'y voit qu'une adresse locale.
use super::{link::Link, lock, rtmp, PORTS, RTMP};
use crate::{
    state::{AppState, Shared},
    streams::{scheme, InputCfg},
};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use strata_gate_link::flows;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    task::AbortHandle,
};

/// Le chemin d'une entrée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Reçue sur ce port UDP de Gate (SRT, RIST).
    Received(u16),
    /// Poussée en RTMP, avec cette clé.
    Pushed(String),
    /// Cherchée en UDP (SRT, RIST).
    Dialed(String, u16),
    /// Cherchée en TCP (RTMP, RTSP).
    Connected(String, u16),
    /// Une adresse web : ffmpeg passe par un relais local.
    Web,
}

/// L'adresse découpée : ce qui précède l'hôte (`user:mdp@`), l'hôte, le port, le reste.
struct Url<'a> {
    user: &'a str,
    host: &'a str,
    port: Option<u16>,
    rest: &'a str,
}

fn split(url: &str) -> Option<Url<'_>> {
    let after = url.trim().split_once("://")?.1;
    let end = after.find(['/', '?']).unwrap_or(after.len());
    let (auth, rest) = after.split_at(end);
    let (user, hp) = auth.rfind('@').map_or(("", auth), |i| auth.split_at(i + 1));
    let (host, port) = if let Some(h) = hp.strip_prefix('[') {
        let (h, p) = h.split_once(']')?;
        (h, p.strip_prefix(':'))
    } else {
        hp.rsplit_once(':').map_or((hp, None), |(h, p)| (h, Some(p)))
    };
    let port = match port {
        Some(p) => Some(p.parse().ok().filter(|p| *p != 0)?),
        None => None,
    };
    Some(Url { user, host, port, rest })
}

/// Le chemin de cette entrée, ou pourquoi elle ne peut pas passer par Gate.
pub fn way(i: &InputCfg) -> Result<Way, String> {
    let bad = |e: &str| Err(format!("{}: {e}", i.name));
    let Some(u) = split(&i.url) else { return bad("this address is not valid") };
    let here = matches!(u.host, "" | "0.0.0.0" | "::");
    let far = |port: Option<u16>| port.map(|p| (u.host.to_string(), p));
    match scheme(&i.url).unwrap_or("") {
        "srt" => match (i.opts.srt_mode.as_str(), u.port) {
            ("rendezvous", _) => bad("SRT rendezvous does not go through Gate"),
            (_, None) => bad("the port is missing"),
            (m, Some(p)) if m == "listener" || (m.is_empty() && here) => {
                if !PORTS.contains(&p) {
                    return bad("through Gate, the port is from 9000 to 9049");
                }
                if i.opts.srt_passphrase.is_empty() {
                    return bad("through Gate, SRT needs a passphrase");
                }
                Ok(Way::Received(p))
            }
            (_, p) => far(p).map(|(h, p)| Way::Dialed(h, p)).ok_or_else(String::new),
        },
        "rist" => match u.port {
            None => bad("the port is missing"),
            Some(_) if i.opts.rist_profile != "main" => bad("through Gate, RIST uses the main profile"),
            Some(p) if here => {
                if !PORTS.contains(&p) {
                    return bad("through Gate, the port is from 9000 to 9049");
                }
                if i.opts.rist_secret.is_empty() {
                    return bad("through Gate, RIST needs a secret");
                }
                Ok(Way::Received(p))
            }
            p => far(p).map(|(h, p)| Way::Dialed(h, p)).ok_or_else(String::new),
        },
        "rtmp" if here || i.opts.rtmp_listen => {
            let key = u.rest.trim_start_matches('/').split(['/', '?']).next().unwrap_or("");
            if key.len() < 8 {
                return bad("through Gate, RTMP needs a key of 8 characters");
            }
            Ok(Way::Pushed(key.into()))
        }
        "rtmp" => Ok(Way::Connected(u.host.into(), u.port.unwrap_or(RTMP))),
        "rtsp" => Ok(Way::Connected(u.host.into(), u.port.unwrap_or(554))),
        "http" | "https" if !crate::streams::web::is_page(&i.url) => Ok(Way::Web),
        _ => bad("this type does not go through Gate"),
    }
}

/// Vérifie les entrées par Gate : leur chemin, un port chacune.
pub fn check(inputs: &[InputCfg]) -> Result<(), String> {
    let (mut ports, mut keys) = (HashSet::new(), HashSet::new());
    for i in inputs.iter().filter(|i| i.gate.is_some()) {
        match way(i)? {
            Way::Received(p) if !ports.insert(p) => return Err(format!("{}: port {p} is already used", i.name)),
            Way::Pushed(k) if !keys.insert(k.clone()) => return Err(format!("{}: this key is already used", i.name)),
            _ => {}
        }
    }
    Ok(())
}

/// Le bout local d'une entrée.
pub struct End {
    pub gate: String,
    way: Way,
    pub port: u16,
    sock: Option<Arc<UdpSocket>>,
    task: Option<AbortHandle>,
    /// Une source cherchée en UDP : la liaison qui la porte.
    attached: Mutex<Option<(Arc<Link>, AbortHandle)>>,
    pub error: Mutex<Option<String>>,
}

impl Drop for End {
    fn drop(&mut self) {
        if let Some(t) = &self.task {
            t.abort();
        }
        if let Some((_, t)) = lock(&self.attached).take() {
            t.abort();
        }
    }
}

const HERE: std::net::Ipv4Addr = std::net::Ipv4Addr::LOCALHOST;

fn open(s: &Shared, i: &InputCfg, gate: &str, way: Way) -> std::io::Result<End> {
    let (mut sock, mut task) = (None, None);
    let port = match &way {
        // ffmpeg ou libsrt l'ouvrira : un port libre, rendu aussitôt.
        Way::Received(_) => std::net::UdpSocket::bind((HERE, 0))?.local_addr()?.port(),
        Way::Pushed(_) => std::net::TcpListener::bind((HERE, 0))?.local_addr()?.port(),
        Way::Dialed(..) => {
            let k = Arc::new(flows::bind((HERE, 0).into())?);
            let p = k.local_addr()?.port();
            sock = Some(k);
            p
        }
        Way::Connected(..) | Way::Web => {
            let l = std::net::TcpListener::bind((HERE, 0))?;
            l.set_nonblocking(true)?;
            let p = l.local_addr()?.port();
            let (s, id, gate, way) = (s.clone(), i.id.clone(), gate.to_string(), way.clone());
            task = Some(tokio::spawn(fetch(s, id, gate, way, TcpListener::from_std(l)?)).abort_handle());
            p
        }
    };
    Ok(End { gate: gate.into(), way, port, sock, task, attached: Default::default(), error: Default::default() })
}

/// L'entrée telle que le moteur la reçoit : une adresse locale. Rien : elle ne peut pas partir.
/// Les bouts des entrées qui ne sont plus dans `all` se ferment.
pub fn local(s: &AppState, all: &mut Vec<InputCfg>) {
    let Some((rt, core)) = s.gates.rt.get().and_then(|(rt, c)| Some((rt, c.upgrade()?))) else {
        all.retain(|i| i.gate.is_none());
        return;
    };
    let _in = rt.enter();
    let mut ends = lock(&s.gates.ends);
    let gone: Vec<String> = ends.keys().filter(|id| !all.iter().any(|i| i.id == **id && i.enabled && i.gate.is_some())).cloned().collect();
    for id in gone {
        ends.remove(&id);
    }
    for i in all.iter_mut() {
        let Some(g) = i.gate.take() else { continue };
        if !i.enabled {
            continue;
        }
        let r = way(i).and_then(|w| {
            let known = ends.get(&i.id).filter(|e| e.gate == g.id && e.way == w).cloned();
            match known {
                Some(e) => Ok(e),
                None => {
                    let e = Arc::new(open(&core, i, &g.id, w).map_err(|e| e.to_string())?);
                    ends.insert(i.id.clone(), e.clone());
                    Ok(e)
                }
            }
        });
        match r {
            Ok(e) => rewrite(i, &e),
            Err(e) => {
                tracing::warn!("{e}");
                i.enabled = false;
            }
        }
    }
}

fn rewrite(i: &mut InputCfg, e: &End) {
    let at = format!("127.0.0.1:{}", e.port);
    let url = i.url.clone();
    let Some(u) = split(&url) else { return };
    let sch = scheme(&url).unwrap_or("");
    match &e.way {
        Way::Received(_) if sch == "srt" => {
            i.opts.srt_mode = "listener".into();
            i.url = format!("srt://{at}{}", u.rest);
        }
        Way::Received(_) => i.url = format!("rist://@{at}{}", u.rest),
        Way::Pushed(_) => {
            i.opts.rtmp_listen = true;
            i.url = format!("rtmp://{at}{}", u.rest);
        }
        Way::Dialed(..) => {
            if sch == "srt" {
                i.opts.srt_mode = "caller".into();
            }
            i.url = format!("{sch}://{at}{}", u.rest);
        }
        Way::Connected(..) => {
            if sch == "rtmp" {
                // Le serveur lit l'adresse d'origine, pas celle d'ici.
                let app = u.rest.rsplit_once('/').map_or("", |x| x.0);
                let port = u.port.map(|p| format!(":{p}")).unwrap_or_default();
                i.via = format!("rtmp://{}{port}{app}", u.host);
            } else {
                i.opts.rtsp_transport = "tcp".into();
            }
            i.url = format!("{sch}://{}{at}{}", u.user, u.rest);
        }
        Way::Web => i.via = format!("http://{at}"),
    }
    i.opts.local_address.clear();
}

/// Branche les sources cherchées en UDP sur la liaison qui les porte (la bonne, si elle change).
pub fn attach(s: &AppState) {
    let ends: Vec<(String, Arc<End>)> = lock(&s.gates.ends).iter().map(|(k, e)| (k.clone(), e.clone())).collect();
    for (id, e) in ends {
        let (Some(sock), Way::Dialed(host, port)) = (&e.sock, &e.way) else { continue };
        let now = s.gates.way_out(&e.gate);
        let mut at = lock(&e.attached);
        if match (&*at, &now) {
            (Some((a, _)), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        } {
            continue;
        }
        if let Some((_, t)) = at.take() {
            t.abort();
        }
        if let Some(link) = now {
            let (c, fs) = link.flows();
            let (l, line, host, port, end) = (link.clone(), format!("in:{id}"), host.clone(), *port, Arc::downgrade(&e));
            let admit = move |_| {
                if let Some(e) = end.upgrade() {
                    *lock(&e.error) = None;
                }
                Some(l.dial(&line, &host, port))
            };
            *at = Some((link, tokio::spawn(flows::listen(sock.clone(), c, fs, admit)).abort_handle()));
        }
    }
}

/// Une source cherchée en TCP : chaque connexion locale est portée jusqu'au partenaire.
async fn fetch(s: Shared, id: String, gate: String, way: Way, l: TcpListener) {
    let mut running = tokio::task::JoinSet::new();
    loop {
        let Ok((near, _)) = l.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        while running.try_join_next().is_some() {}
        let _ = near.set_nodelay(true);
        let (s, id, gate, way) = (s.clone(), id.clone(), gate.clone(), way.clone());
        running.spawn(async move {
            if let Err(e) = bring(&s, &id, &gate, &way, near).await {
                said(&s, &id, Some(e));
            }
        });
    }
}

/// Ce qui empêche une source cherchée d'arriver (rien : le partenaire a répondu).
fn said(s: &AppState, id: &str, e: Option<String>) {
    if let Some(end) = lock(&s.gates.ends).get(id) {
        *lock(&end.error) = e;
    }
}

async fn bring(s: &Shared, id: &str, gate: &str, way: &Way, mut near: TcpStream) -> Result<(), String> {
    let link = s.gates.way_out(gate).ok_or("Gate: not connected")?;
    let line = format!("in:{id}");
    if let Way::Connected(host, port) = way {
        let (w, r) = link.connect(host, *port).await?;
        said(s, id, None);
        link.carry(&line, near, w, r).await;
        return Ok(());
    }
    let Some(head) = head(&mut near).await else { return Ok(()) };
    let Some(ask) = proxied(&head) else {
        let _ = near.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        return Ok(());
    };
    match link.connect(&ask.host, ask.port).await {
        Ok((mut w, r)) => {
            said(s, id, None);
            let first = if ask.send.is_empty() { near.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.is_ok() } else { w.write_all(&ask.send).await.is_ok() };
            if first {
                link.carry(&line, near, w, r).await;
            }
            Ok(())
        }
        Err(e) => {
            let _ = near.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            Err(e)
        }
    }
}

/// L'en-tête d'une requête, jusqu'à la ligne vide (ffmpeg n'envoie rien d'autre avant la réponse).
async fn head(s: &mut TcpStream) -> Option<Vec<u8>> {
    let (mut b, mut k) = (Vec::new(), [0; 4096]);
    while !b.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = tokio::time::timeout(Duration::from_secs(10), s.read(&mut k)).await.ok()?.ok()?;
        if n == 0 || b.len() > 32 << 10 {
            return None;
        }
        b.extend_from_slice(&k[..n]);
    }
    Some(b)
}

#[derive(Debug, PartialEq)]
struct Ask {
    host: String,
    port: u16,
    /// Ce qui part au serveur (rien : un tunnel, `CONNECT`).
    send: Vec<u8>,
}

/// Ce que demande un client à son relais web : `CONNECT hôte:port`, ou `GET http://hôte/chemin`.
fn proxied(head: &[u8]) -> Option<Ask> {
    let text = std::str::from_utf8(head).ok()?;
    let (first, rest) = text.split_once("\r\n")?;
    let mut p = first.split(' ');
    let (method, target, version) = (p.next()?, p.next()?, p.next()?);
    if method == "CONNECT" {
        let at = format!("x://{target}");
        let u = split(&at)?;
        return Some(Ask { host: u.host.into(), port: u.port?, send: Vec::new() });
    }
    if !target.starts_with("http://") {
        return None;
    }
    let u = split(target)?;
    let path = if u.rest.starts_with('/') { u.rest.to_string() } else { format!("/{}", u.rest) };
    let mut out = format!("{method} {path} {version}\r\n");
    for l in rest.split("\r\n").take_while(|l| !l.is_empty()) {
        let name = l.split(':').next().unwrap_or("").to_ascii_lowercase();
        if name != "connection" && !name.starts_with("proxy-") {
            out.push_str(l);
            out.push_str("\r\n");
        }
    }
    // Une demande par connexion : la suivante peut être pour un autre serveur.
    out.push_str("Connection: close\r\n\r\n");
    Some(Ask { host: u.host.into(), port: u.port.unwrap_or(80), send: out.into_bytes() })
}

/// L'entrée poussée en RTMP avec cette clé, sur ce Gate : son identifiant et son port local.
pub fn pushed(s: &AppState, gate: &str, key: &str) -> Option<(String, u16)> {
    let g = s.gates.get(gate).filter(|g| g.sources && !g.paused)?;
    let ends = lock(&s.gates.ends);
    ends.iter().find(|(_, e)| (g.spare || e.gate == gate) && matches!(&e.way, Way::Pushed(k) if rtmp::same(k, key))).map(|(id, e)| (id.clone(), e.port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streams::ProtoOpts;

    fn input(url: &str, opts: ProtoOpts) -> InputCfg {
        InputCfg { id: "a".into(), name: "A".into(), url: url.into(), enabled: true, opts, ..Default::default() }
    }

    #[test]
    fn the_way_of_each_type() {
        let pass = ProtoOpts { srt_mode: "listener".into(), srt_passphrase: "tulipe-41-canal".into(), ..Default::default() };
        let w = |url: &str, o: &ProtoOpts| way(&input(url, o.clone()));
        assert_eq!(w("srt://:9004", &pass), Ok(Way::Received(9004)));
        assert!(w("srt://:9004", &ProtoOpts { srt_mode: "listener".into(), ..Default::default() }).unwrap_err().contains("passphrase"));
        assert!(w("srt://:7000", &pass).unwrap_err().contains("9049"));
        let none = ProtoOpts::default();
        assert_eq!(w("srt://live.example:7001?x=1", &none), Ok(Way::Dialed("live.example".into(), 7001)));
        assert_eq!(w("rtmp://0.0.0.0:1935/k7f2-9qx1/live", &none), Ok(Way::Pushed("k7f2-9qx1".into())));
        assert!(w("rtmp://0.0.0.0:1935/live", &none).is_err());
        assert_eq!(w("rtmp://cdn.example/app/key", &none), Ok(Way::Connected("cdn.example".into(), 1935)));
        assert_eq!(w("rtsp://u:p@cam.example/1", &none), Ok(Way::Connected("cam.example".into(), 554)));
        assert_eq!(w("https://cdn.example/a.m3u8", &none), Ok(Way::Web));
        assert!(w("udp://@239.1.1.1:5000", &none).is_err() && w("https://www.youtube.com/watch?v=x", &none).is_err());
    }

    #[test]
    fn the_engine_sees_a_local_address() {
        let r = |url: &str, w: Way| {
            let mut i = input(url, ProtoOpts::default());
            rewrite(&mut i, &End { gate: "g".into(), way: w, port: 5000, sock: None, task: None, attached: Default::default(), error: Default::default() });
            (i.url, i.via)
        };
        assert_eq!(r("srt://:9004", Way::Received(9004)).0, "srt://127.0.0.1:5000");
        assert_eq!(r("rist://@:9006", Way::Received(9006)).0, "rist://@127.0.0.1:5000");
        assert_eq!(r("srt://far.example:7001?streamid=x", Way::Dialed("far.example".into(), 7001)).0, "srt://127.0.0.1:5000?streamid=x");
        let c = || Way::Connected("cdn.example".into(), 1935);
        assert_eq!(r("rtmp://cdn.example/app/key", c()), ("rtmp://127.0.0.1:5000/app/key".into(), "rtmp://cdn.example/app".into()));
        assert_eq!(r("rtsp://u:p@cam.example/1", c()).0, "rtsp://u:p@127.0.0.1:5000/1");
        assert_eq!(r("https://cdn.example/a.m3u8", Way::Web), ("https://cdn.example/a.m3u8".into(), "http://127.0.0.1:5000".into()));
    }

    #[test]
    fn what_ffmpeg_asks_its_proxy() {
        let a = proxied(b"CONNECT cdn.example:443 HTTP/1.1\r\nHost: cdn.example\r\n\r\n").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.send.len()), ("cdn.example", 443, 0));
        let a =
            proxied(b"GET http://cdn.example:8080/a/b.ts?x=1 HTTP/1.1\r\nHost: cdn.example\r\nConnection: keep-alive\r\nProxy-Connection: x\r\n\r\n").unwrap();
        assert_eq!((a.host.as_str(), a.port), ("cdn.example", 8080));
        assert_eq!(a.send, b"GET /a/b.ts?x=1 HTTP/1.1\r\nHost: cdn.example\r\nConnection: close\r\n\r\n");
        assert_eq!(proxied(b"GET /direct HTTP/1.1\r\n\r\n"), None);
    }
}
