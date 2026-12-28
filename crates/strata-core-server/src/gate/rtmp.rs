//! Le RTMP reçu par Gate : un seul port (1935) pour toutes les entrées. La clé est lue avant que
//! rien n'arrive à ffmpeg : le Core fait lui-même l'accueil (la poignée de main), lit l'application
//! demandée (`rtmp://gate.exemple.fr/<clé>`), puis passe la connexion à l'entrée qui a cette clé.
use super::{link, link::Link, local::pushed};
use crate::state::Shared;
use ring::rand::SecureRandom;
use std::{sync::Arc, time::Duration};
use tokio::{io::AsyncRead, net::TcpStream};

const HELLO: usize = 1536;

/// La même clé, sans que le temps de la réponse en dise les premières lettres.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}

/// Une poignée de main simple : l'heure et la version à zéro, le reste au hasard.
fn hello() -> Vec<u8> {
    let mut b = vec![0; HELLO];
    let _ = ring::rand::SystemRandom::new().fill(&mut b[8..]);
    b
}

/// Lit les premiers messages jusqu'à `connect` : tout ce qui a été lu, et l'application demandée.
async fn asked(r: &mut (impl AsyncRead + Unpin)) -> Option<(Vec<u8>, String)> {
    let mut raw = Vec::new();
    let mut chunk = 128;
    while raw.len() < 16 << 10 {
        let mut next = |b: Vec<u8>| {
            raw.extend_from_slice(&b);
            b
        };
        let h = next(link::take(r, 12).await?);
        // Un message neuf, sur un canal ordinaire.
        if h[0] >> 6 != 0 || h[0] & 63 < 2 {
            return None;
        }
        let ext = h[1..4] == [255; 3];
        if ext {
            next(link::take(r, 4).await?);
        }
        let len = u32::from_be_bytes([0, h[4], h[5], h[6]]) as usize;
        if len > 8 << 10 {
            return None;
        }
        let mut body = Vec::with_capacity(len);
        while body.len() < len {
            if !body.is_empty() {
                next(link::take(r, if ext { 5 } else { 1 }).await?);
            }
            body.extend(next(link::take(r, chunk.min(len - body.len())).await?));
        }
        match h[7] {
            1 if len == 4 => chunk = (u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize).clamp(1, 1 << 16),
            20 => return app(&body).map(|a| (raw, a)),
            _ => {}
        }
    }
    None
}

/// Le champ `app` du message `connect` (AMF0).
fn app(b: &[u8]) -> Option<String> {
    if !b.starts_with(b"\x02\x00\x07connect") {
        return None;
    }
    let at = b.windows(6).position(|w| w == b"\x00\x03app\x02")? + 6;
    let n = u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]) as usize;
    std::str::from_utf8(b.get(at + 2..at + 2 + n)?).ok().map(str::to_string)
}

pub async fn receive(s: &Shared, gate: &str, link: &Arc<Link>, mut w: quinn::SendStream, mut r: quinn::RecvStream) {
    let _ = async {
        let c = link::take(&mut r, 1 + HELLO).await?;
        if c[0] != 3 {
            return None;
        }
        let mut a = vec![3];
        a.extend(hello());
        a.extend_from_slice(&c[1..]);
        link::send(&mut w, &a).await?;
        link::take(&mut r, HELLO).await?;
        let (raw, app) = asked(&mut r).await?;
        let key = app.trim_matches('/').split(['/', '?']).next().unwrap_or("");
        let Some((id, port)) = pushed(s, gate, key) else {
            tracing::warn!("RTMP par Gate : clé inconnue, refusé");
            return None;
        };
        let mut near = near(port).await?;
        let mut a = vec![3];
        a.extend(hello());
        link::send(&mut near, &a).await?;
        let b = link::take(&mut near, 1 + 2 * HELLO).await?;
        link::send(&mut near, &b[1..1 + HELLO]).await?;
        link::send(&mut near, &raw).await?;
        link.carry(&format!("in:{id}"), near, w, r).await;
        Some(())
    }
    .await;
}

/// ffmpeg n'écoute pas encore (il repart) : quelques secondes de patience.
async fn near(port: u16) -> Option<TcpStream> {
    for _ in 0..40 {
        if let Ok(t) = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await {
            let _ = t.set_nodelay(true);
            return Some(t);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_the_key() {
        let mut body = b"\x02\x00\x07connect\x00\x3f\xf0\0\0\0\0\0\0\x03\x00\x03app\x02\x00\x09k7f2-9qx1\x00\x04type\x02\x00\x0anonprivate".to_vec();
        body.extend(b"\x00\x05tcUrl\x02\x00\x60".iter().chain([b'x'; 96].iter()));
        body.extend(b"\x00\x00\x09");
        let mut m = vec![2, 0, 0, 0, 0, 0, 4, 1, 0, 0, 0, 0, 0, 0, 0, 200];
        m.extend([3, 0, 0, 0, 0, 0, body.len() as u8, 20, 0, 0, 0, 0]);
        m.extend(&body);
        let (raw, a) = asked(&mut &m[..]).await.unwrap();
        assert_eq!((raw, a.as_str()), (m, "k7f2-9qx1"));
        // Coupé en morceaux de 128 octets, sans changement de taille avant.
        let mut m = vec![3, 0, 0, 0, 0, 0, body.len() as u8, 20, 0, 0, 0, 0];
        m.extend(&body[..128]);
        m.push(0xc3);
        m.extend(&body[128..]);
        assert_eq!(asked(&mut &m[..]).await.unwrap().1, "k7f2-9qx1");
        assert!(asked(&mut &b"GET / HTTP/1.1\r\n\r\n"[..]).await.is_none());
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "abcd"));
    }
}
