//! Lancer un outil du système avec un délai. Sa sortie est lue par des fils à part (un outil qui
//! écrit beaucoup ne reste pas bloqué sur un tuyau plein), et s'il ne finit pas à temps il est
//! arrêté puis récupéré (pas de processus zombie). Un pilote bloqué (nvidia-smi, l'outil du
//! firmware DeckLink, lsblk) ne fige pas le Core.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Ce qu'a donné un outil qui a fini à temps.
#[derive(Debug, Clone, Default)]
pub struct Done {
    /// Il a fini avec succès (code 0).
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Pourquoi un outil n'a rien donné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// Il n'a pas pu être lancé (absent, droits).
    Spawn(String),
    /// Il n'a pas fini dans le délai : arrêté.
    Timeout,
}

fn reader(pipe: Option<impl Read + Send + 'static>) -> Option<std::thread::JoinHandle<Vec<u8>>> {
    let mut pipe = pipe?;
    Some(std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = pipe.read_to_end(&mut v);
        v
    }))
}

fn text(h: Option<std::thread::JoinHandle<Vec<u8>>>) -> String {
    h.and_then(|h| h.join().ok()).map(|v| String::from_utf8_lossy(&v).into_owned()).unwrap_or_default()
}

/// Lance `program args` (entrée vide), attend `limit` au plus, et rend ses deux sorties.
pub fn run(program: &str, args: &[&str], limit: Duration) -> Result<Done, Fail> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Fail::Spawn(format!("{program}: {e}")))?;
    let out = reader(child.stdout.take());
    let err = reader(child.stderr.take());
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(Done { ok: st.success(), stdout: text(out), stderr: text(err) }),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                // Les fils de lecture finissent seuls quand les tuyaux se ferment (un petit-fils
                // qui les garde ouverts ne doit pas nous faire attendre).
                return Err(Fail::Timeout);
            }
        }
    }
}

/// Ce que l'outil écrit, s'il finit bien dans le délai.
pub fn output(program: &str, args: &[&str], limit: Duration) -> Option<String> {
    run(program, args, limit).ok().filter(|d| d.ok).map(|d| d.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_of_a_tool_that_ends_well() {
        assert_eq!(output("sh", &["-c", "echo hi"], Duration::from_secs(5)).as_deref(), Some("hi\n"));
        assert_eq!(output("sh", &["-c", "echo hi; exit 3"], Duration::from_secs(5)), None);
        let d = run("sh", &["-c", "echo oops >&2; exit 1"], Duration::from_secs(5)).unwrap();
        assert!(!d.ok);
        assert_eq!(d.stderr.trim(), "oops");
    }

    #[test]
    fn a_tool_writing_a_lot_does_not_block() {
        // Bien plus que les 64 Ko d'un tuyau.
        let out = output("sh", &["-c", "head -c 300000 /dev/zero"], Duration::from_secs(5)).unwrap();
        assert_eq!(out.len(), 300_000);
    }

    #[test]
    fn a_tool_that_hangs_is_stopped() {
        let t = Instant::now();
        assert_eq!(run("sleep", &["10"], Duration::from_millis(200)).unwrap_err(), Fail::Timeout);
        assert!(t.elapsed() < Duration::from_secs(3));
        assert!(matches!(run("/nonexistent-tool", &[], Duration::from_secs(1)), Err(Fail::Spawn(_))));
    }
}
