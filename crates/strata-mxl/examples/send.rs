//! Une appli qui écrit une sortie en flux MXL (des barres qui défilent), comme le ferait LiveCut
//! pour son programme. Le Core l'envoie sur la sortie SDI et l'aperçu des réglages la montre.
//!
//! ```bash
//! cargo run -p strata-mxl --example send -- <identifiant du flux (mxlFlow)>
//! ```
use strata_mxl::{Mxl, Pacer, Video};

fn main() -> Result<(), String> {
    let id: strata_mxl::Uuid = std::env::args().nth(1).ok_or("the flow id (mxlFlow of the output)")?.parse().map_err(|e| format!("{e}"))?;
    let mxl = Mxl::open()?;
    let v = Video { width: 1920, height: 1080, rate: (25, 1), interlaced: true };
    let mut w = mxl.video_writer(id, "Programme (exemple)", &v)?;
    const BARS: [[u8; 3]; 4] = [[180, 128, 128], [145, 54, 34], [63, 102, 240], [41, 240, 110]];
    let mut frame = vec![0u8; 1920 * 2 * 1080];
    // L'image N dans le grain N, à son heure : `Pacer` attend l'instant de chaque grain (pas
    // « écrire puis dormir 40 ms », qui dérive et laisse des grains vides). Le Core lit chaque
    // sortie trois images derrière maintenant : l'image peut être écrite jusqu'à deux images
    // après le début de son grain.
    let mut pace = Pacer::new();
    for n in 0u64.. {
        let at = pace.wait(&w);
        for y in 0..1080 {
            for x in (0..1920).step_by(2) {
                let [yy, cb, cr] = BARS[((x as u64 + n * 8) / 480 % 4) as usize];
                let p = (y * 1920 + x) * 2;
                frame[p..p + 4].copy_from_slice(&[cb, yy, cr, yy]);
            }
        }
        // Faux : image jetée (elle aurait été posée en avance sur son instant).
        w.write_uyvy_at(&frame, 1920 * 2, at)?;
    }
    Ok(())
}
