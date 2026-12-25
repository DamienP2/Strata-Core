//! La santé du serveur (Réglages › Santé › Journal), reprise de CG :
//!
//! - **le journal sur disque** : `<données>/health/journal-<jour>.jsonl`, 30 jours, ce que le Core
//!   journalise (INFO et plus grave) et ce qu'écrivent les applis qu'il lance ;
//! - **les plantages** : `<données>/health/crashes/`, 90 jours : une panique du Core, un arrêt qu'il
//!   n'a pas fait lui-même (coupure, arrêt forcé), une appli qui s'arrête seule (avec la fin de son
//!   journal) ;
//! - **le direct** : chaque nouvelle ligne poussée aux pages ouvertes (`/api/health/live`, SSE) ;
//! - **les compteurs** : arrêts des 30 derniers jours, erreurs et avertissements du dernier jour ;
//! - **la purge** (administrateurs) : le journal, les actions (`audit`), les alertes finies
//!   (`alerts`, avec les rapports de plantage), d'avant 7 jours, 30 jours, ou tout ; notée dans les
//!   actions ;
//! - **l'export** pour le support : tout cela, et les réglages sans leurs secrets.
use std::{
    collections::HashMap,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use axum::{
    extract::{Query, State},
    http::header,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    api::{bad, blocking, internal, require, ApiResult},
    auth::CurrentUser,
    logs::now_ms,
    state::Shared,
};
use axum::{
    extract::ConnectInfo,
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
};
use std::net::SocketAddr;
use tokio::sync::broadcast;

/// Jours gardés du journal.
pub const JOURNAL_DAYS: i64 = 30;
/// Un jour de journal au plus (une appli bavarde remplirait le disque des données).
const DAY_MAX: u64 = 50 << 20;
/// Jours gardés d'un rapport de plantage.
const CRASH_DAYS: i64 = 90;
const DAY_MS: i64 = 86_400_000;

static DIR: OnceLock<PathBuf> = OnceLock::new();
static STARTED: OnceLock<i64> = OnceLock::new();
/// Le fichier du journal ouvert, et son jour.
static FILE: Mutex<Option<OpenJournal>> = Mutex::new(None);

/// Le journal du jour, écrit par blocs : vidé au plus une seconde après une ligne, tout de suite
/// pour un avertissement, une erreur ou un plantage.
struct OpenJournal {
    day: String,
    /// Ses octets (`DAY_MAX` au plus).
    size: u64,
    out: std::io::BufWriter<fs::File>,
    flushed: Instant,
}
/// Les nouvelles lignes, pour les pages ouvertes (le direct).
static LIVE: OnceLock<broadcast::Sender<Line>> = OnceLock::new();

fn live_tx() -> &'static broadcast::Sender<Line> {
    LIVE.get_or_init(|| broadcast::channel(512).0)
}

/// Le dernier démarrage suivait un arrêt inattendu.
static CRASHED_BEFORE: OnceLock<bool> = OnceLock::new();

/// Une ligne du journal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    /// ms depuis 1970.
    pub at: i64,
    /// CRASH, ERROR, WARN ou INFO.
    pub level: String,
    /// `server`, `hardware`, `apps`, `users`, `updates`, ou `app` (une appli : `target` est son id).
    pub cat: String,
    pub target: String,
    pub msg: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fields: String,
}

/// Un plantage.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crash {
    pub at: i64,
    /// `panic` (le Core), `stop` (le Core arrêté sans le vouloir), `app` (une appli arrêtée seule).
    pub kind: String,
    /// L'appli (vide : le Core).
    #[serde(default)]
    pub app: String,
    pub version: String,
    #[serde(default)]
    pub thread: String,
    pub message: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub backtrace: String,
    /// Depuis combien de temps il tournait.
    #[serde(default)]
    pub uptime_secs: i64,
    /// Le Core arrêté sans le vouloir : quand il est reparti (ms ; 0 : aussitôt).
    #[serde(default)]
    pub ended: i64,
    /// La fin du journal de l'appli.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
}

