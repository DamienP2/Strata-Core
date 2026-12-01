//! Ce que prend chaque source : le temps processeur des fils du Core et des programmes (ffmpeg)
//! qui la reçoivent et l'écrivent en MXL, relevé toutes les quelques secondes.
use std::{collections::HashMap, sync::Mutex, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Who {
    Thread(i32),
    Process(u32),
}

#[derive(Default)]
struct Book {
    /// Qui travaille pour quelle source.
    who: HashMap<Who, String>,
    /// Le temps processeur au dernier relevé (tops d'horloge).
    last: HashMap<Who, u64>,
    at: Option<Instant>,
    /// Cœurs pris par source au dernier relevé (1,0 = un cœur entier).
    cores: HashMap<String, f32>,
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Book) -> R) -> R {
    let mut g = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Book::default))
}

/// Inscrit tant qu'il vit.
pub struct Tracked(Who);

impl Drop for Tracked {
    fn drop(&mut self) {
        with(|b| {
            b.who.remove(&self.0);
            b.last.remove(&self.0);
        });
    }
}

fn track(who: Who, key: &str) -> Tracked {
    with(|b| {
        b.who.insert(who, key.to_string());
    });
    Tracked(who)
}

/// Le fil qui appelle travaille pour cette source.
pub fn this_thread(key: &str) -> Tracked {
    // SAFETY : gettid n'a pas d'effet de bord.
    let tid = unsafe { libc::gettid() };
    track(Who::Thread(tid), key)
}

/// Ce programme (ffmpeg) travaille pour cette source.
pub fn process(key: &str, pid: u32) -> Tracked {
    track(Who::Process(pid), key)
}

/// Le temps processeur (utilisateur + système) d'un fil du Core ou d'un programme.
fn ticks(who: Who) -> Option<u64> {
    let path = match who {
        Who::Thread(t) => format!("/proc/self/task/{t}/stat"),
        Who::Process(p) => format!("/proc/{p}/stat"),
    };
    let text = std::fs::read_to_string(path).ok()?;
    // Après le nom (entre parenthèses, il peut contenir des espaces) : l'état est le champ 3 ;
    // utime et stime les champs 14 et 15.
    let rest = &text[text.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
}

/// Relève ce que prend chaque source depuis le dernier relevé.
pub fn sample() {
    // SAFETY : sysconf n'a pas d'effet de bord.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f32;
    let who: Vec<(Who, String)> = with(|b| b.who.iter().map(|(w, k)| (*w, k.clone())).collect());
    let now: Vec<(Who, String, Option<u64>)> = who.into_iter().map(|(w, k)| (w, k, ticks(w))).collect();
    with(|b| {
        let secs = b.at.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
        let mut cores: HashMap<String, f32> = HashMap::new();
        for (w, k, t) in now {
            let Some(t) = t else { continue };
            if let (Some(prev), true) = (b.last.get(&w), secs > 0.2) {
                *cores.entry(k).or_default() += t.saturating_sub(*prev) as f32 / hz / secs;
            } else {
                cores.entry(k).or_default();
            }
            b.last.insert(w, t);
        }
        b.cores = cores;
        b.at = Some(Instant::now());
    });
}

/// Cœurs pris par source au dernier relevé.
pub fn cores() -> HashMap<String, f32> {
    with(|b| b.cores.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_thread_shows_up_under_its_source() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s2 = stop.clone();
        let t = std::thread::spawn(move || {
            let _u = this_thread("test/busy");
            let mut x = 0u64;
            while !s2.load(std::sync::atomic::Ordering::Relaxed) {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            }
            std::hint::black_box(x);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        sample();
        std::thread::sleep(std::time::Duration::from_millis(600));
        sample();
        let c = cores().get("test/busy").copied().unwrap_or(0.0);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        t.join().unwrap();
        assert!(c > 0.3, "a spinning thread takes most of a core ({c})");
        sample();
        assert!(!cores().contains_key("test/busy"), "gone once the thread ends");
    }
}
