//! Essai : le format d'un flux trouvé dans ses paquets. Plusieurs formats envoyés tour à tour par
//! le port (socket du noyau) ; pour chacun, ce que la détection trouve, puis une réception ouverte
//! au format trouvé.
//!
//! `STRATA_MTL_LIB=…/libmtl.so cargo run -p strata-mtl --example detect_loopback`
use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};
use strata_mtl::{load, Leg, Mtl, Pmd, Port, Video};

fn main() -> Result<(), String> {
    println!("libmtl: {}", load()?.display());
    let ip = Ipv4Addr::LOCALHOST;
    let port =
        Port { name: "kernel:lo".into(), pmd: Pmd::Kernel, ip, mask: Ipv4Addr::new(255, 0, 0, 0), gateway: Ipv4Addr::UNSPECIFIED, tx_queues: 0, rx_queues: 0 };
    let mtl = Mtl::open(&[port], 37, None)?;
    let formats = [
        Video { width: 1920, height: 1080, rate: (25, 1), interlaced: false },
        Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true },
        Video { width: 1280, height: 720, rate: (50, 1), interlaced: false },
        Video { width: 1920, height: 1080, rate: (30000, 1001), interlaced: true },
        Video { width: 1280, height: 720, rate: (60000, 1001), interlaced: false },
    ];
    let mut wrong = 0;
    for (k, v) in formats.iter().enumerate() {
        let leg = [Leg { port: 0, ip, udp: 20200 + 2 * k as u16, source: None }];
        let mut tx = mtl.tx("detect-tx", &leg, 96, v, strata_mtl::Pacing::default(), None)?;
        let det = mtl.detect("detect", &leg, 96)?;
        let start = Instant::now();
        let mut second = false;
        let mut found = None;
        while start.elapsed() < Duration::from_secs(6) && found.is_none() {
            if let Some(f) = tx.frame() {
                f.send_field(second);
                if v.interlaced {
                    second = !second;
                }
            }
            found = det.found();
        }
        let took = start.elapsed();
        let packets = det.stats().received;
        drop(det);
        println!("sent {v:?}\n  found {found:?} after {took:.1?} ({packets} packets)");
        if found != Some(*v) {
            wrong += 1;
            continue;
        }
        // La réception ouverte au format trouvé : des images entières arrivent.
        let mut rx = mtl.rx("detect-rx", &leg, 96, v)?;
        let (mut got, start) = (0, Instant::now());
        while start.elapsed() < Duration::from_secs(2) {
            if let Some(f) = tx.frame() {
                f.send_field(second);
                if v.interlaced {
                    second = !second;
                }
            }
            if rx.frame().is_some_and(|f| f.complete) {
                got += 1;
            }
        }
        println!("  then received {got} whole pictures (fields) in 2 s");
        if got == 0 {
            wrong += 1;
        }
    }
    if wrong > 0 {
        return Err(format!("{wrong} format(s) not found or not received"));
    }
    Ok(())
}
