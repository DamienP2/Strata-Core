//! Le relais du flux d'origine d'une entrée réseau, servi à toutes les applis qui le veulent :
//! ffmpeg envoie sa copie du flux (MPEG-TS, UDP) sur un port interne ; chaque appli se connecte en
//! TCP au port du relais (`tcp://127.0.0.1:<port>`) et en reçoit une copie, en entier. Une appli
//! trop lente (plus de quelques secondes de retard) est déconnectée : la réception n'attend
//! jamais personne.
use std::{
    io::Write,
    net::{TcpListener, UdpSocket},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};

/// Les paquets gardés pour une appli qui lit moins vite (de 1316 octets : environ 5 Mo).
const BACKLOG: usize = 4096;

/// Les applis connectées : la file de chacune.
type Clients = Arc<Mutex<Vec<mpsc::SyncSender<Arc<[u8]>>>>>;

pub struct Fanout {
    /// Le port interne où ffmpeg envoie la copie du flux.
    pub internal: u16,
    stop: Arc<AtomicBool>,
    clients: Clients,
}

impl Fanout {
    /// Écoute les applis sur `port` (TCP) et reçoit la copie du flux sur un port interne.
    pub fn start(port: u16, name: &str) -> Result<Fanout, String> {
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("relay port {port}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let udp = UdpSocket::bind("127.0.0.1:0").map_err(|e| format!("relay: {e}"))?;
        udp.set_read_timeout(Some(Duration::from_millis(300))).map_err(|e| e.to_string())?;
        let internal = udp.local_addr().map_err(|e| e.to_string())?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let clients: Clients = Arc::default();
        {
            let (stop, clients, name) = (stop.clone(), clients.clone(), name.to_string());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut sock, _)) => {
                            let _ = sock.set_nonblocking(false);
                            let _ = sock.set_nodelay(true);
                            // Une appli figée qui garde sa connexion ouverte : l'écriture abandonne
                            // au lieu de bloquer ce fil (et sa file) pour toujours.
                            let _ = sock.set_write_timeout(Some(Duration::from_secs(2)));
                            let (tx, rx) = mpsc::sync_channel::<Arc<[u8]>>(BACKLOG);
                            std::thread::spawn(move || {
                                for packet in rx {
                                    if sock.write_all(&packet).is_err() {
                                        break;
                                    }
                                }
                            });
                            clients.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
                            tracing::debug!("network input {name}: an app reads its relay");
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(100)),
                    }
                }
            });
        }
        {
            let (stop, clients, name) = (stop.clone(), clients.clone(), name.to_string());
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 65_536];
                while !stop.load(Ordering::Relaxed) {
                    let Ok(n) = udp.recv(&mut buf) else { continue };
                    let packet: Arc<[u8]> = Arc::from(&buf[..n]);
                    clients.lock().unwrap_or_else(|e| e.into_inner()).retain(|tx| match tx.try_send(packet.clone()) {
                        Ok(()) => true,
                        Err(mpsc::TrySendError::Full(_)) => {
                            tracing::warn!("entrée réseau {name} : une appli lit son relais trop lentement, déconnectée");
                            false
                        }
                        Err(mpsc::TrySendError::Disconnected(_)) => false,
                    });
                }
            });
        }
        Ok(Fanout { internal, stop, clients })
    }
}

impl Fanout {
    /// Les applis connectées (celles parties sont retirées au paquet suivant).
    pub fn clients(&self) -> usize {
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl Drop for Fanout {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn every_app_gets_the_whole_stream() {
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let f = Fanout::start(port, "test").unwrap();
        let mut a = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut b = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        for k in 0..10u8 {
            tx.send_to(&[k; 1316], ("127.0.0.1", f.internal)).unwrap();
        }
        for s in [&mut a, &mut b] {
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut got = vec![0u8; 13_160];
            s.read_exact(&mut got).unwrap();
            assert_eq!(got[0], 0);
            assert_eq!(got[13_159], 9);
        }
    }
}
