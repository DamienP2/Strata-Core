//! Le lancement des applis actives : le Core démarre chaque appli qui a une section `[run]`, la
//! relance si elle s'arrête (1 s, 2 s, 4 s… 30 s au plus ; 1 s de nouveau après une minute de bonne
//! marche), l'arrête quand on la désactive (SIGTERM à son groupe de processus, SIGKILL après 10 s),
//! et garde ses dernières lignes de journal.
//!
//! Ici, les applis sont des processus enfants du Core : elles s'arrêtent avec lui (SIGTERM si le Core
//! meurt, `PR_SET_PDEATHSIG`). Ce qu'une appli lance hors de son groupe (un navigateur, Xvfb dans
//! leur propre groupe) est retrouvé par son environnement (`STRATA_APP_DATA`, hérité) et arrêté
//! avec elle ; au démarrage du Core, ce qu'a laissé une exécution précédente (tuée net) aussi.
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::AsyncRead,
    process::{Child, Command},
    sync::watch,
    task::JoinHandle,
};

/// Combien de lignes de journal on garde par appli.
const LOG_LINES: usize = 1000;
const LINE_MAX: usize = 2000;
const STOP_GRACE: Duration = Duration::from_secs(10);
const RESTART_MAX: Duration = Duration::from_secs(30);
/// Après ce temps de bonne marche, un arrêt repart d'une seconde d'attente.
const HEALTHY_AFTER: Duration = Duration::from_secs(60);

/// Comment lancer une appli.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Son port : elle est « en marche » quand il répond.
    pub port: u16,
    /// Elle tient une antenne (une appli à sorties, `[outputs]`) : pas reléguée sous le Core
    /// (nice 0 au lieu de +5), et ses fils de cadence peuvent passer en temps réel, bornés.
    pub realtime: bool,
}

impl Launch {
    /// La même façon de lancer, à ce qui ne change qu'à l'antenne près : le nom du serveur,
    /// l'adresse de l'appli (renommer le serveur, passer en HTTPS) et l'accélération GPU (ONNX
    /// Runtime, TensorRT, installés ou supprimés) ne relancent pas les applis en cours — elles les liront à leur prochain
    /// démarrage (le bandeau propose de les relancer).
    pub fn same_run(&self, o: &Launch) -> bool {
        let stable = |l: &Launch| -> Vec<(String, String)> {
            l.env
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "STRATA_SERVER_NAME" | "STRATA_APP_URL" | "STRATA_ONNXRUNTIME" | "STRATA_TENSORRT" | "LD_LIBRARY_PATH"))
                .cloned()
                .collect()
        };
        (&self.program, &self.args, &self.cwd, self.port, self.realtime) == (&o.program, &o.args, &o.cwd, o.port, o.realtime) && stable(self) == stable(o)
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    /// Pas lancée par le Core.
    #[default]
    Stopped,
    /// Lancée, son port ne répond pas encore.
    Starting,
    /// Lancée, son port répond.
    Running,
    /// Arrêtée d'elle-même : le Core la relance bientôt.
    Crashed,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: RunState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Relances depuis son activation.
    pub restarts: u32,
    /// Depuis quand elle est dans cet état (secondes Unix).
    pub since: u64,
    /// Comment elle s'est arrêtée la dernière fois (« code 3 », « signal 9 », « cannot start: … »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct LogLine {
    /// Millisecondes Unix.
    pub t: u64,
    /// `out`, `err` (la sortie de l'appli) ou `core` (ce que le Core a fait).
    pub src: &'static str,
    pub text: String,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Default)]
struct Watch {
    status: Mutex<Status>,
    log: Mutex<VecDeque<LogLine>>,
    /// La tâche qui la garde en marche, et de quoi l'arrêter.
    task: Mutex<Option<Keeper>>,
    /// Un démarrage, un arrêt ou une relance à la fois (le gardien, l'API, une mise à jour).
    ops: tokio::sync::Mutex<()>,
}

/// L'ordre d'arrêt, la tâche, et comment elle a été lancée.
type Keeper = (watch::Sender<bool>, JoinHandle<()>, Launch);

impl Watch {
    fn set(&self, state: RunState, pid: Option<u32>) {
        let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        st.state = state;
        st.pid = pid;
        st.since = now_ms() / 1000;
    }