/// La partie du Core d'où vient une ligne.
pub fn category(target: &str) -> &'static str {
    let has = |s: &str| target.contains(s);
    if has("hardware") || has("decklink") || has("ndi") {
        "hardware"
    } else if has("auth") || has("sso") || has("users") || has("groups") {
        "users"
    } else if has("apps") || has("install") || has("relay") || has("supervisor") {
        "apps"
    } else if has("updates") {
        "updates"
    } else {
        "server"
    }
}

pub fn day_of(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| "unknown".into())
}

fn write_line(line: &Line, wait: bool) {
    let Some(dir) = DIR.get() else { return };
    // Une panique pendant que le fichier est tenu : ne jamais l'attendre (même fil).
    let mut guard = if wait {
        FILE.lock().unwrap_or_else(|e| e.into_inner())
    } else {
        match FILE.try_lock() {
            Ok(g) => g,
            Err(_) => return,
        }
    };
    let day = day_of(line.at);
    if guard.as_ref().is_none_or(|j| j.day != day) {
        if let Some(j) = guard.as_mut() {
            let _ = j.out.flush();
        }
        let f = fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("journal-{day}.jsonl")));
        *guard = f.ok().map(|f| OpenJournal {
            day,
            size: f.metadata().map_or(0, |m| m.len()),
            out: std::io::BufWriter::with_capacity(64 * 1024, f),
            flushed: Instant::now(),
        });
    }
    if let (Some(j), Ok(mut s)) = (guard.as_mut(), serde_json::to_string(line)) {
        // Plein pour aujourd'hui : dit une fois, puis plus rien sur le disque (le direct continue).
        let was = j.size;
        j.size += s.len() as u64 + 1;
        if was < DAY_MAX && j.size >= DAY_MAX {
            let full = Line {
                level: "WARN".into(),
                cat: "server".into(),
                target: "health".into(),
                msg: "journal plein pour aujourd'hui".into(),
                fields: String::new(),
                ..line.clone()
            };
            s = serde_json::to_string(&full).unwrap_or(s);
        }
        if was < DAY_MAX {
            let _ = writeln!(j.out, "{s}");
        }
        if line.level != "INFO" || j.flushed.elapsed() >= Duration::from_secs(1) {
            let _ = j.out.flush();
            j.flushed = Instant::now();
        }
    }
    drop(guard);
    // Le direct : seulement si une page regarde.
    let tx = live_tx();
    if tx.receiver_count() > 0 {
        let _ = tx.send(line.clone());
    }
}

/// Retire du journal les lignes d'avant `cutoff` (ms ; `None` : tout).
pub fn purge_journal(cutoff: Option<i64>) -> std::io::Result<()> {
    let Some(dir) = DIR.get() else { return Ok(()) };
    let mut guard = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(j) = guard.as_mut() {
        let _ = j.out.flush();
    }
    // Rouvert à la prochaine ligne.
    *guard = None;
    crate::audit::purge_days(dir, "journal-", cutoff)
}

/// Retire les rapports de plantage d'avant `cutoff` (ms ; `None` : tous).
pub fn purge_crashes(cutoff: Option<i64>) {
    let Some(d) = crashes_dir() else { return };
    for c in crashes().into_iter().filter(|c| cutoff.is_none_or(|x| c.at.max(c.ended) < x)) {
        let _ = fs::remove_file(d.join(crash_file(&c)));
    }
}

/// Vide le journal (une ligne d'information restée dans le tampon).
pub fn flush_journal() {
    if let Ok(mut g) = FILE.try_lock() {
        if let Some(j) = g.as_mut() {
            let _ = j.out.flush();
            j.flushed = Instant::now();
        }
    }
}

/// Garde une ligne du Core (INFO ou plus grave) : appelé par l'anneau (`logs::Ring`).
pub fn record(e: &crate::logs::Entry) {
    if matches!(e.level, "DEBUG" | "TRACE") {
        return;
    }
    write_line(
        &Line {
            at: e.at,
            level: e.level.to_string(),
            cat: category(&e.target).to_string(),
            target: e.target.clone(),
            msg: e.message.clone(),
            fields: e.fields.clone(),
        },
        true,
    );
}

