//! Essai : suit un flux vidéo MXL (`grain_gaps <identifiant> [secondes]`) et compte les grains
//! qui manquent entre deux écrits (un index sauté par l'écrivain).
fn main() -> Result<(), String> {
    let mut a = std::env::args().skip(1);
    let id: strata_mxl::Uuid = a.next().ok_or("flow id")?.parse().map_err(|e| format!("{e}"))?;
    let secs: u64 = a.next().and_then(|s| s.parse().ok()).unwrap_or(20);
    let mxl = strata_mxl::Mxl::open()?;
    let r = mxl.video_reader(id)?;
    let mut last = r.head().ok_or("no head")?;
    let (mut seen, mut missing) = (0u64, 0u64);
    let t0 = std::time::Instant::now();
    let mut buf = Vec::new();
    while t0.elapsed().as_secs() < secs {
        std::thread::sleep(std::time::Duration::from_millis(5));
        let Some(h) = r.head() else { continue };
        while last < h {
            last += 1;
            seen += 1;
            if !r.grain_into(last, &mut buf) {
                missing += 1;
            }
        }
    }
    println!("grains {seen}, missing {missing}");
    Ok(())
}