    fn line(&self, src: &'static str, text: &str) {
        let mut text = text.trim_end().to_string();
        if text.len() > LINE_MAX {
            let mut cut = LINE_MAX;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push('…');
        }
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        if log.len() >= LOG_LINES {
            log.pop_front();
        }
        log.push_back(LogLine { t: now_ms(), src, text });
    }
}

/// Les applis lancées par le Core.
#[derive(Default)]
pub struct Supervisor {
    apps: Mutex<HashMap<String, Arc<Watch>>>,
}

impl Supervisor {
    fn watch(&self, id: &str) -> Arc<Watch> {
        self.apps.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_string()).or_default().clone()
    }

    pub fn status(&self, id: &str) -> Status {
        self.apps.lock().unwrap_or_else(|e| e.into_inner()).get(id).map(|w| w.status.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
    }

    pub fn log(&self, id: &str) -> Vec<LogLine> {
        self.apps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .map(|w| w.log.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Une variable de l'environnement avec lequel l'appli en marche a été lancée.
    pub fn launched_var(&self, id: &str, key: &str) -> Option<String> {
        let w = self.apps.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()?;
        let task = w.task.lock().unwrap_or_else(|e| e.into_inner());
        task.as_ref().and_then(|(_, _, l)| l.env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
    }

    /// Les applis que le Core garde en marche.
    pub fn running(&self) -> Vec<String> {
        let apps = self.apps.lock().unwrap_or_else(|e| e.into_inner());
        let mut ids: Vec<String> = apps.iter().filter(|(_, w)| w.task.lock().unwrap_or_else(|e| e.into_inner()).is_some()).map(|(id, _)| id.clone()).collect();
        ids.sort();
        ids
    }

    /// Déjà en marche, lancée de cette façon ?
    pub fn runs(&self, id: &str, launch: &Launch) -> bool {
        let Some(w) = self.apps.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned() else { return false };
        let t = w.task.lock().unwrap_or_else(|e| e.into_inner());
        t.as_ref().is_some_and(|(_, _, l)| l.same_run(launch))
    }

    /// Lance l'appli et la garde en marche ; déjà lancée de la même façon : rien. Lancée autrement
    /// (une mise à jour a changé sa fiche) : relancée.
    pub async fn start(&self, id: &str, launch: Launch) {
        let w = self.watch(id);
        let _one = w.ops.lock().await;
        start_now(id, &w, launch).await;
    }

    /// Arrête l'appli (et attend qu'elle soit arrêtée). Son journal reste.
    pub async fn stop(&self, id: &str) {
        let Some(w) = self.apps.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned() else { return };
        let _one = w.ops.lock().await;
        stop_now(&w).await;
    }

    /// Arrête puis relance.
    pub async fn restart(&self, id: &str, launch: Launch) {
        let w = self.watch(id);
        let _one = w.ops.lock().await;
        stop_now(&w).await;
        w.line("core", "restart asked");
        start_now(id, &w, launch).await;
    }

    /// Arrête l'appli et oublie son journal (désinstallée).
    pub async fn forget(&self, id: &str) {
        self.stop(id).await;
        self.apps.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    /// Arrête tout (à l'arrêt du Core).
    pub async fn stop_all(&self) {
        let ids: Vec<String> = self.apps.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        // Toutes ensemble : le délai d'arrêt de systemd (20 s) tient même avec plusieurs applis
        // lentes à finir (10 s chacune au plus).
        futures_util::future::join_all(ids.iter().map(|id| self.stop(id))).await;
    }
}

/// Lance (sous `ops`) ; déjà lancée de la même façon : rien ; autrement : relancée.
async fn start_now(id: &str, w: &Arc<Watch>, launch: Launch) {
    let same = w.task.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(_, _, l)| l.same_run(&launch));
    if same {
        return;
    }
    stop_now(w).await;
    {
        let mut st = w.status.lock().unwrap_or_else(|e| e.into_inner());
        st.restarts = 0;
        st.exit = None;
    }
    let (tx, rx) = watch::channel(false);
    let handle = tokio::spawn(keep(id.to_string(), w.clone(), launch.clone(), rx));
    *w.task.lock().unwrap_or_else(|e| e.into_inner()) = Some((tx, handle, launch));
}

/// Arrête (sous `ops`) et attend la fin.
async fn stop_now(w: &Watch) {
    let task = w.task.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((tx, handle, _)) = task {
        let _ = tx.send(true);
        let _ = handle.await;
    }
}

/// Garde l'appli en marche jusqu'à l'ordre d'arrêt.
async fn keep(id: String, w: Arc<Watch>, l: Launch, mut stop: watch::Receiver<bool>) {
    let mut delay = Duration::from_secs(1);
    loop {
        let mut cmd = Command::new(&l.program);
        cmd.args(&l.args).current_dir(&l.cwd).envs(l.env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        // Son propre groupe de processus : l'arrêt atteint aussi ses enfants.
        #[cfg(unix)]
        cmd.process_group(0);
        // Aucun descripteur du Core ne passe à l'appli (les sockets de MTL ne sont pas fermés à
        // l'exec : une appli les garderait après l'arrêt du Core, et le port resterait pris).
        // CLOSE_RANGE_CLOEXEC : marqués, pas fermés, la remontée d'erreur d'exec reste intacte.
        #[cfg(target_os = "linux")]
        let core = std::process::id() as libc::pid_t;
        #[cfg(target_os = "linux")]
        let (nice, rttime) = if l.realtime { (0, Some(RT_TIME)) } else { (APP_NICE, None) };
        #[cfg(target_os = "linux")]
        // SAFETY: only async-signal-safe syscalls between fork and exec.
        unsafe {
            cmd.pre_exec(move || {
                // Le Core meurt (tué net, planté) : l'appli reçoit SIGTERM et s'arrête proprement.
                // Le signal suit le fil qui la lance : un fil de travail de tokio, qui vit autant
                // que le Core. Le Core déjà parti avant cette ligne : elle ne démarre pas.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                if libc::getppid() != core {
                    libc::_exit(1);
                }
                const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
                let _ = libc::syscall(libc::SYS_close_range, 3 as libc::c_uint, libc::c_uint::MAX, CLOSE_RANGE_CLOEXEC);
                // Sous le Core : ce qui reçoit les sources et tient l'antenne (les fils du Core, ses
                // ffmpeg) passe avant le travail des applis quand le processeur manque. Une appli à
                // sorties tient l'antenne aussi : au même rang que le Core. Leurs propres enfants
                // en héritent.
                let _ = libc::setpriority(libc::PRIO_PROCESS, 0, nice);
                // Ses fils de cadence peuvent passer en SCHED_FIFO (CAP_SYS_NICE, hérité du
                // service) : un fil qui calcule plus de `RT_TIME` sans jamais attendre arrête
                // l'appli (relancée) plutôt que de prendre un cœur pour toujours.
                if let Some(us) = rttime {
                    let lim = libc::rlimit { rlim_cur: us, rlim_max: us };
                    let _ = libc::setrlimit(libc::RLIMIT_RTTIME, &lim);
                }
                Ok(())
            });
        }
        let started = Instant::now();
        match cmd.spawn() {
            Err(e) => {
                let why = format!("cannot start {}: {e}", l.program.display());
                tracing::warn!("{id} : {why}");
                w.line("core", &why);
                w.set(RunState::Crashed, None);
                w.status.lock().unwrap_or_else(|e| e.into_inner()).exit = Some(why);
            }
            Ok(mut child) => {
                let pid = child.id();
                w.set(RunState::Starting, pid);
                w.line("core", &format!("started (pid {})", pid.unwrap_or(0)));
                tracing::info!("{id} lancé (pid {})", pid.unwrap_or(0));
                if let Some(out) = child.stdout.take() {
                    tokio::spawn(pipe(id.clone(), w.clone(), out, "out"));
                }
                if let Some(err) = child.stderr.take() {
                    tokio::spawn(pipe(id.clone(), w.clone(), err, "err"));
                }
                let mut up = false;
                let exit = loop {
                    tokio::select! {
                        r = child.wait() => break Some(r),
                        _ = stop.changed() => break None,
                        _ = tokio::time::sleep(Duration::from_millis(250)), if !up => {
                            if answers(l.port).await {
                                up = true;
                                w.set(RunState::Running, pid);
                            }
                        }
                    }
                };
                let Some(r) = exit else {
                    terminate(&mut child, pid).await;
                    // Ce qui a quitté son groupe (un navigateur, Xvfb) part aussi.
                    if let Some(mark) = marker(&l) {
                        sweep(&mark, Duration::from_secs(2)).await;
                    }
                    w.line("core", "stopped");
                    tracing::info!("{id} arrêté");
                    w.set(RunState::Stopped, None);
                    return;
                };
                // Sortie seule : ses enfants (un ffmpeg qui tient un port, une carte) partent avec
                // elle avant qu'elle soit relancée.
                #[cfg(unix)]
                if let Some(pid) = pid {
                    // SAFETY: a signal to the app's own process group (it was made its leader).
                    unsafe {
                        libc::kill(-(pid as i32), libc::SIGKILL);
                    }
                }
                // Et ce qui a quitté son groupe.
                if let Some(mark) = marker(&l) {
                    sweep(&mark, Duration::ZERO).await;
                }
                let how = match r {
                    Ok(st) => describe(st),
                    Err(e) => e.to_string(),
                };
                if started.elapsed() > HEALTHY_AFTER {
                    delay = Duration::from_secs(1);
                }
                // Un rapport de plantage, avec la fin de son journal.
                let tail: Vec<String> = {
                    let log = w.log.lock().unwrap_or_else(|e| e.into_inner());
                    log.iter().skip(log.len().saturating_sub(50)).map(|l| l.text.clone()).collect()
                };
                let version = l.env.iter().find(|(k, _)| k == "STRATA_APP_VERSION").map(|(_, v)| v.clone()).unwrap_or_default();
                crate::health::app_crash(&id, &version, &how, started.elapsed().as_secs() as i64, tail);
                let msg = format!("arrêté ({how}) ; relancé dans {} s", delay.as_secs());
                tracing::warn!("{id} {msg}");
                w.line("core", &msg);
                w.set(RunState::Crashed, None);
                w.status.lock().unwrap_or_else(|e| e.into_inner()).exit = Some(how);
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = stop.changed() => {
                w.line("core", "stopped");
                w.set(RunState::Stopped, None);
                return;
            }
        }
        w.status.lock().unwrap_or_else(|e| e.into_inner()).restarts += 1;
        delay = (delay * 2).min(RESTART_MAX);
    }
}

/// Son port répond-il ?
pub async fn answers(port: u16) -> bool {
    matches!(tokio::time::timeout(Duration::from_millis(300), tokio::net::TcpStream::connect(("127.0.0.1", port))).await, Ok(Ok(_)))
}

fn describe(st: std::process::ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = st.signal() {
            return format!("signal {sig}");
        }
    }
    match st.code() {
        Some(c) => format!("code {c}"),
        None => "unknown".into(),
    }
}

/// SIGTERM au groupe, SIGKILL après le délai.
async fn terminate(child: &mut Child, pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        // SAFETY : un simple envoi de signal au groupe que l'appli dirige (process_group(0)).
        unsafe {
            libc::kill(-(pid as i32), libc::SIGTERM);
        }
        let started = std::time::Instant::now();
        if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_ok() {
            // L'appli est partie, mais ses enfants (un ffmpeg qui tient un port, une carte) peuvent
            // rester : ils ont le reste du délai, puis SIGKILL au groupe.
            // SAFETY : signal 0 au groupe : rien n'est envoyé, on demande seulement s'il existe.
            while unsafe { libc::kill(-(pid as i32), 0) } == 0 && started.elapsed() < STOP_GRACE {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        // SAFETY : comme plus haut ; sans effet si le groupe n'existe plus.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    let _ = child.kill().await;
}

/// Ce qui marque les processus d'une appli, enfants compris (ils héritent de son environnement) :
/// sa variable `STRATA_APP_DATA` (son dossier de données, propre à ce Core et à cette appli).
fn marker(l: &Launch) -> Option<String> {
    l.env.iter().find(|(k, _)| k == "STRATA_APP_DATA").map(|(k, v)| format!("{k}={v}"))
}

/// Les processus (de ce compte : les autres ne se lisent pas) dont l'environnement a une entrée qui
/// commence par `prefix`.
#[cfg(target_os = "linux")]
fn marked(prefix: &str) -> Vec<libc::pid_t> {
    let me = std::process::id() as libc::pid_t;
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<libc::pid_t>().ok()) else { continue };
        if pid == me {
            continue;
        }
        let Ok(env) = std::fs::read(format!("/proc/{pid}/environ")) else { continue };
        if env.split(|b| *b == 0).any(|v| v.starts_with(prefix.as_bytes())) {
            out.push(pid);
        }
    }
    out
}

/// Arrête les processus marqués `prefix` : SIGTERM, puis SIGKILL à ceux qui restent après `grace`.
/// Rend combien il y en avait.
#[cfg(target_os = "linux")]
async fn sweep(prefix: &str, grace: Duration) -> usize {
    let found = marked(prefix);
    if found.is_empty() {
        return 0;
    }
    let signal = |sig| {
        for pid in marked(prefix) {
            // SAFETY: un signal à un processus de ce compte lancé pour une appli.
            unsafe {
                libc::kill(pid, sig);
            }
        }
    };
    if !grace.is_zero() {
        signal(libc::SIGTERM);
        let started = Instant::now();
        while started.elapsed() < grace && !marked(prefix).is_empty() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    signal(libc::SIGKILL);
    found.len()
}

#[cfg(not(target_os = "linux"))]
async fn sweep(_prefix: &str, _grace: Duration) -> usize {
    0
}

/// Au démarrage du Core : les processus des applis laissés par une exécution précédente (tuée net,
/// sans systemd pour finir le travail) — une appli, ses ffmpeg, son navigateur — sont arrêtés
/// avant que les applis soient relancées (ils tiendraient leurs ports, leurs fichiers, leur mémoire).
pub async fn reap_orphans(data_dir: &std::path::Path) {
    let prefix = format!("STRATA_APP_DATA={}/", data_dir.join("app-data").display());
    let n = sweep(&prefix, Duration::from_secs(3)).await;
    if n > 0 {
        tracing::warn!("{n} processus d'applis laissés par le lancement précédent arrêtés");
    }
}

async fn pipe(id: String, w: Arc<Watch>, from: impl AsyncRead + Unpin, src: &'static str) {
    crate::lines::each_async(from, |line| {
        w.line(src, line);
        // Gardé aussi dans le journal de Santé.
        crate::health::app_line(&id, line);
    })
    .await;
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: vec![("HELLO".into(), "bonjour".into())],
            port: 1,
            realtime: false,
        }
    }

    async fn until(f: impl Fn() -> bool) {
        for _ in 0..100 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out");
    }

    #[tokio::test]
    async fn starts_logs_and_stops() {
        let s = Supervisor::default();
        s.start("demo", sh("echo $HELLO; echo oops >&2; exec sleep 30")).await;
        until(|| s.log("demo").iter().any(|l| l.text == "bonjour") && s.log("demo").iter().any(|l| l.src == "err")).await;
        assert_eq!(s.status("demo").state, RunState::Starting, "port 1 never answers");
        assert!(s.status("demo").pid.is_some());
        assert_eq!(s.running(), ["demo"]);
        s.stop("demo").await;
        assert_eq!(s.status("demo").state, RunState::Stopped);
        assert!(s.running().is_empty());
        assert_eq!(s.log("demo").last().unwrap().text, "stopped");
    }

    /// Une appli à sorties tourne au rang du Core (nice 0), un temps réel borné ; les autres un
    /// cran dessous (nice 5).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn outputs_run_beside_the_core() {
        let probe = "echo nice=$(cut -d' ' -f19 /proc/$$/stat); grep -i 'realtime timeout' /proc/$$/limits; exec sleep 30";
        let s = Supervisor::default();
        s.start("plain", sh(probe)).await;
        s.start("live", Launch { realtime: true, ..sh(probe) }).await;
        let said = |id: &str, what: &str| s.log(id).iter().any(|l| l.text.contains(what));
        until(|| said("plain", "nice=") && said("live", "nice=") && said("live", "timeout")).await;
        assert!(said("plain", "nice=5"), "{:?}", s.log("plain"));
        assert!(said("live", "nice=0"), "{:?}", s.log("live"));
        assert!(s.log("live").iter().any(|l| l.text.contains("timeout") && l.text.contains("1000000")), "{:?}", s.log("live"));
        s.stop("plain").await;
        s.stop("live").await;
    }

    #[tokio::test]
    async fn restarts_what_stops() {
        let s = Supervisor::default();
        s.start("crash", sh("echo up; exit 3")).await;
        until(|| s.status("crash").restarts >= 1).await;
        let st = s.status("crash");
        assert_eq!(st.exit.as_deref(), Some("code 3"));
        assert!(s.log("crash").iter().any(|l| l.text.starts_with("arrêté (code 3)")));
        s.stop("crash").await;
        assert_eq!(s.status("crash").state, RunState::Stopped);
    }

    /// Arrêtée : son groupe (ses enfants) part avec elle, et ce qui l'a quitté (`setsid`) aussi.
    #[tokio::test]
    async fn stop_takes_the_children() {
        let dir = std::env::temp_dir().join(format!("strata-sup-{}", std::process::id()));
        let mark = dir.join("app-data").join("kids");
        let mut l = sh("sleep 30 & echo kid $!; setsid sleep 30 & echo away $!; exec sleep 30");
        l.env.push(("STRATA_APP_DATA".into(), mark.display().to_string()));
        let s = Supervisor::default();
        s.start("kids", l).await;
        let pid_of = |tag: &str| s.log("kids").iter().find_map(|l| l.text.strip_prefix(&format!("{tag} ")).and_then(|p| p.parse::<i32>().ok()));
        until(|| pid_of("kid").is_some() && pid_of("away").is_some()).await;
        let (kid, away) = (pid_of("kid").unwrap(), pid_of("away").unwrap());
        // Le `setsid` a eu le temps de s'exécuter.
        until(|| marked(&format!("STRATA_APP_DATA={}", mark.display())).len() >= 3).await;
        s.stop("kids").await;
        // Ni l'un ni l'autre ne tourne encore (zombies attendus par personne : morts aussi).
        let alive =
            |pid: i32| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|st| !st.rsplit_once(") ").is_some_and(|(_, r)| r.starts_with('Z')));
        until(|| !alive(kid) && !alive(away)).await;
        assert!(marked(&format!("STRATA_APP_DATA={}", mark.display())).is_empty());
        // Les orphelins d'une exécution précédente.
        let mut orphan = std::process::Command::new("/bin/sh")
            .args(["-c", "exec sleep 30"])
            .env("STRATA_APP_DATA", dir.join("app-data").join("old").display().to_string())
            .spawn()
            .unwrap();
        until(|| !marked(&format!("STRATA_APP_DATA={}/", dir.join("app-data").display())).is_empty()).await;
        reap_orphans(&dir).await;
        assert!(orphan.wait().is_ok());
        assert!(marked(&format!("STRATA_APP_DATA={}/", dir.join("app-data").display())).is_empty());
    }

    #[tokio::test]
    async fn cannot_start() {
        let s = Supervisor::default();
        s.start("ghost", Launch { program: "/nonexistent/app".into(), ..sh("") }).await;
        until(|| s.status("ghost").state == RunState::Crashed).await;
        assert!(s.status("ghost").exit.unwrap().starts_with("cannot start"));
        s.stop("ghost").await;
    }
}

/// La priorité des applis (et de leurs enfants) : un cran sous le Core. Pas celles à sorties
/// (`Launch::realtime`) : nice 0, comme le Core.
const APP_NICE: libc::c_int = 5;
/// Le temps de processeur (µs) qu'un fil temps réel d'une appli à sorties peut prendre sans
/// attendre (`RLIMIT_RTTIME`).
#[cfg(target_os = "linux")]
const RT_TIME: libc::rlim_t = 1_000_000;
/// La priorité SCHED_FIFO la plus haute pour les fils de cadence d'une appli à sorties
/// (`STRATA_RT_PRIORITY`) : sous les fils d'envoi ST 2110 du Core.
pub const APP_RT_PRIORITY: i32 = 5;

// Les capacités Linux (linux/capability.h, linux/prctl.h).
pub(crate) const PR_CAP_AMBIENT: libc::c_int = 47;
pub(crate) const PR_CAP_AMBIENT_CLEAR_ALL: libc::c_ulong = 4;