/// Le niveau d'une ligne écrite par une appli, d'après ce qu'elle dit.
fn app_level(text: &str) -> &'static str {
    let head: String = text.chars().take(64).collect::<String>().to_ascii_uppercase();
    if head.contains("ERROR") || head.contains("PANIC") || head.contains("FATAL") {
        "ERROR"
    } else if head.contains("WARN") {
        "WARN"
    } else {
        "INFO"
    }
}

/// Garde une ligne écrite par une appli (sa sortie standard ou d'erreur).
pub fn app_line(app: &str, text: &str) {
    write_line(&Line { at: now_ms(), level: app_level(text).into(), cat: "app".into(), target: app.into(), msg: text.into(), fields: String::new() }, true);
}

fn crashes_dir() -> Option<PathBuf> {
    DIR.get().map(|d| d.join("crashes"))
}

/// Garde-fou des rapports de plantage : (endroit → dernier rapport), et les rapports de l'heure.
type CrashSeen = (HashMap<String, Instant>, Vec<Instant>);

fn crash_allowed(place: &str) -> bool {
    static SEEN: Mutex<Option<CrashSeen>> = Mutex::new(None);
    // Dans le crochet de panique : jamais bloquer (une panique sous ce verrou).
    let Ok(mut g) = SEEN.try_lock() else { return false };
    let (by_place, hour) = g.get_or_insert_with(Default::default);
    let now = Instant::now();
    hour.retain(|t| now.duration_since(*t) < Duration::from_secs(3600));
    if hour.len() >= 20 || by_place.get(place).is_some_and(|t| now.duration_since(*t) < Duration::from_secs(60)) {
        return false;
    }
    hour.push(now);
    by_place.insert(place.to_string(), now);
    true
}

fn crash_file(c: &Crash) -> String {
    if c.app.is_empty() {
        format!("{}-{}.json", c.at, c.kind)
    } else {
        format!("{}-app-{}.json", c.at, c.app)
    }
}

fn save_crash(c: &Crash) {
    let Some(dir) = crashes_dir() else { return };
    let _ = fs::create_dir_all(&dir);
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = fs::write(dir.join(crash_file(c)), s);
    }
    let msg = match c.kind.as_str() {
        "panic" => format!("panique : {} · {}", c.message, c.location),
        "app" => format!("{} s'est arrêtée seule ({})", c.app, c.message),
        "stop" => "arrêt inattendu (coupure, arrêt forcé ou plantage)".to_string(),
        _ => c.message.clone(),
    };
    let (cat, target) = if c.app.is_empty() { ("server", "crash") } else { ("app", c.app.as_str()) };
    write_line(&Line { at: c.at, level: "CRASH".into(), cat: cat.into(), target: target.into(), msg, fields: String::new() }, false);
}

/// Une appli s'est arrêtée seule : son rapport, avec la fin de son journal.
pub fn app_crash(app: &str, version: &str, how: &str, uptime_secs: i64, log: Vec<String>) {
    save_crash(&Crash {
        at: now_ms(),
        kind: "app".into(),
        app: app.into(),
        version: version.into(),
        thread: String::new(),
        message: how.into(),
        location: String::new(),
        backtrace: String::new(),
        uptime_secs,
        log,
        ended: 0,
    });
}

/// Les rapports gardés, les plus récents d'abord.
pub fn crashes() -> Vec<Crash> {
    let Some(dir) = crashes_dir() else { return Vec::new() };
    let mut out: Vec<Crash> =
        fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok()).collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.at));
    out
}

/// Le Core a démarré après un arrêt qu'il n'avait pas fait lui-même.
pub fn crashed_before() -> bool {
    CRASHED_BEFORE.get().copied().unwrap_or(false)
}

pub fn uptime_secs() -> i64 {
    STARTED.get().map_or(0, |s| (now_ms() - s) / 1000)
}

/// La marque d'un Core en marche : retirée par un arrêt qu'il fait lui-même.
#[derive(Serialize, Deserialize)]
struct Running {
    started: i64,
    /// Dernier signe de vie.
    beat: i64,
    #[serde(default)]
    pid: u32,
}

