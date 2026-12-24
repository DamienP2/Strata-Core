//! Essai : envoie du 1080i50 remis comme le Core (deux périodes et demie avant son époque), pour
//! mesurer dehors l'instant de départ de chaque trame.
//!
//! `STRATA_MTL_LIB=…/libmtl.so cargo run -p strata-mtl --example tx_timing -- <secondes>`
use std::{
    net::Ipv4Addr,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use strata_mtl::{load, Leg, Mtl, Pmd, Port, Video};

const FIELD: u64 = 20_000_000;

fn tai() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64 + 37_000_000_000
}

fn main() -> Result<(), String> {
    let secs = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    println!("libmtl: {}", load()?.display());
    let ip = Ipv4Addr::LOCALHOST;
    let mask = Ipv4Addr::new(255, 0, 0, 0);
    let port = Port { name: "kernel:lo".into(), pmd: Pmd::Kernel, ip, mask, gateway: Ipv4Addr::UNSPECIFIED, tx_queues: 0, rx_queues: 0 };
    let mtl = Mtl::open(&[port], 37, None)?;
    let v = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
    let leg = [Leg { port: 0, ip, udp: 20200, source: None }];
    let mut tx = mtl.tx("timing", &leg, 96, &v, strata_mtl::Pacing::default(), Some(0))?;
    let mut epoch = tai().div_ceil(2 * FIELD) * 2 + 4;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        let Some(mut f) = tx.frame() else { continue };
        let ts = epoch * FIELD;
        let second = epoch % 2 == 1;
        f.data.fill(0x40);
        f.second_field = second;
        f.timestamp = ts;
        std::thread::sleep(Duration::from_nanos(ts.saturating_sub(FIELD * 5 / 2).saturating_sub(tai())));
        f.send_field(second);
        epoch += 1;
    }
    Ok(())
}