/// Un autre processus `pid` tourne.
fn alive(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    // SAFETY: le signal 0 ne fait que vérifier que le processus existe.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn marker() -> Option<PathBuf> {
    DIR.get().map(|d| d.join("running.json"))
}

fn beat() {
    if let (Some(m), Some(started)) = (marker(), STARTED.get()) {
        let r = Running { started: *started, beat: now_ms(), pid: std::process::id() };
        if let Ok(s) = serde_json::to_string(&r) {
            let _ = fs::write(m, s);
        }
    }
}

/// Retire ce qui a passé son temps.
fn purge() {
    let Some(dir) = DIR.get() else { return };
    let now = now_ms();
    let old_day = day_of(now - JOURNAL_DAYS * DAY_MS);
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(day) = name.strip_prefix("journal-").and_then(|n| n.strip_suffix(".jsonl")) {
            if day < old_day.as_str() {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    if let Some(d) = crashes_dir() {
        for c in crashes().into_iter().filter(|c| c.at < now - CRASH_DAYS * DAY_MS) {
            let _ = fs::remove_file(d.join(crash_file(&c)));
        }
    }
}

/// Ouvre le journal dans `<données>/health` : note un arrêt que le Core précédent n'a pas fait
/// lui-même, garde ce qui a été journalisé jusque-là, surveille les paniques.
pub fn start(data_dir: &Path) {
    let dir = data_dir.join("health");
    let _ = fs::create_dir_all(dir.join("crashes"));
    if DIR.set(dir).is_err() {
        return;
    }
    let started = now_ms();
    let _ = STARTED.set(started);
    // Le Core précédent ne s'est pas arrêté lui-même, et aucune panique ne dit pourquoi. Un Core
    // encore en train de s'arrêter (redémarrage, mise à jour) est attendu : il retire sa marque.
    let read = || marker().and_then(|m| fs::read_to_string(m).ok()).and_then(|s| serde_json::from_str::<Running>(&s).ok());
    let mut last = read();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while let Some(prev) = &last {
        if !alive(prev.pid) || std::time::Instant::now() > until {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        last = read();
    }
    let mut crashed = false;
    if let Some(prev) = last.filter(|p| !alive(p.pid)) {
        crashed = true;
        if !crashes().iter().any(|c| c.at >= prev.started && c.app.is_empty()) {
            save_crash(&Crash {
                at: prev.beat,
                kind: "stop".into(),
                app: String::new(),
                version: String::new(),
                thread: String::new(),
                message: "unexpected stop (power cut, forced stop or crash)".into(),
                location: String::new(),
                backtrace: String::new(),
                uptime_secs: (prev.beat - prev.started) / 1000,
                log: Vec::new(),
                ended: started,
            });
        }
    }
    let _ = CRASHED_BEFORE.set(crashed);
    beat();
    // Ce qui a été journalisé avant que le journal ait son dossier.
    for e in crate::logs::since(0, Some("info"), 5000).0 {
        record(&e);
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Au plus un rapport par endroit et par minute, et 20 par heure : une panique répétée
        // (requête en boucle) ne remplit pas le disque.
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        if !crash_allowed(&place) {
            prev(info);
            return;
        }
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into());
        save_crash(&Crash {
            at: now_ms(),
            kind: "panic".into(),
            app: String::new(),
            version: strata_core::VERSION.into(),
            thread: std::thread::current().name().unwrap_or("?").to_string(),
            message,
            location: info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default(),
            backtrace: std::backtrace::Backtrace::force_capture().to_string(),
            uptime_secs: uptime_secs(),
            log: Vec::new(),
            ended: 0,
        });
        prev(info);
    }));
    purge();
    std::thread::Builder::new()
        .name("health".into())
        .spawn(|| {
            let mut n = 0u32;
            loop {
                // Le journal vidé chaque seconde ; le battement toutes les 30 s.
                std::thread::sleep(Duration::from_secs(1));
                flush_journal();
                n += 1;
                if n.is_multiple_of(30) {
                    beat();
                }
                if n.is_multiple_of(30 * 720) {
                    purge();
                }
            }
        })
        .ok();
}

/// Un arrêt que le Core fait lui-même (arrêt, redémarrage, mise à jour) : pas un plantage.
pub fn stopped() {
    flush_journal();
    if let Some(m) = marker() {
        let _ = fs::remove_file(m);
    }
}

// ---------- Lire ----------

/// Les lignes des `days` derniers jours, les plus récentes d'abord, avant `before`.
pub fn read_journal(days: i64, before: Option<i64>, keep: impl Fn(&Line) -> bool, limit: usize) -> Vec<Line> {
    let Some(dir) = DIR.get() else { return Vec::new() };
    let from = now_ms() - days * DAY_MS;
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            Some((n.strip_prefix("journal-")?.strip_suffix(".jsonl")?.to_string(), e.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let first_day = day_of(from);
    let mut out = Vec::new();
    for (day, path) in files {
        if day < first_day {
            break;
        }
        let Ok(text) = fs::read_to_string(path) else { continue };
        let mut lines: Vec<Line> =
            text.lines().filter_map(|l| serde_json::from_str::<Line>(l).ok()).filter(|l| l.at >= from && before.is_none_or(|b| l.at < b) && keep(l)).collect();
        lines.reverse();
        out.extend(lines);
        if out.len() >= limit {
            out.truncate(limit);
            break;
        }
    }
    out
}

fn rank(level: &str) -> u8 {
    match level {
        "CRASH" => 0,
        "ERROR" => 1,
        "WARN" => 2,
        _ => 3,
    }
}

#[derive(Deserialize)]
struct JournalQuery {
    /// crash, error, warn ou info : ce niveau et plus grave.
    #[serde(default)]
    level: Option<String>,
    /// Ces niveaux seulement (« CRASH,ERROR »), à la place de `level`.
    #[serde(default)]
    levels: Option<String>,
    #[serde(default)]
    days: Option<i64>,
    /// `server`, `hardware`… ou `app:<id>`.
    #[serde(default)]
    cat: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    before: Option<i64>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn journal(CurrentUser(me): CurrentUser, Query(q): Query<JournalQuery>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let max = rank(&q.level.as_deref().unwrap_or("info").to_ascii_uppercase());
    let only: Option<Vec<String>> = q.levels.as_deref().filter(|l| !l.is_empty()).map(|l| l.split(',').map(|x| x.trim().to_ascii_uppercase()).collect());
    let days = q.days.unwrap_or(1).clamp(1, JOURNAL_DAYS);
    let limit = q.limit.unwrap_or(300).min(2000);
    let needle = q.q.unwrap_or_default().to_lowercase();
    let cat = q.cat.filter(|c| !c.is_empty() && c != "all");
    let lines = blocking(move || {
        read_journal(
            days,
            q.before,
            |l| {
                let in_cat = match cat.as_deref() {
                    None => true,
                    Some(c) => match c.strip_prefix("app:") {
                        Some(id) => l.cat == "app" && l.target == id,
                        None => l.cat == c,
                    },
                };
                let level_ok = match &only {
                    Some(o) => o.contains(&l.level),
                    None => rank(&l.level) <= max,
                };
                level_ok
                    && in_cat
                    && (needle.is_empty() || l.msg.to_lowercase().contains(&needle) || l.fields.to_lowercase().contains(&needle) || l.target.contains(&needle))
            },
            limit + 1,
        )
    })
    .await?;
    let more = lines.len() > limit;
    Ok(Json(json!({ "lines": &lines[..lines.len().min(limit)], "more": more })))
}

/// Le direct : chaque nouvelle ligne du journal, poussée (SSE) tant que la page est ouverte.
async fn live(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let rx = live_tx().subscribe();
    let closed = s.revs.closing();
    let stream = futures_util::stream::unfold((rx, closed), |(mut rx, mut closed)| async move {
        loop {
            if *closed.borrow() {
                return None;
            }
            let e = tokio::select! {
                m = rx.recv() => match m {
                    Ok(l) => Event::default().data(serde_json::to_string(&l).unwrap_or_default()),
                    // Trop de lignes d'un coup : la page relit le journal.
                    Err(broadcast::error::RecvError::Lagged(_)) => Event::default().event("lagged").data("{}"),
                    Err(broadcast::error::RecvError::Closed) => return None,
                },
                _ = closed.changed() => continue,
            };
            return Some((Ok::<_, std::convert::Infallible>(e), (rx, closed)));
        }
    });
    let mut res = Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response();
    res.headers_mut().insert("x-accel-buffering", axum::http::HeaderValue::from_static("no"));
    res.headers_mut().insert("cache-control", axum::http::HeaderValue::from_static("no-cache"));
    Ok(res)
}

/// Jusqu'à quand les plantages ont été vus.
fn seen_at() -> i64 {
    DIR.get()
        .and_then(|d| fs::read_to_string(d.join("seen.json")).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("crashesSeenAt").and_then(|x| x.as_i64()))
        .unwrap_or(0)
}

/// Les compteurs de la page : arrêts des 30 derniers jours, erreurs et avertissements du dernier jour.
async fn summary(CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let v = blocking(|| {
        let now = now_ms();
        let crashes = crashes();
        let month: Vec<&Crash> = crashes.iter().filter(|c| c.at >= now - JOURNAL_DAYS * DAY_MS).collect();
        let day = read_journal(1, None, |l| (l.level == "ERROR" || l.level == "WARN") && l.at >= now - DAY_MS, 1_000_000);
        let seen = seen_at();
        json!({
            "version": strata_core::VERSION,
            "startedAt": STARTED.get(),
            "uptimeSecs": uptime_secs(),
            "crashes": month.len(),
            "lastCrash": month.first().map(|c| c.at),
            "unseenCrash": month.iter().any(|c| c.at > seen),
            "errors": day.iter().filter(|l| l.level == "ERROR").count(),
            "warnings": day.iter().filter(|l| l.level == "WARN").count(),
        })
    })
    .await?;
    Ok(Json(v))
}

/// Les plantages jusqu'ici ont été vus.
async fn seen(CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if let Some(d) = DIR.get() {
        fs::write(d.join("seen.json"), json!({ "crashesSeenAt": now_ms() }).to_string()).map_err(internal)?;
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------- La purge ----------

#[derive(Deserialize)]
struct PurgeBody {
    /// `journal`, `actions`, `alerts` (les alertes finies et les arrêts inattendus).
    what: Vec<String>,
    /// Ce qui a plus de ce nombre de jours ; absent : tout.
    #[serde(default)]
    days: Option<i64>,
}

/// Purge ce qui est demandé, puis le note dans les actions (après : la purge des actions la garde).
pub fn purge_what(s: &crate::state::AppState, what: &[String], days: Option<i64>) -> Result<(), String> {
    let cutoff = days.map(|d| now_ms() - d * DAY_MS);
    if what.iter().any(|w| w == "journal") {
        purge_journal(cutoff).map_err(|e| format!("cannot purge the journal: {e}"))?;
        s.revs.bump("journal");
    }
    if what.iter().any(|w| w == "actions") {
        crate::audit::purge_days(&s.data_dir.join("health"), "actions-", cutoff).map_err(|e| format!("cannot purge the actions: {e}"))?;
    }
    if what.iter().any(|w| w == "alerts") {
        s.alerts.purge_history(cutoff).map_err(|e| format!("cannot purge the alerts: {e}"))?;
        purge_crashes(cutoff);
        s.revs.bump("alerts");
    }
    Ok(())
}

async fn purge_route(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    CurrentUser(me): CurrentUser,
    Json(b): Json<PurgeBody>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let mut what: Vec<String> = ["journal", "actions", "alerts"].iter().filter(|w| b.what.iter().any(|x| x == *w)).map(|w| w.to_string()).collect();
    what.dedup();
    if what.is_empty() {
        return Err(bad("choose what to purge"));
    }
    if b.days.is_some_and(|d| !(1..=3650).contains(&d)) {
        return Err(bad("the period is 1 to 3650 days"));
    }
    let s2 = s.clone();
    let (w2, days) = (what.clone(), b.days);
    blocking(move || purge_what(&s2, &w2, days)).await?.map_err(internal)?;
    tracing::info!("{} a purgé {} ({})", me.username, what.join(", "), days.map_or("tout".to_string(), |d| format!("d'avant {d} jours")));
    let ip = crate::guard::client_ip(peer, &headers).to_string();
    crate::audit::record(
        &s,
        crate::audit::Entry {
            user: me.id.clone(),
            name: me.name().to_string(),
            ip,
            page: crate::audit::page_of(&headers),
            domain: "health".into(),
            action: "Purged".into(),
            object: what.join(","),
            detail: days.map_or("all".to_string(), |d| d.to_string()),
            ..Default::default()
        },
    );
    Ok(Json(json!({ "ok": true })))
}

// ---------- L'export pour le support ----------

/// Les réglages sans leurs secrets (mots de passe, clés, jetons).
pub fn redact(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                let k = k.to_ascii_lowercase();
                if ["password", "secret", "token", "apikey", "api_key", "key", "pass", "hash", "webhook", "url"].iter().any(|s| k == *s || k.ends_with(s))
                    && x.is_string()
                {
                    *x = Value::String("•••".into());
                } else {
                    redact(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact),
        _ => {}
    }
}

fn add(t: &mut tar::Builder<flate2::write::GzEncoder<Vec<u8>>>, name: &str, bytes: &[u8]) -> Result<(), String> {
    let mut h = tar::Header::new_gnu();
    h.set_size(bytes.len() as u64);
    h.set_mode(0o644);
    h.set_mtime((now_ms() / 1000) as u64);
    h.set_cksum();
    t.append_data(&mut h, name, bytes).map_err(|e| e.to_string())
}

pub fn archive(data_dir: &Path, system: &str) -> Result<Vec<u8>, String> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut t = tar::Builder::new(gz);
    add(&mut t, "system.txt", system.as_bytes())?;
    if let Some(dir) = DIR.get() {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let folder = if n.starts_with("journal-") {
                "journal"
            } else if n.starts_with("actions-") || n == "alerts-history.jsonl" {
                "actions"
            } else {
                continue;
            };
            if let Ok(b) = fs::read(e.path()) {
                add(&mut t, &format!("{folder}/{n}"), &b)?;
            }
        }
    }
    for c in crashes() {
        add(&mut t, &format!("crashes/{}", crash_file(&c)), serde_json::to_string_pretty(&c).unwrap_or_default().as_bytes())?;
    }
    // Les réglages, sans secrets (pas les comptes ni les sessions).
    for f in ["config.json", "hardware.json", "apps.json", "groups.json", "alerts.json"] {
        if let Some(mut v) = fs::read_to_string(data_dir.join(f)).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
            redact(&mut v);
            add(&mut t, &format!("settings/{f}"), serde_json::to_string_pretty(&v).unwrap_or_default().as_bytes())?;
        }
    }
    let gz = t.into_inner().map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}

/// Tout ce dont le support a besoin.
async fn export(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<impl IntoResponse> {
    require(me.admin)?;
    let s2 = s.clone();
    let bytes = blocking(move || {
        let system = crate::resources::system_text(&s2);
        archive(&s2.data_dir, &system)
    })
    .await?
    .map_err(internal)?;
    let name = format!("strata-health-{}.tar.gz", day_of(now_ms()));
    Ok(([(header::CONTENT_TYPE, "application/gzip".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))], bytes))
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/health/summary", get(summary))
        .route("/api/health/journal", get(journal))
        .route("/api/health/seen", post(seen))
        .route("/api/health/live", get(live))
        .route("/api/health/purge", post(purge_route))
        .route("/api/health/export", get(export))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_an_unexpected_stop_and_an_app_crash_are_kept() {
        let dir = std::env::temp_dir().join(format!("strata-health-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // Le Core précédent a laissé sa marque : il ne s'est pas arrêté lui-même.
        fs::create_dir_all(dir.join("health")).unwrap();
        let beat_at = now_ms() - 60_000;
        fs::write(dir.join("health/running.json"), json!({ "started": beat_at - 60_000, "beat": beat_at }).to_string()).unwrap();
        start(&dir);
        assert!(crashed_before());
        let r = std::panic::catch_unwind(|| panic!("boom in a test"));
        assert!(r.is_err());
        app_crash("livecut", "0.3.0", "code 3", 12, vec!["ERROR no input".into()]);
        app_line("livecut", "2026-11-27T12:00:00Z ERROR livecut: cannot open the input");
        let c = crashes();
        assert!(c.iter().any(|c| c.kind == "panic" && c.message == "boom in a test" && c.location.contains("health.rs")));
        assert!(c.iter().any(|c| c.kind == "stop" && c.at == beat_at && c.uptime_secs == 60));
        assert!(c.iter().any(|c| c.kind == "app" && c.app == "livecut" && c.log == ["ERROR no input"]));
        let lines = read_journal(JOURNAL_DAYS, None, |l| l.level == "CRASH", 10);
        assert!(lines.iter().any(|l| l.msg.contains("boom in a test")));
        assert!(lines.iter().any(|l| l.msg == "livecut s'est arrêtée seule (code 3)"));
        let app = read_journal(1, None, |l| l.cat == "app" && l.level == "ERROR", 10);
        assert_eq!(app[0].target, "livecut");
        stopped();
        assert!(!dir.join("health/running.json").exists());
        let bytes = archive(&dir, "test").unwrap();
        assert!(bytes.len() > 100);
        // La purge : ce qui a plus de 30 jours ne touche pas à aujourd'hui ; tout, si.
        purge_journal(Some(now_ms() - 30 * DAY_MS)).unwrap();
        assert!(!read_journal(1, None, |l| l.cat == "app", 10).is_empty());
        purge_journal(None).unwrap();
        assert!(read_journal(JOURNAL_DAYS, None, |_| true, 10).is_empty());
        purge_crashes(None);
        assert!(crashes().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lines_are_sorted_and_secrets_hidden() {
        assert_eq!(category("strata_core_server::hardware::capture"), "hardware");
        assert_eq!(category("strata_core_server::supervisor"), "apps");
        assert_eq!(category("strata_core_server::tls"), "server");
        assert_eq!(app_level("2026-11-27 WARN low disk"), "WARN");
        assert_eq!(app_level("listening on 127.0.0.1:8101"), "INFO");
        let mut v = json!({ "smtp": { "smtpPassword": "x", "host": "h" }, "sso": {"clientSecret": "s"}, "keyer": 2 });
        redact(&mut v);
        assert_eq!(v["smtp"]["smtpPassword"], "•••");
        assert_eq!(v["smtp"]["host"], "h");
        assert_eq!(v["sso"]["clientSecret"], "•••");
        assert_eq!(v["keyer"], 2);
    }

    /// Les lignes du Core dans le journal (Journal › Direct) sont en français, comme les actions.
    #[test]
    fn the_journal_speaks_french() {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let english = ["by", "the", "of", "from", "cannot", "signed", "capturing", "stopped", "started", "changed", "failed"];
        let mut found = Vec::new();
        for f in files {
            let text = fs::read_to_string(&f).unwrap();
            for mac in ["tracing::info!(", "tracing::warn!(", "tracing::error!("] {
                for (at, _) in text.match_indices(mac) {
                    let rest = &text[at + mac.len()..];
                    let Some(start) = rest.find('"') else { continue };
                    let lit: String = rest[start + 1..].chars().take_while(|c| *c != '"').collect();
                    // Sans ce qui est remplacé (`{e}`, `{}`).
                    let mut plain = String::new();
                    let mut depth = 0;
                    for c in lit.chars() {
                        match c {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ if depth == 0 => plain.push(c),
                            _ => {}
                        }
                    }
                    if plain.split(|c: char| !c.is_alphabetic()).any(|w| english.contains(&w)) {
                        found.push(format!("{}: {lit}", f.display()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "in English: {found:#?}");
    }
}
