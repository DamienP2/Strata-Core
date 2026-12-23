//! Les alertes (Réglages › Santé › Alertes), reprises de Cut : ce qui va mal, dit hors du serveur
//! par un webhook (Slack, Teams, Discord, Mattermost, ou tout service qui lit du JSON) et par
//! e-mail, puis dit de nouveau quand c'est fini.
//!
//! Toutes les 5 s, le Core regarde : disques, serveurs de stockage et espaces des applis qui se
//! remplissent (`fullness` : attention, critique, et l'arrêt des enregistrements qui y écrivent,
//! demandé aux applis par le `full` de leurs espaces), mémoire et processeurs saturés, un
//! redémarrage nécessaire (pilote NVIDIA, noyau), une
//! appli active qui ne tourne plus, une carte DeckLink réglée qui n'est plus vue (après une mise à
//! jour du noyau, par exemple), une REF perdue, une entrée SDI sans signal, l'heure qui ne suit plus
//! le PTP, un redémarrage après un arrêt inattendu, et les alertes que les applis déclarent.
//! Un problème est dit quand il a duré `delay_secs` (un évènement ponctuel, tout de suite).
//!
//! Chaque problème fini est gardé (`<données>/health/alerts-history.jsonl`, 5000 au plus) :
//! Santé › Journal › Alertes montre ensemble ceux en cours, ceux finis et les arrêts inattendus
//! du Core et des applis (`health::crashes`).
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use arc_swap::ArcSwap;
use axum::{
    extract::{ConnectInfo, State},
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::SocketAddr;

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{CurrentUser, MaybeUser},
    guard,
    hardware::{self, HardwareConfig},
    logs::now_ms,
    sso::MASK,
    state::{AppState, Shared},
};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AlertSettings {
    pub enabled: bool,
    /// La langue des messages : `fr` ou `en`.
    pub language: String,
    /// Chaque canal s'allume à part.
    pub webhook_enabled: bool,
    pub email_enabled: bool,
    /// Les traps SNMP, vers les destinations de Santé › SNMP.
    pub snmp_traps: bool,
    /// Reçoit un message JSON (`text` et `content` : ce qu'affichent les messageries).
    pub webhook: String,
    /// Destinataires, séparés par des virgules.
    pub email_to: String,
    pub smtp_host: String,
    pub smtp_port: u16,
    /// `starttls`, `tls` (dès le premier octet) ou `none`.
    pub smtp_security: String,
    pub smtp_user: String,
    pub smtp_password: String,
    pub smtp_from: String,
    /// Un problème est dit quand il a duré ce temps (s).
    pub delay_secs: u32,
    /// Ce qui est dit.
    pub system: bool,
    pub apps: bool,
    pub hardware: bool,
    pub clock: bool,
    pub restart: bool,
    /// Le remplissage des disques, des serveurs de stockage et des espaces (de leur limite), en % :
    /// un seuil d'attention, un seuil critique.
    pub disk_warn: u8,
    pub disk_critical: u8,
    /// Arrêter les enregistrements des applis sur un disque (ou un serveur de stockage) rempli à
    /// `disk_stop` %, ou qui n'a plus que `disk_stop_gb` Go libres (le premier atteint).
    pub stop_recordings: bool,
    pub disk_stop: u8,
    pub disk_stop_gb: u32,
}

impl Default for AlertSettings {
    fn default() -> Self {
        AlertSettings {
            enabled: false,
            language: "fr".into(),
            webhook_enabled: true,
            email_enabled: true,
            snmp_traps: true,
            webhook: String::new(),
            email_to: String::new(),
            smtp_host: String::new(),
            smtp_port: 587,
            smtp_security: "starttls".into(),
            smtp_user: String::new(),
            smtp_password: String::new(),
            smtp_from: String::new(),
            delay_secs: 30,
            system: true,
            apps: true,
            hardware: true,
            clock: true,
            restart: true,
            disk_warn: 80,
            disk_critical: 90,
            stop_recordings: true,
            disk_stop: 97,
            disk_stop_gb: 3,
        }
    }
}

fn recipients(list: &str) -> Vec<String> {
    list.split([',', ';', ' ', '\n']).map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect()
}

/// Ressemble à une adresse, et rien qui puisse casser une commande SMTP.
fn plausible(a: &str) -> bool {
    a.chars().all(|c| !c.is_whitespace() && !c.is_control() && c != '<' && c != '>') && a.split_once('@').is_some_and(|(u, d)| !u.is_empty() && d.contains('.'))
}

impl AlertSettings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("alerts.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        std::fs::read_to_string(Self::path(data_dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn check(&mut self) -> Result<(), String> {
        for s in [&mut self.webhook, &mut self.email_to, &mut self.smtp_host, &mut self.smtp_user, &mut self.smtp_from] {
            *s = s.trim().to_string();
        }
        if self.language != "en" {
            self.language = "fr".into();
        }
        if !self.webhook.is_empty() && !(self.webhook.starts_with("https://") || self.webhook.starts_with("http://")) {
            return Err("the webhook address starts with https://".into());
        }
        if !["starttls", "tls", "none"].contains(&self.smtp_security.as_str()) {
            return Err("the mail server's security is starttls, tls or none".into());
        }
        if self.email_enabled && !self.email_to.is_empty() {
            if self.smtp_host.is_empty() || self.smtp_from.is_empty() {
                return Err("give the mail server and the sender's address".into());
            }
            if self.smtp_port == 0 {
                return Err("give the mail server's port".into());
            }
            if recipients(&self.email_to).iter().chain(std::iter::once(&self.smtp_from)).any(|a| !plausible(a)) {
                return Err("an e-mail address is not valid".into());
            }
        }
        if !(5..=3600).contains(&self.delay_secs) {
            return Err("the delay before an alert is 5 to 3600 s".into());
        }
        if !(1..=99).contains(&self.disk_warn) || self.disk_critical <= self.disk_warn || self.disk_critical > 99 {
            return Err("the thresholds go up: warning, then critical (1 to 99 %)".into());
        }
        if self.stop_recordings && (self.disk_stop <= self.disk_critical || self.disk_stop > 99) {
            return Err("the recordings stop above the critical threshold (up to 99 %)".into());
        }
        if self.disk_stop_gb > 100_000 {
            return Err("the space kept free is 100000 GB at most".into());
        }
        Ok(())
    }

    fn fr(&self) -> bool {
        self.language != "en"
    }

    /// Pour le navigateur : le mot de passe masqué.
    fn masked(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if !self.smtp_password.is_empty() {
            v["smtpPassword"] = json!(MASK);
        }
        v
    }
}

/// Un problème vu maintenant.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Un par chose (`disk:/`, `app:livecut`, `card:7b10a04e`…).
    pub key: String,
    /// `system`, `apps`, `hardware`, `clock`, `restart`, `app`.
    pub event: &'static str,
    /// `error` ou `warn`.
    pub level: &'static str,
    pub since: i64,
    pub text: String,
    #[serde(skip)]
    over: String,
    /// Ponctuel : dit tout de suite, une fois.
    #[serde(skip)]
    once: bool,
    /// Déjà dit.
    pub told: bool,
}

/// Un message envoyé, et comment.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub at: i64,
    /// `problem`, `ok` ou `info`.
    pub level: &'static str,
    pub text: String,
    /// Par canal : vide si bien envoyé, sinon pourquoi.
    pub results: Vec<(String, Option<String>)>,
}

/// Une alerte déclarée par une appli.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Declared {
    app: String,
    key: String,
    #[serde(default = "yes")]
    active: bool,
    #[serde(default)]
    text: String,
    #[serde(default)]
    over: String,
}

/// Une alerte d'appli : depuis quand, son texte, celui de sa fin.
type DeclaredState = (i64, String, String);

fn yes() -> bool {
    true
}

/// L'état des alertes.
pub struct Alerts {
    pub settings: ArcSwap<AlertSettings>,
    /// Les problèmes vus au dernier tour.
    active: Mutex<Vec<Problem>>,
    /// Les derniers messages.
    recent: Mutex<VecDeque<Sent>>,
    /// Les alertes des applis : (appli, clé) → (depuis, texte, fin).
    declared: Mutex<HashMap<(String, String), DeclaredState>>,
    /// Depuis quand chaque appli active ne tourne plus.
    down: Mutex<HashMap<String, i64>>,
    restart_told: Mutex<bool>,
    /// Le niveau de remplissage de chaque disque, serveur de stockage et espace limité
    /// (`disk:<mount>`, `store:<id>`, `limit:<appli>:<espace>`).
    levels: Mutex<HashMap<String, crate::fullness::Level>>,
    /// Les espaces pleins (seuil d'arrêt), et quand l'appli a été prévenue pour la dernière fois.
    full: Mutex<HashMap<(String, String), i64>>,
    /// Les problèmes finis.
    history: PathBuf,
    history_write: Mutex<()>,
}

/// Un problème fini.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ended {
    pub key: String,
    pub event: String,
    pub level: String,
    pub text: String,
    pub since: i64,
    pub end: i64,
}

/// Problèmes finis gardés au plus.
const HISTORY_KEEP: usize = 5000;

/// La gravité d'un problème : ce qui ne marche plus est une erreur, le reste un avertissement.
fn level_of(key: &str, event: &str) -> &'static str {
    let kind = key.split(':').next().unwrap_or("");
    match (event, kind) {
        ("apps" | "restart", _) => "error",
        ("hardware", "card" | "media-link" | "media-mtl" | "net-role" | "input" | "stream-in" | "stream-out")
        | ("system", "space" | "full-critical" | "rec-stop") => "error",
        _ => "warn",
    }
}

impl Alerts {
    pub fn new(data_dir: &Path) -> Self {
        Alerts {
            settings: ArcSwap::from_pointee(AlertSettings::load(data_dir)),
            active: Mutex::default(),
            recent: Mutex::default(),
            declared: Mutex::default(),
            down: Mutex::default(),
            restart_told: Mutex::new(false),
            levels: Mutex::default(),
            full: Mutex::default(),
            history: data_dir.join("health").join("alerts-history.jsonl"),
            history_write: Mutex::new(()),
        }
    }

    /// Les problèmes finis, les plus récents d'abord.
    pub fn history(&self) -> Vec<Ended> {
        let text = std::fs::read_to_string(&self.history).unwrap_or_default();
        let mut v: Vec<Ended> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        v.reverse();
        v
    }

    /// Garde des problèmes finis (au plus `HISTORY_KEEP`, les plus anciens partent).
    fn keep_ended(&self, ended: &[Ended]) {
        if ended.is_empty() {
            return;
        }
        let _one = self.history_write.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = self.history.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.history) {
            for e in ended {
                if let Ok(l) = serde_json::to_string(e) {
                    let _ = writeln!(f, "{l}");
                }
            }
        }
        let text = std::fs::read_to_string(&self.history).unwrap_or_default();
        let n = text.lines().count();
        if n > HISTORY_KEEP + 500 {
            let kept: String = text.lines().skip(n - HISTORY_KEEP).map(|l| format!("{l}\n")).collect();
            let _ = strata_core::files::write_atomic(&self.history, kept.as_bytes(), false);
        }
    }

    /// Retire les problèmes finis avant `cutoff` (ms ; `None` : tous).
    pub fn purge_history(&self, cutoff: Option<i64>) -> std::io::Result<()> {
        let _one = self.history_write.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = cutoff else {
            return match std::fs::remove_file(&self.history) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        };
        let text = std::fs::read_to_string(&self.history).unwrap_or_default();
        let kept: String = text.lines().filter(|l| serde_json::from_str::<Ended>(l).is_ok_and(|e| e.end >= c)).map(|l| format!("{l}\n")).collect();
        strata_core::files::write_atomic(&self.history, kept.as_bytes(), false)
    }

    pub fn active(&self) -> Vec<Problem> {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// L'espace est plein (seuil d'arrêt) : l'appli n'y écrit plus.
    pub fn is_full(&self, app: &str, space: &str) -> bool {
        self.full.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(app.to_string(), space.to_string()))
    }
}

// ---------- Ce qui va mal ----------

/// Un port média au-delà de cette charge (en % du lien) est signalé.
const HEADROOM_PERCENT: f64 = hardware::capacity::HEADROOM * 100.0;

/// Les problèmes vus maintenant (bloquant : lit le matériel et l'horloge).
fn look(s: &AppState) -> Vec<Problem> {
    let a = s.alerts.settings.load_full();
    let fr = a.fr();
    let say = |f: String, e: String| if fr { f } else { e };
    let now = now_ms();
    let mut out: Vec<Problem> = Vec::new();
    let mut push = |key: String, event: &'static str, since: i64, once: bool, text: String, over: String| {
        let level = level_of(&key, event);
        out.push(Problem { key, event, level, since, text, over, once, told: false })
    };
    // Le remplissage, regardé même sans alertes : l'arrêt des enregistrements n'en dépend pas.
    let (filling, stopped) = fill(s, &a);

    if a.system {
        if let Some(r) = s.resources.now() {
            let mem = if r.mem_total > 0 { r.mem_used as f64 / r.mem_total as f64 * 100.0 } else { 0.0 };
            if mem >= 95.0 {
                push(
                    "memory".into(),
                    "system",
                    now,
                    false,
                    say(format!("Mémoire presque pleine : {mem:.0} %"), format!("Memory almost full: {mem:.0} %")),
                    say("La mémoire a de nouveau de la place".into(), "Memory has room again".into()),
                );
            }
            if r.cpu >= 95.0 {
                push(
                    "cpu".into(),
                    "system",
                    now,
                    false,
                    say(format!("Processeurs saturés : {:.0} %", r.cpu), format!("Processors saturated: {:.0} %", r.cpu)),
                    say("Les processeurs ne sont plus saturés".into(), "Processors no longer saturated".into()),
                );
            }
        }
        // Un espace d'appli rangé sur un serveur de stockage qui n'est pas là (pas monté,
        // injoignable, effacé) : il n'écrit nulle part, plutôt que sur le disque local.
        for app in s.apps.list() {
            for (d, sp, _) in crate::appconf::spaces(&s.data_dir, &app.manifest) {
                let Some(why) = crate::appconf::place_fault(&s.data_dir, &sp.place) else { continue };
                let name = format!("{} › {}", app.manifest.name, d.name);
                push(
                    format!("space:{}:{}", app.manifest.id, d.id),
                    "system",
                    now,
                    false,
                    say(format!("Stockage {name} en défaut : {why}"), format!("Storage {name} at fault: {why}")),
                    say(format!("Stockage {name} de nouveau disponible"), format!("Storage {name} available again")),
                );
            }
        }
        // Les disques, serveurs de stockage et espaces limités qui se remplissent : une ligne par
        // disque, la plus grave, avec le seuil vraiment atteint.
        for (g, l) in &filling {
            if let Some((key, text, over)) = fill_alert(g, *l, &a, fr) {
                push(key, "system", now, false, text, over);
            }
        }
        // Les enregistrements arrêtés : dit tout de suite.
        for (app, space, label, g) in &stopped {
            let p = g.used as f64 / g.total.max(1) as f64 * 100.0;
            push(
                format!("rec-stop:{app}:{space}"),
                "system",
                now,
                true,
                say(
                    format!("{label} : enregistrements arrêtés, disque plein ({} à {p:.0} %)", g.name),
                    format!("{label}: recordings stopped, disk full ({} {p:.0} % full)", g.name),
                ),
                say(format!("{label} : de nouveau de la place pour enregistrer"), format!("{label}: room to record again")),
            );
        }
        // Le pilote NVIDIA ou le noyau attendent un redémarrage (Réglages › Mises à jour).
        if let Some((text, _)) = crate::sysupdate::reboot_alert(fr) {
            push("reboot".into(), "system", now, false, text, say("Plus de redémarrage en attente".into(), "No restart pending anymore".into()));
        }
    }

    if a.apps {
        let mut down = s.alerts.down.lock().unwrap_or_else(|e| e.into_inner());
        let mut still = HashMap::new();
        for app in s.apps.list().into_iter().filter(|x| x.active && x.manifest.run.is_some()) {
            let st = s.supervisor.status(&app.manifest.id);
            if st.state == crate::supervisor::RunState::Running {
                continue;
            }
            let since = *down.get(&app.manifest.id).unwrap_or(&now);
            still.insert(app.manifest.id.clone(), since);
            let name = &app.manifest.name;
            let why = st.exit.map(|e| format!(" ({e})")).unwrap_or_default();
            push(
                format!("app:{}", app.manifest.id),
                "apps",
                since,
                false,
                say(format!("{name} ne tourne plus{why}"), format!("{name} is not running{why}")),
                say(format!("{name} tourne de nouveau"), format!("{name} runs again")),
            );
        }
        *down = still;
    }

    if a.hardware {
        let cfg = HardwareConfig::load(&s.data_dir);
        let (cards, _, _) = hardware::decklink::detect();
        for c in &cfg.cards {
            let name = card_name(c);
            match cards.iter().find(|d| d.id == c.id) {
                None => push(
                    format!("card:{}", c.id),
                    "hardware",
                    now,
                    false,
                    say(
                        format!("Carte {name} absente : pilote Desktop Video arrêté, ou noyau mis à jour ?"),
                        format!("Card {name} missing: Desktop Video stopped, or kernel updated?"),
                    ),
                    say(format!("Carte {name} de nouveau présente"), format!("Card {name} present again")),
                ),
                Some(d) if c.genlock && d.has_reference && d.reference_locked == Some(false) => push(
                    format!("ref:{}", c.id),
                    "hardware",
                    now,
                    false,
                    say(format!("{name} : REF perdue, sorties non calées"), format!("{name}: REF lost, outputs not genlocked")),
                    say(format!("{name} : REF de nouveau verrouillée"), format!("{name}: REF locked again")),
                ),
                _ => {}
            }
        }
        // MTL voulu mais pas ouvert (l'adresse d'un port média manque…) : les flux ST 2110 ne
        // tournent pas.
        if let Some(p) = s.st2110.problem().filter(|_| s.st2110.wanted() && !s.st2110.active()) {
            push(
                "media-mtl".into(),
                "hardware",
                now,
                false,
                say(format!("ST 2110 : {}", hardware::st2110io::problem_fr(&p)), format!("ST 2110: {p}")),
                say("ST 2110 : MTL ouvert".into(), "ST 2110: MTL open".into()),
            );
        }
        // Un rôle donné à une carte que le serveur n'a pas (renommée, retirée).
        {
            let nics = hardware::net::nics();
            let known = hardware::media::read_wanted();
            for (role, iface) in hardware::missing_roles(&cfg, &|i| nics.iter().any(|n| n.name == i), &|i| hardware::media::pci_of(i, &known).is_some()) {
                push(
                    format!("net-role:{iface}"),
                    "hardware",
                    now,
                    false,
                    say(format!("Rôle {role} : la carte {iface} n'existe pas sur ce serveur"), format!("Role {role}: the card {iface} is not on this server")),
                    say(format!("{iface} de nouveau présente"), format!("{iface} present again")),
                );
            }
        }
        // La même adresse sur deux cartes : les entrées 2110 s'abonnent par la mauvaise.
        {
            let nics = hardware::net::nics();
            if let Some((ip, one, two)) = hardware::ip::shared_address(nics.iter().map(|n| (n.name.as_str(), n.ipv4.as_slice()))) {
                push(
                    format!("net-address:{ip}"),
                    "hardware",
                    now,
                    false,
                    say(
                        format!("{ip} est à la fois sur {one} et {two} : les flux 2110 peuvent ne plus arriver"),
                        format!("{ip} is on both {one} and {two}: ST 2110 flows may not come in"),
                    ),
                    say(format!("{ip} sur une seule carte"), format!("{ip} on a single card")),
                );
            }
        }
        // Les ports média ST 2110 : lien tombé, trop chargés, ou des réglages qui demandent plus.
        if cfg.flows.iter().any(|f| f.enabled) {
            for p in hardware::capacity::evaluate(s).ports {
                let name = format!("{} {} ({})", say("Port média".into(), "Media port".into()), p.n, p.iface);
                if p.up == Some(false) {
                    push(
                        format!("media-link:{}", p.iface),
                        "hardware",
                        now,
                        false,
                        say(format!("{name} : lien tombé"), format!("{name}: link down")),
                        say(format!("{name} : lien revenu"), format!("{name}: link back")),
                    );
                    continue;
                }
                let Some(speed) = p.speed.filter(|v| *v > 0) else { continue };
                let budget = speed as f64 * hardware::capacity::HEADROOM;
                if p.planned.rx > budget || p.planned.tx > budget {
                    push(
                        format!("media-plan:{}", p.iface),
                        "hardware",
                        now,
                        false,
                        say(
                            format!(
                                "{name} : les flux réglés demandent plus que le lien ({:.1} Gb/s sur {:.0})",
                                p.planned.rx.max(p.planned.tx) / 1000.0,
                                speed as f64 / 1000.0
                            ),
                            format!(
                                "{name}: the flows set need more than the link ({:.1} Gb/s of {:.0})",
                                p.planned.rx.max(p.planned.tx) / 1000.0,
                                speed as f64 / 1000.0
                            ),
                        ),
                        say(format!("{name} : les flux réglés tiennent"), format!("{name}: the flows set fit")),
                    );
                } else if let Some(pct) = p.percent.filter(|x| *x >= HEADROOM_PERCENT) {
                    push(
                        format!("media-load:{}", p.iface),
                        "hardware",
                        now,
                        false,
                        say(format!("{name} : chargé à {pct:.0} %"), format!("{name}: {pct:.0} % used")),
                        say(format!("{name} : charge revenue sous {HEADROOM_PERCENT:.0} %"), format!("{name}: load back under {HEADROOM_PERCENT:.0} %")),
                    );
                }
            }
        }
        for i in s.captures.list() {
            let card = cfg.cards.iter().find(|c| c.id == i.card);
            let k = card.and_then(|c| c.connectors.get(i.connector as usize - 1));
            let wire = k.map(|k| k.name.clone()).filter(|n| !n.is_empty());
            let label = wire.map_or_else(|| format!("SDI {}", i.connector), |w| format!("SDI {} · {w}", i.connector));
            // Un connecteur libre écoute sans être une entrée : sans signal, il n'a rien perdu. Une
            // entrée que personne ne lit redevient une sortie quand son signal s'en va.
            let input = i.simulated || k.is_some_and(|k| k.function == hardware::Function::Input);
            if input && ((i.signal == Some(false) && !i.readers.is_empty()) || i.state == hardware::capture::CaptureState::Error) {
                push(
                    format!("input:{}:{}", i.card, i.connector),
                    "hardware",
                    now,
                    false,
                    say(format!("{label} : pas de signal"), format!("{label}: no signal")),
                    say(format!("{label} : signal revenu"), format!("{label}: signal back")),
                );
            }
            // Une source qui n'est pas calée sur la même REF que la carte : elle glisse.
            if let Some(t) = i.timing.as_ref().filter(|t| t.synchronous == Some(false)) {
                let d = t.drift_ppm.unwrap_or(0.0);
                push(
                    format!("input-sync:{}:{}", i.card, i.connector),
                    "hardware",
                    now,
                    false,
                    say(format!("{label} : pas synchrone de la REF (dérive {d:.1} ppm)"), format!("{label}: not synchronous with the REF (drift {d:.1} ppm)")),
                    say(format!("{label} : de nouveau synchrone de la REF"), format!("{label}: synchronous with the REF again")),
                );
            }
        }
    }

    // La fluidité : un fil média qui répète, saute ou perd trop d'images, une sortie SDI dont
    // l'horloge dérive contre l'heure du serveur.
    if a.hardware {
        for r in hardware::fluidity::rows(s) {
            let what = match r.kind {
                "sdi-out" => say(format!("Sortie SDI {}", r.id), format!("SDI output {}", r.id)),
                "sdi-in" => say(format!("Entrée SDI {}", r.id), format!("SDI input {}", r.id)),
                "ndi-out" => say(format!("Envoi NDI {}", r.id), format!("NDI output {}", r.id)),
                "ndi-in" => say(format!("Réception {}", r.id), format!("Reception {}", r.id)),
                "stream-out" => say(format!("Sortie réseau {}", r.id), format!("Network output {}", r.id)),
                _ => say(format!("Mire {}", r.id), format!("Pattern {}", r.id)),
            };
            for (key, fr_text, en_text) in hardware::fluidity::faults(&r) {
                push(
                    format!("fluidity-{key}:{}:{}", r.kind, r.id),
                    "hardware",
                    now,
                    false,
                    say(format!("{what} : {fr_text}"), format!("{what}: {en_text}")),
                    say(format!("{what} : de nouveau fluide"), format!("{what}: fluid again")),
                );
            }
        }
    }

    // Les flux réseau : une entrée qui ne reçoit plus, une destination qui n'envoie plus.
    if a.hardware {
        let cfg = crate::streams::StreamsConfig::load(&s.data_dir);
        use crate::streams::engine::State as St;
        for i in cfg.inputs.iter().filter(|i| i.enabled) {
            if let Some(st) = s.streams.input_status(&i.id).filter(|x| matches!(x.state, St::Error | St::Waiting)) {
                let why = paren(st.error.as_deref());
                push(
                    format!("stream-in:{}", i.id),
                    "hardware",
                    st.since as i64,
                    false,
                    say(format!("Flux {} : rien n'arrive{why}", i.name), format!("Stream {}: nothing arrives{why}", i.name)),
                    say(format!("Flux {} : reçu de nouveau", i.name), format!("Stream {}: received again", i.name)),
                );
            }
        }
        for o in cfg.outputs.iter().filter(|o| o.enabled) {
            let Some(st) = s.streams.output_status(&o.id) else { continue };
            // En train de réessayer après un échec : toujours en panne (sinon l'alerte bat).
            for d in st.destinations.iter().filter(|d| d.state == St::Error || (d.state == St::Starting && d.error.is_some())) {
                let label = if o.name.is_empty() { crate::streams::redacted(&o.url) } else { o.name.clone() };
                let why = paren(d.error.as_deref());
                push(
                    format!("stream-out:{}:{}", o.id, d.id),
                    "hardware",
                    d.since as i64,
                    false,
                    say(format!("Sortie {} → {label} : n'envoie plus{why}", o.name), format!("Output {} → {label}: not sending{why}", o.name)),
                    say(format!("Sortie {} → {label} : envoie de nouveau", o.name), format!("Output {} → {label}: sending again", o.name)),
                );
            }
        }
    }

    if a.clock {
        let cfg = HardwareConfig::load(&s.data_dir);
        let st = s.clock.read();
        let ptp_wanted = cfg.clock.source == hardware::clock::TimeSource::Ptp && !cfg.network.ptp.trim().is_empty();
        // Le PTP tient l'heure tant qu'il répond : perdu s'il ne répond plus, ou si chrony suit
        // autre chose (le NTP en secours).
        let from_ptp = st.ntp.source.as_deref() == Some("PTP");
        if ptp_wanted && (!st.ptp.locked || st.ntp.source.as_deref().is_some_and(|x| x != "PTP")) {
            let text = if st.ntp.synced == Some(true) {
                say("PTP perdu : l'heure du serveur vient du NTP en attendant".into(), "PTP lost: the server time comes from NTP meanwhile".into())
            } else {
                say("PTP perdu".into(), "PTP lost".into())
            };
            push("ptp".into(), "clock", now, false, text, say("PTP de nouveau verrouillé".into(), "PTP locked again".into()));
        } else if st.ntp.synced == Some(false) {
            push(
                "time".into(),
                "clock",
                now,
                false,
                say("L'heure du serveur n'est plus synchronisée".into(), "The server time is no longer synchronised".into()),
                say("L'heure du serveur est de nouveau synchronisée".into(), "The server time is synchronised again".into()),
            );
        }
        // Un grandmaster sans GPS, réglé à la main, dérive. Plus d'une demi-image, et le timecode
        // qu'en tirent les appareils (ST 2059) n'est plus celui de la vraie heure. L'heure suit le
        // NTP : le PTP est mesuré contre elle (sur 10 s de suite, pour ne pas sonner sur un saut).
        // L'heure suit le PTP : les serveurs NTP disent de combien il s'écarte.
        let half = hardware::clock::half_frame_ns(&cfg);
        let gap_ns = match cfg.clock.source {
            hardware::clock::TimeSource::Ntp if !cfg.network.ptp.trim().is_empty() && st.ptp.measuring() => drift(&s.clock.history(), half),
            hardware::clock::TimeSource::Ptp if from_ptp => st.ntp.ntp_gap_ms.map(|g| g * 1e6).filter(|g| g.abs() > half),
            _ => None,
        };
        if let Some(gap) = gap_ns {
            let gm = st.ptp.grandmaster.clone().unwrap_or_default();
            let ms = format!("{:.1}", gap.abs() / 1e6);
            push(
                "ptp-offset".into(),
                "clock",
                now,
                false,
                say(
                    format!("Le grandmaster PTP ({gm}) s'écarte de {} ms de l'heure NTP (plus d'une demi-image) : recalez son heure", ms.replace('.', ",")),
                    format!("The PTP grandmaster ({gm}) is {ms} ms away from the NTP time (more than half a frame): set its time again"),
                ),
                say("Le grandmaster PTP est de nouveau à l'heure NTP".into(), "The PTP grandmaster is back on the NTP time".into()),
            );
        }
    }

    if a.restart && crate::health::crashed_before() && !*s.alerts.restart_told.lock().unwrap_or_else(|e| e.into_inner()) {
        push(
            "restart".into(),
            "restart",
            now,
            true,
            say(
                "Strata Core a redémarré après un arrêt inattendu (voir Santé › Journal)".into(),
                "Strata Core started again after an unexpected stop (see Health › Journal)".into(),
            ),
            String::new(),
        );
    }

    // Les alertes des applis (celles d'une appli désactivée tombent).
    let active_apps: Vec<String> = s.apps.list().into_iter().filter(|x| x.active).map(|x| x.manifest.id).collect();
    let mut declared = s.alerts.declared.lock().unwrap_or_else(|e| e.into_inner());
    declared.retain(|(app, _), _| active_apps.contains(app));
    for ((app, key), (since, text, over)) in declared.iter() {
        let name = s.apps.get(app).map(|x| x.manifest.name).unwrap_or_else(|| app.clone());
        push(
            format!("declared:{app}:{key}"),
            "app",
            *since,
            false,
            format!("{name} : {text}"),
            if over.is_empty() { String::new() } else { format!("{name} : {over}") },
        );
    }
    out
}

// ---------- Le remplissage ----------

use crate::fullness::{Level, Thresholds};

/// Ce qui se remplit : sa clé (`disk:<mount>`, `store:<id>`, `limit:<appli>:<espace>`), son nom dans
/// les messages, l'occupé et le total (la limite d'un espace).
#[derive(Clone, Debug)]
struct Gauge {
    scope: String,
    name: String,
    used: u64,
    total: u64,
}

/// Le nom d'une carte dans une alerte : son modèle (« DeckLink 8K Pro »), ou son nom d'usage et
/// son modèle ; sans modèle connu, son numéro.
fn card_name(c: &hardware::Card) -> String {
    let model = if c.model_name.is_empty() { format!("DeckLink {}", c.id) } else { c.model_name.clone() };
    if c.name.is_empty() {
        model
    } else {
        format!("« {} » ({model})", c.name)
    }
}

/// L'alerte d'un disque (ou d'un espace limité) qui se remplit, au niveau `l` : (clé, texte, fin).
/// Une seule par disque, la plus grave ; son texte dit le seuil vraiment atteint (au seuil d'arrêt :
/// le pourcentage, ou trop peu de place libre).
fn fill_alert(g: &Gauge, l: Level, a: &AlertSettings, fr: bool) -> Option<(String, String, String)> {
    let say = |f: String, e: String| if fr { f } else { e };
    let name = &g.name;
    let p = g.used as f64 / g.total.max(1) as f64 * 100.0;
    let (key, th, fr_th, en_th) = match l {
        Level::Ok => return None,
        Level::Warn => ("full-warn", a.disk_warn, "seuil d'attention", "warning threshold"),
        Level::Critical | Level::Stop => ("full-critical", a.disk_critical, "seuil critique", "critical threshold"),
    };
    let key = format!("{key}:{}", g.scope);
    if g.scope.starts_with("limit:") {
        let gb = g.total as f64 / (1u64 << 30) as f64;
        let warn = a.disk_warn;
        return Some((
            key,
            say(
                format!("{name} : {p:.0} % de sa limite de {gb:.0} Go ({fr_th} : {th} %)"),
                format!("{name}: {p:.0} % of its {gb:.0} GB limit ({en_th}: {th} %)"),
            ),
            say(format!("{name} de nouveau sous {warn} % de sa limite"), format!("{name} back under {warn} % of its limit")),
        ));
    }
    if l == Level::Stop {
        // Ce qui l'a fait atteindre : trop peu de place libre, ou le pourcentage (le premier vrai
        // maintenant, sinon le plus proche dans la marge).
        let free = g.total.saturating_sub(g.used);
        let floor = u64::from(a.disk_stop_gb) << 30;
        let extra = (g.total as f64 * crate::fullness::MARGIN / 100.0) as u64;
        let by_free = floor > 0 && (free < floor || (p < f64::from(a.disk_stop) && free < floor.saturating_add(extra)));
        let text = if by_free {
            let gb = free as f64 / (1u64 << 30) as f64;
            let fr_gb = format!("{gb:.1}").replace('.', ",");
            let stop = a.disk_stop_gb;
            say(format!("{name} : {fr_gb} Go libres (seuil d'arrêt : {stop} Go)"), format!("{name}: {gb:.1} GB free (stop threshold: {stop} GB)"))
        } else {
            let stop = a.disk_stop;
            say(format!("{name} rempli à {p:.0} % (seuil d'arrêt : {stop} %)"), format!("{name} {p:.0} % full (stop threshold: {stop} %)"))
        };
        return Some((key, text, say(format!("{name} : de nouveau de la place"), format!("{name}: room again"))));
    }
    let warn = a.disk_warn;
    Some((
        key,
        say(format!("{name} rempli à {p:.0} % ({fr_th} : {th} %)"), format!("{name} {p:.0} % full ({en_th}: {th} %)")),
        say(format!("{name} de nouveau sous {warn} %"), format!("{name} back under {warn} %")),
    ))
}

/// Le même disque à un autre niveau (`full-warn:…`, `full-critical:…`) : l'une remplace l'autre.
fn same_fill(a: &str, b: &str) -> bool {
    fn rest(k: &str) -> Option<&str> {
        k.strip_prefix("full-warn:").or_else(|| k.strip_prefix("full-critical:"))
    }
    a != b && rest(a).is_some() && rest(a) == rest(b)
}

/// Un espace dont les enregistrements sont arrêtés : (appli, espace, « Appli › Espace », où).
type Stopped = (String, String, String, Gauge);

/// Les niveaux de remplissage de ce tour, et les espaces pleins (leur appli prévenue).
fn fill(s: &AppState, a: &AlertSettings) -> (Vec<(Gauge, Level)>, Vec<Stopped>) {
    let fr = a.fr();
    let th = Thresholds::of(a);
    let mut gauges: Vec<(Gauge, bool)> = Vec::new();
    if let Some(r) = s.resources.now() {
        for d in &r.disks {
            let name = if fr { format!("Disque {}", d.mount) } else { format!("Disk {}", d.mount) };
            gauges.push((Gauge { scope: format!("disk:{}", d.mount), name, used: d.total.saturating_sub(d.free), total: d.total }, true));
        }
    }
    let targets = crate::storage::load(&s.data_dir);
    for t in &targets {
        let h = crate::storehealth::of(&t.id);
        if let (Some(total), Some(free), Some(true)) = (h.total, h.free, h.reachable) {
            let name = if fr { format!("Serveur de fichiers {}", t.name) } else { format!("File server {}", t.name) };
            gauges.push((Gauge { scope: format!("store:{}", t.id), name, used: total.saturating_sub(free), total }, true));
        }
    }
    // Les espaces : leur limite, et où ils sont (pour l'arrêt).
    let mut spaces = Vec::new();
    for app in s.apps.list() {
        for (d, sp, dir) in crate::appconf::spaces(&s.data_dir, &app.manifest) {
            let label = format!("{} › {}", app.manifest.name, d.name);
            let faulty = crate::appconf::place_fault(&s.data_dir, &sp.place).is_some();
            if sp.limit_gb > 0.0 && !faulty {
                if let Some(bytes) = crate::appconf::size_of(&dir) {
                    let total = (sp.limit_gb * (1u64 << 30) as f64) as u64;
                    gauges.push((Gauge { scope: format!("limit:{}:{}", app.manifest.id, d.id), name: label.clone(), used: bytes, total }, false));
                }
            }
            if d.full.is_none() || faulty {
                continue;
            }
            let scope = match sp.place.strip_prefix("server:") {
                Some(id) => format!("store:{id}"),
                None => format!("disk:{}", crate::disks::mount_of(&dir)),
            };
            spaces.push((app.clone(), d, dir, scope, label));
        }
    }
    let mut levels = s.alerts.levels.lock().unwrap_or_else(|e| e.into_inner());
    let filling: Vec<(Gauge, Level)> = gauges
        .into_iter()
        .map(|(g, stop)| {
            let prev = levels.get(&g.scope).copied().unwrap_or_default();
            let l = crate::fullness::level(prev, g.used, g.total, &if stop { th } else { th.without_stop() });
            (g, l)
        })
        .collect();
    *levels = filling.iter().map(|(g, l)| (g.scope.clone(), *l)).collect();
    drop(levels);
    // Les espaces d'un disque (ou d'un serveur) au seuil d'arrêt : l'appli arrête d'y écrire.
    let now = now_ms();
    let mut full = s.alerts.full.lock().unwrap_or_else(|e| e.into_inner());
    let mut stopped = Vec::new();
    let mut still = HashMap::new();
    for (app, d, dir, scope, label) in spaces {
        let Some((g, _)) = filling.iter().find(|(g, l)| g.scope == scope && *l == Level::Stop) else { continue };
        let key = (app.manifest.id.clone(), d.id.clone());
        let last = full.get(&key).copied();
        // Prévenue tout de suite, puis chaque minute (une appli relancée entre-temps).
        let told = if last.is_none_or(|t| now - t >= 60_000) {
            tell_full(s, &app, &d, &dir, true, g);
            now
        } else {
            last.unwrap_or(now)
        };
        if last.is_none() {
            tracing::warn!("{label} : {} plein, les enregistrements s'arrêtent", g.scope);
        }
        still.insert(key, told);
        stopped.push((app.manifest.id.clone(), d.id.clone(), label, g.clone()));
    }
    // Plus plein : l'appli peut de nouveau y écrire (elle ne reprend rien d'elle-même).
    for (app, space) in full.keys().filter(|k| !still.contains_key(*k)) {
        if let Some(a) = s.apps.get(app) {
            if let Some(d) = a.manifest.storage.iter().find(|d| d.id == *space) {
                let dir = crate::appconf::folder(
                    &s.data_dir,
                    app,
                    space,
                    &crate::appconf::get(&s.data_dir, app).storage.get(space).cloned().unwrap_or_default().place,
                );
                tell_full(s, &a, d, &dir, false, &Gauge { scope: String::new(), name: String::new(), used: 0, total: 0 });
            }
        }
    }
    *full = still;
    (filling, stopped)
}

/// Les seuils de remplissage, pour les pages (les jauges en orange, puis en rouge).
pub fn thresholds(s: &AppState) -> Value {
    let a = s.alerts.settings.load();
    json!({ "warn": a.disk_warn, "critical": a.disk_critical, "stop": if a.stop_recordings { Some(a.disk_stop) } else { None } })
}

/// Dit à l'appli que son espace est plein, ou ne l'est plus (`POST <port><full>`, sans attendre).
fn tell_full(s: &AppState, app: &crate::apps::Installed, d: &strata_core::manifest::StorageDecl, dir: &Path, full: bool, g: &Gauge) {
    let Some(path) = d.full.clone() else { return };
    if app.manifest.run.is_some() && !s.supervisor.running().contains(&app.manifest.id) {
        return;
    }
    let url = format!("http://127.0.0.1:{}{path}", app.manifest.port);
    let body = json!({ "space": d.id, "full": full, "dir": dir, "free": g.total.saturating_sub(g.used), "total": g.total });
    let id = app.manifest.id.clone();
    std::thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).http_status_as_error(false).build().into();
        match agent.post(&url).header("content-type", "application/json").send(body.to_string().as_bytes()) {
            Ok(r) if r.status().is_success() => {}
            Ok(r) => tracing::warn!("{id} : {url} a répondu HTTP {}", r.status().as_u16()),
            Err(e) => tracing::warn!("{id} : {url} : {e}"),
        }
    });
}

/// L'écart du grandmaster quand il dépasse `limit` (ns) sur les 10 dernières secondes de
/// mesure, toutes : la dernière valeur. Moins de 10 s mesurées, ou une seule rentrée : rien.
fn drift(history: &[hardware::sync::PtpSample], limit: f64) -> Option<f64> {
    let last: Vec<f64> = history.iter().rev().take(10).map(|p| p.offset_ns).collect::<Option<_>>()?;
    (last.len() == 10 && last.iter().all(|o| o.abs() > limit)).then(|| last[0])
}

/// Un tour : ce qui va mal, ce qui est fini, et les messages à envoyer.
fn round(s: &AppState) -> Vec<(&'static str, String, String)> {
    let a = s.alerts.settings.load_full();
    let mut seen = look(s);
    let now = now_ms();
    let delay = a.delay_secs as i64 * 1000;
    let mut active = s.alerts.active.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for p in seen.iter_mut() {
        if let Some(before) = active.iter().find(|b| b.key == p.key) {
            p.since = p.since.min(before.since);
            p.told = before.told;
        } else if let Some(before) = active.iter().find(|b| same_fill(&b.key, &p.key) && b.level == "error" && p.level == "warn") {
            // Un disque qui redescend d'un niveau : pas redit (il l'a été plus grave).
            p.told = before.told;
        }
        // Le redémarrage nécessaire : dit une fois pour ce démarrage du serveur et ces raisons,
        // même si le Core est relancé entre-temps.
        let reboot = if p.key == "reboot" { crate::sysupdate::reboot_alert(a.fr()).map(|(_, sig)| sig) } else { None };
        if reboot.as_deref().is_some_and(|sig| crate::sysupdate::told(&s.data_dir, sig)) {
            p.told = true;
        }
        if a.enabled && !p.told && (p.once || now - p.since >= delay) {
            p.told = true;
            out.push(("problem", p.key.clone(), p.text.clone()));
            if let Some(sig) = &reboot {
                crate::sysupdate::mark_told(&s.data_dir, sig);
            }
        }
        // Le redémarrage n'est qu'un événement : vu un tour (dit si les alertes sont actives),
        // puis fini — il ne reste pas compté dans les problèmes jusqu'au prochain redémarrage.
        if p.key == "restart" {
            *s.alerts.restart_told.lock().unwrap_or_else(|e| e.into_inner()) = true;
        }
    }
    // Fini : dit s'il avait été dit, et gardé (le redémarrage est déjà dans les arrêts inattendus).
    let mut ended = Vec::new();
    for b in active.iter().filter(|b| !seen.iter().any(|p| p.key == b.key)) {
        // Remplacé par le même disque à un autre niveau : pas fini.
        let replaced = seen.iter().any(|p| same_fill(&b.key, &p.key));
        if a.enabled && b.told && !b.over.is_empty() && !replaced {
            out.push(("ok", b.key.clone(), b.over.clone()));
        }
        if b.key != "restart" {
            ended.push(Ended { key: b.key.clone(), event: b.event.into(), level: b.level.into(), text: b.text.clone(), since: b.since, end: now });
        }
    }
    s.alerts.keep_ended(&ended);
    // Désactivées : rien n'est gardé pour plus tard.
    if !a.enabled {
        seen.iter_mut().for_each(|p| p.told = false);
    }
    // Un problème de plus ou de moins : les pages ouvertes (la cloche, le menu) le voient aussitôt.
    let keys = |l: &[Problem]| l.iter().map(|p| p.key.clone()).collect::<Vec<_>>();
    let changed = keys(&active) != keys(&seen);
    *active = seen;
    drop(active);
    if changed || !out.is_empty() {
        s.revs.bump("alerts");
    }
    out
}

/// Regarde toutes les 5 s tant que le Core tourne.
pub fn start(s: &Shared) {
    let weak = Arc::downgrade(s);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let Some(s) = weak.upgrade() else { return };
            let s2 = s.clone();
            let Ok(out) = tokio::task::spawn_blocking(move || round(&s2)).await else { continue };
            if out.is_empty() {
                continue;
            }
            let s2 = s.clone();
            // Attendu : les messages partent dans l'ordre (un « réglé » jamais avant son problème),
            // même avec un serveur de courriel lent.
            let _ = tokio::task::spawn_blocking(move || {
                let a = s2.alerts.settings.load_full();
                let server = s2.config.load().name.clone();
                for (level, key, text) in out {
                    let mut results = send(&a, &server, level, &text);
                    if a.snmp_traps && crate::snmp::send_trap(&s2, level, &key, &text) {
                        results.push(("snmp".into(), None));
                    }
                    for (channel, r) in &results {
                        if let Some(e) = r {
                            tracing::warn!("alerte par {channel} : {e}");
                        }
                    }
                    let mut recent = s2.alerts.recent.lock().unwrap_or_else(|e| e.into_inner());
                    if recent.len() == 50 {
                        recent.pop_back();
                    }
                    recent.push_front(Sent { at: now_ms(), level, text, results });
                }
            })
            .await;
        }
    });
}

// ---------- Envoyer ----------

/// Envoie un message par chaque canal réglé : (canal, erreur éventuelle).
fn send(a: &AlertSettings, server: &str, level: &'static str, text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    if a.webhook_enabled && !a.webhook.is_empty() {
        out.push(("webhook".into(), webhook(a, server, level, text).err()));
    }
    if a.email_enabled && !a.email_to.is_empty() {
        out.push(("email".into(), email(a, server, text).err()));
    }
    out
}

fn webhook(a: &AlertSettings, server: &str, level: &str, text: &str) -> Result<(), String> {
    let mark = match level {
        "problem" => "⚠️",
        "ok" => "✅",
        _ => "ℹ️",
    };
    let line = format!("{mark} [{server}] {text}");
    let body = if is_teams(&a.webhook) {
        teams_card(&line)
    } else {
        json!({ "text": line, "content": line, "level": level, "server": server, "message": text, "at": jiff::Timestamp::now().to_string() })
    };
    let r = crate::install::agent().post(&a.webhook).header("Content-Type", "application/json").send(body.to_string()).map_err(|e| e.to_string())?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(format!("the webhook answered HTTP {}", r.status().as_u16()))
    }
}

/// Une adresse de Microsoft Teams : un workflow Power Automate (« Envoyer des alertes webhook à un
/// canal »), ou un ancien connecteur Office 365 (« Incoming Webhook », retiré par Microsoft).
fn is_teams(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', '?', ':']).next().unwrap_or("").to_ascii_lowercase();
    host.ends_with(".webhook.office.com") || host.ends_with(".logic.azure.com") || host.ends_with(".powerplatform.com") || host.ends_with(".powerautomate.com")
}

/// Le message pour Teams : une carte adaptative (Adaptive Card) dans `attachments`, ce que lisent
/// les workflows de Teams (un simple `text` y est accepté puis ignoré : rien ne s'affiche) et les
/// anciens connecteurs.
fn teams_card(line: &str) -> serde_json::Value {
    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "contentUrl": null,
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [{ "type": "TextBlock", "text": line, "wrap": true }],
            },
        }],
    })
}

// Un petit client SMTP (STARTTLS ou TLS, AUTH PLAIN), sur le rustls du Core. Repris de Cut.

trait Wire: Read + Write {}
impl<T: Read + Write> Wire for T {}

struct Smtp {
    io: Box<dyn Wire>,
}

impl Smtp {
    /// Une réponse (le code de sa dernière ligne), sur plusieurs lignes peut-être (« 250-… »).
    fn reply(&mut self) -> Result<(u16, String), String> {
        let mut all = String::new();
        loop {
            let mut line = Vec::new();
            let mut b = [0u8; 1];
            loop {
                let n = self.io.read(&mut b).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("the mail server closed the connection".into());
                }
                line.push(b[0]);
                if b[0] == b'\n' || line.len() > 4096 {
                    break;
                }
            }
            let line = String::from_utf8_lossy(&line).trim_end().to_string();
            all.push_str(&line);
            all.push('\n');
            if line.len() < 4 || line.as_bytes()[3] != b'-' {
                let code = line.get(..3).and_then(|c| c.parse().ok()).ok_or_else(|| format!("unexpected answer: {line}"))?;
                return Ok((code, all));
            }
        }
    }

    fn cmd(&mut self, line: &str, want: &[u16]) -> Result<String, String> {
        self.io.write_all(format!("{line}\r\n").as_bytes()).map_err(|e| e.to_string())?;
        self.expect(want, line.split(' ').next().unwrap_or(line))
    }

    fn expect(&mut self, want: &[u16], what: &str) -> Result<String, String> {
        let (code, text) = self.reply()?;
        if want.contains(&code) {
            Ok(text)
        } else {
            Err(format!("{what}: {}", text.trim()))
        }
    }
}

fn tls(host: &str, tcp: TcpStream) -> Result<Box<dyn Wire>, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = rustls_platform_verifier::Verifier::new(provider.clone()).map_err(|e| e.to_string())?;
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
    let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}

/// « =?UTF-8?B?…?= » : un sujet avec des accents.
fn encoded(s: &str) -> String {
    use base64::Engine;
    if s.is_ascii() {
        s.to_string()
    } else {
        format!("=?UTF-8?B?{}?=", base64::engine::general_purpose::STANDARD.encode(s))
    }
}

fn email(a: &AlertSettings, server: &str, text: &str) -> Result<(), String> {
    use base64::Engine;
    let to = recipients(&a.email_to);
    let addr = format!("{}:{}", a.smtp_host, a.smtp_port);
    let sock = std::net::ToSocketAddrs::to_socket_addrs(&addr).map_err(|e| format!("{addr}: {e}"))?.next().ok_or_else(|| format!("{addr}: no address"))?;
    let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(10)).map_err(|e| format!("{addr}: {e}"))?;
    tcp.set_read_timeout(Some(Duration::from_secs(20))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(20))).ok();
    let me = gethostname::gethostname().to_string_lossy().into_owned();
    let me = if me.is_empty() { "strata-core".to_string() } else { me };
    let clone = || tcp.try_clone().map_err(|e| e.to_string());
    let mut s = if a.smtp_security == "tls" { Smtp { io: tls(&a.smtp_host, clone()?)? } } else { Smtp { io: Box::new(clone()?) } };
    s.expect(&[220], "connection")?;
    let ehlo = s.cmd(&format!("EHLO {me}"), &[250])?;
    if a.smtp_security == "starttls" {
        if !ehlo.to_ascii_uppercase().contains("STARTTLS") {
            return Err("the mail server does not offer STARTTLS".into());
        }
        s.cmd("STARTTLS", &[220])?;
        s = Smtp { io: tls(&a.smtp_host, tcp)? };
        s.cmd(&format!("EHLO {me}"), &[250])?;
    }
    if !a.smtp_user.is_empty() {
        let token = base64::engine::general_purpose::STANDARD.encode(format!("\0{}\0{}", a.smtp_user, a.smtp_password));
        s.cmd(&format!("AUTH PLAIN {token}"), &[235]).map_err(|_| "the mail server refused the user or the password".to_string())?;
    }
    s.cmd(&format!("MAIL FROM:<{}>", a.smtp_from), &[250])?;
    for r in &to {
        s.cmd(&format!("RCPT TO:<{r}>"), &[250, 251])?;
    }
    s.cmd("DATA", &[354])?;
    // Une seule ligne : un retour à la ligne ouvrirait d'autres en-têtes (ou commandes SMTP).
    let subject: String = format!("[{server}] {text}").chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let date = jiff::fmt::rfc2822::to_string(&jiff::ZonedDateTime::now()).unwrap_or_default();
    let id = format!("<{}.{}@{me}>", now_ms(), std::process::id());
    let body =
        format!("{text}\r\n\r\n{}: {server}\r\n{}", if a.fr() { "Serveur" } else { "Server" }, jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S %Z"));
    // Une ligne qui commence par un point est doublée (la fin de DATA est un point seul).
    let body: String = body.split("\r\n").map(|l| if l.starts_with('.') { format!(".{l}") } else { l.to_string() }).collect::<Vec<_>>().join("\r\n");
    let msg = format!(
        "From: Strata Core <{}>\r\nTo: {}\r\nSubject: {}\r\nDate: {date}\r\nMessage-ID: {id}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}\r\n.\r\n",
        a.smtp_from,
        to.join(", "),
        encoded(&subject)
    );
    s.io.write_all(msg.as_bytes()).map_err(|e| e.to_string())?;
    s.expect(&[250], "message")?;
    let _ = s.cmd("QUIT", &[221]);
    Ok(())
}

// ---------- Les routes ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/health/alerts", get(read).put(write))
        .route("/api/health/alerts/test", post(test))
        .route("/api/health/alerts/app", post(declare))
        .route("/api/health/alerts/list", get(list))
}

/// Les problèmes en cours (le redémarrage mis à part : il est dans les arrêts inattendus).
pub fn current(s: &AppState) -> Vec<Problem> {
    s.alerts.active().into_iter().filter(|p| p.key != "restart").collect()
}

/// Les alertes, en une liste : en cours, finies, et les arrêts inattendus du Core et des applis.
pub fn merged(s: &AppState) -> Vec<Value> {
    let mut out: Vec<Value> = current(s)
        .into_iter()
        .map(|p| json!({ "key": p.key, "level": p.level, "event": p.event, "text": p.text, "since": p.since, "end": Value::Null }))
        .collect();
    out.sort_by_key(|v| std::cmp::Reverse(v["since"].as_i64().unwrap_or(0)));
    let mut done: Vec<Value> = s
        .alerts
        .history()
        .into_iter()
        .map(|e| json!({ "key": e.key, "level": e.level, "event": e.event, "text": e.text, "since": e.since, "end": e.end }))
        .collect();
    done.extend(crate::health::crashes().into_iter().map(|c| {
        json!({
            "key": format!("crash:{}:{}", c.at, c.app),
            "level": "error",
            "event": "crash",
            "kind": c.kind,
            "app": c.app,
            "text": c.message,
            "detail": c.location,
            "since": c.at,
            "end": c.at.max(c.ended),
        })
    }));
    done.sort_by_key(|v| std::cmp::Reverse(v["end"].as_i64().unwrap_or(0)));
    done.truncate(2000);
    out.extend(done);
    out
}

async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let items = blocking(move || merged(&s2)).await?;
    Ok(Json(json!({ "items": items, "now": now_ms() })))
}

/// Les réglages (mot de passe masqué), les problèmes en cours, les derniers messages.
async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let names: HashMap<String, String> = s.apps.list().into_iter().map(|a| (a.manifest.id, a.manifest.name)).collect();
    Ok(Json(json!({
        "settings": s.alerts.settings.load().masked(),
        "active": current(&s),
        "recent": s.alerts.recent.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect::<Vec<_>>(),
        "apps": names,
    })))
}

/// Le mot de passe masqué revient : celui gardé, pour le même serveur seulement.
fn unmask(a: &mut AlertSettings, saved: &AlertSettings) -> Result<(), String> {
    if a.smtp_password == MASK {
        if (a.smtp_host.trim(), a.smtp_port, a.smtp_user.trim()) != (saved.smtp_host.trim(), saved.smtp_port, saved.smtp_user.trim()) {
            return Err("give the password again for this server".into());
        }
        a.smtp_password = saved.smtp_password.clone();
    }
    Ok(())
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut a): Json<AlertSettings>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    unmask(&mut a, &s.alerts.settings.load()).map_err(bad)?;
    a.check().map_err(bad)?;
    strata_core::files::write_json(&AlertSettings::path(&s.data_dir), &a, true).map_err(|e| bad(format!("cannot save the alerts: {e}")))?;
    s.alerts.settings.store(Arc::new(a.clone()));
    tracing::info!("réglages des alertes changés par {}", me.username);
    Ok(Json(json!({ "settings": a.masked() })))
}

/// Un message d'essai, avec les réglages affichés (enregistrés ou non).
async fn test(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(mut a): Json<AlertSettings>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    unmask(&mut a, &s.alerts.settings.load()).map_err(bad)?;
    a.check().map_err(bad)?;
    let traps = a.snmp_traps && {
        let t = s.snmp_settings.lock().unwrap_or_else(|e| e.into_inner());
        t.enabled && !t.traps.is_empty()
    };
    if !(a.webhook_enabled && !a.webhook.is_empty()) && !(a.email_enabled && !a.email_to.is_empty()) && !traps {
        return Err(bad("turn on a webhook, an e-mail address or the SNMP traps"));
    }
    let server = s.config.load().name.clone();
    let text = if a.fr() { "Message d’essai des alertes de Strata Core".to_string() } else { "Strata Core alerts: a test message".to_string() };
    let s2 = s.clone();
    let results = blocking(move || {
        let mut r = send(&a, &server, "info", &text);
        if a.snmp_traps && crate::snmp::send_trap(&s2, "info", "test", &text) {
            r.push(("snmp".into(), None));
        }
        r
    })
    .await?;
    Ok(Json(json!({ "results": results })))
}

/// Une appli déclare une alerte (`active: false` : elle est finie). Depuis la machine seulement.
async fn declare(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    Json(d): Json<Declared>,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((axum::http::StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    if !s.apps.get(&d.app).is_some_and(|a| a.active) {
        return Err(bad(format!("no active app: {}", d.app)));
    }
    let key = d.key.trim();
    if key.is_empty() || key.len() > 64 || d.text.len() > 500 || d.over.len() > 500 {
        return Err(bad("an alert has a key (64 characters at most) and a text (500 at most)"));
    }
    // Le texte part dans un e-mail (objet, corps) et un webhook : une ligne, sans caractère de
    // contrôle.
    if [key, d.text.as_str(), d.over.as_str()].iter().any(|t| t.chars().any(char::is_control)) {
        return Err(bad("an alert is one line of text, without control characters"));
    }
    let mut declared = s.alerts.declared.lock().unwrap_or_else(|e| e.into_inner());
    let k = (d.app.clone(), key.to_string());
    if d.active {
        if d.text.trim().is_empty() {
            return Err(bad("an alert has a text"));
        }
        let since = declared.get(&k).map_or(now_ms(), |x| x.0);
        declared.insert(k, (since, d.text.trim().to_string(), d.over.trim().to_string()));
    } else {
        declared.remove(&k);
    }
    Ok(Json(json!({ "ok": true })))
}

/// Le détail d'une alerte entre parenthèses, après un espace ; rien quand il n'y en a pas.
fn paren(why: Option<&str>) -> String {
    why.map(str::trim).filter(|w| !w.is_empty()).map(|w| format!(" ({w})")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_empty_brackets() {
        assert_eq!(paren(None), "");
        assert_eq!(paren(Some("  ")), "");
        assert_eq!(paren(Some("timeout")), " (timeout)");
    }

    #[test]
    fn a_grandmaster_off_by_half_a_frame_for_10_s_is_a_drift() {
        use hardware::sync::PtpSample;
        let at = |o: Option<f64>| PtpSample { t: 0, offset_ns: o, path_delay_ns: None, state: None };
        let half = 20e6;
        let mut h: Vec<PtpSample> = (0..9).map(|_| at(Some(-25e6))).collect();
        assert_eq!(drift(&h, half), None, "9 s only");
        h.push(at(Some(-26e6)));
        assert_eq!(drift(&h, half), Some(-26e6));
        h.push(at(Some(1e6)));
        assert_eq!(drift(&h, half), None, "back within");
        h.extend((0..10).map(|_| at(Some(30e6))));
        h[15] = at(None);
        assert_eq!(drift(&h, half), None, "a hole in the measure");
    }

    #[test]
    fn a_problem_is_told_after_its_delay_then_when_it_is_over() {
        let dir = std::env::temp_dir().join(format!("strata-alerts-{}", strata_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Une carte réglée que la machine ne voit pas.
        std::fs::write(dir.join("hardware.json"), r#"{"cards":[{"id":"gone","name":"Plateau","modelName":"DeckLink Quad 2","connectors":[]}]}"#).unwrap();
        let s = AppState::new(dir.clone());
        s.alerts.settings.store(Arc::new(AlertSettings {
            enabled: true,
            delay_secs: 5,
            system: false,
            clock: false,
            restart: false,
            ..AlertSettings::default()
        }));
        assert!(round(&s).is_empty(), "not yet: it has not lasted");
        let active = s.alerts.active();
        assert_eq!(active[0].key, "card:gone");
        assert!(active[0].text.starts_with("Carte « Plateau » (DeckLink Quad 2) absente :"));
        // Il dure.
        s.alerts.active.lock().unwrap_or_else(|e| e.into_inner())[0].since -= 10_000;
        let out = round(&s);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, "problem");
        assert!(round(&s).is_empty(), "told once");
        // Fini.
        std::fs::write(dir.join("hardware.json"), "{}").unwrap();
        let out = round(&s);
        assert_eq!((out[0].0, out[0].1.as_str(), out[0].2.as_str()), ("ok", "card:gone", "Carte « Plateau » (DeckLink Quad 2) de nouveau présente"));
        assert!(s.alerts.active().is_empty());
        // Fini : gardé, avec son début et sa fin, dans la liste des alertes.
        let h = s.alerts.history();
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].key.as_str(), h[0].level.as_str(), h[0].event.as_str()), ("card:gone", "error", "hardware"));
        assert!(h[0].end >= h[0].since + 10_000);
        let list = merged(&s);
        let item = list.iter().find(|v| v["key"] == "card:gone").unwrap();
        assert_eq!(item["end"], json!(h[0].end));
        // Purgées : plus que celles d'après la limite.
        s.alerts.purge_history(Some(h[0].end - 1)).unwrap();
        assert_eq!(s.alerts.history().len(), 1);
        s.alerts.purge_history(Some(h[0].end + 1)).unwrap();
        assert!(s.alerts.history().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un plugin à l'écoute de `POST /strata/storage/full` : ce qu'il reçoit.
    fn listener() -> (u16, std::sync::mpsc::Receiver<Value>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut buf = Vec::new();
                let mut b = [0u8; 4096];
                // L'en-tête, puis le corps (Content-Length).
                let body = loop {
                    let n = c.read(&mut b).unwrap_or(0);
                    if n == 0 {
                        break None;
                    }
                    buf.extend_from_slice(&b[..n]);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    let Some(i) = text.find("\r\n\r\n") else { continue };
                    let len = text
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    if buf.len() >= i + 4 + len {
                        break Some((text[..i].lines().next().unwrap_or("").to_string(), buf[i + 4..i + 4 + len].to_vec()));
                    }
                };
                let _ = c.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
                if let Some((line, body)) = body {
                    let mut v: Value = serde_json::from_slice(&body).unwrap_or_default();
                    v["request"] = json!(line);
                    let _ = tx.send(v);
                }
            }
        });
        (port, rx)
    }

    #[test]
    fn a_filling_server_warns_then_stops_the_recordings_then_lets_them_go() {
        let dir = std::env::temp_dir().join(format!("strata-full-{}", strata_core::new_id()));
        let nas = dir.join("nas");
        std::fs::create_dir_all(&nas).unwrap();
        let (port, got) = listener();
        let app = dir.join("apps").join("rec");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("strata-app.toml"),
            format!(
                "id = \"rec\"\nname = \"Rec\"\nversion = \"1.0.0\"\nport = {port}\n[requires]\ncore = \">=0.1\"\n\
                 [[storage]]\nid = \"loops\"\nname = \"Boucles\"\nfull = \"/strata/storage/full\"\n"
            ),
        )
        .unwrap();
        let id = format!("t{}", strata_core::new_id());
        std::fs::write(dir.join("storage.json"), json!([{ "id": id, "name": "NAS", "kind": "dir", "path": nas }]).to_string()).unwrap();
        std::fs::write(
            dir.join("app-config.json"),
            json!({ "rec": { "storage": { "loops": { "place": format!("server:{id}"), "limitGb": 0 } } } }).to_string(),
        )
        .unwrap();
        let s = AppState::new(dir.clone());
        s.alerts.settings.store(Arc::new(AlertSettings {
            enabled: true,
            delay_secs: 5,
            apps: false,
            hardware: false,
            clock: false,
            restart: false,
            ..AlertSettings::default()
        }));
        let total: u64 = 1 << 40;
        let at = |pct: f64| {
            crate::storehealth::put(crate::storehealth::Health {
                id: id.clone(),
                reachable: Some(true),
                free: Some(total - (total as f64 * pct / 100.0) as u64),
                total: Some(total),
                at: 1,
                error: None,
            });
            let out = round(&s);
            let keys: Vec<String> = s.alerts.active().into_iter().map(|p| p.key).filter(|k| k.contains(id.as_str()) || k.starts_with("rec-stop:")).collect();
            (out, keys)
        };
        let store = format!("store:{id}");
        assert!(at(75.0).1.is_empty());
        assert_eq!(at(85.0).1, [format!("full-warn:{store}")]);
        let (_, keys) = at(92.0);
        assert_eq!(keys, [format!("full-critical:{store}")], "one line per disk: the worst");
        assert_eq!(level_of(&keys[0], "system"), "error");
        // Le seuil d'arrêt : l'appli est prévenue, l'alerte part aussitôt.
        let (out, keys) = at(97.5);
        assert!(keys.contains(&"rec-stop:rec:loops".to_string()));
        assert!(out
            .iter()
            .any(|(l, k, t)| *l == "problem" && k == "rec-stop:rec:loops" && t.contains("Rec › Boucles : enregistrements arrêtés, disque plein")));
        let v = got.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(v["request"], "POST /strata/storage/full HTTP/1.1");
        assert_eq!((v["space"].as_str(), v["full"].as_bool()), (Some("loops"), Some(true)));
        assert!(s.alerts.is_full("rec", "loops"));
        // Une marge sous le seuil : toujours plein.
        assert!(at(95.0).1.contains(&"rec-stop:rec:loops".to_string()));
        // De la place : l'appli peut de nouveau y écrire, et c'est dit.
        let (out, keys) = at(60.0);
        assert!(keys.is_empty());
        assert!(out.iter().any(|(l, k, _)| *l == "ok" && k == "rec-stop:rec:loops"));
        let v = got.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(v["full"], json!(false));
        assert!(!s.alerts.is_full("rec", "loops"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_disk_says_its_true_cause_once() {
        let a = AlertSettings { disk_critical: 93, ..AlertSettings::default() };
        // 10 Go, 75 % pleins : moins de 3 Go libres, le seuil d'arrêt.
        let total: u64 = 10 << 30;
        let g = Gauge { scope: "disk:/opt".into(), name: "Disque /opt".into(), used: total * 7 / 10 + (1 << 29), total };
        let th = Thresholds::of(&a);
        let l = crate::fullness::level(Level::Ok, g.used, g.total, &th);
        assert_eq!(l, Level::Stop);
        let (key, text, over) = fill_alert(&g, l, &a, true).unwrap();
        assert_eq!((key.as_str(), text.as_str()), ("full-critical:disk:/opt", "Disque /opt : 2,5 Go libres (seuil d'arrêt : 3 Go)"));
        assert_eq!(over, "Disque /opt : de nouveau de la place");
        // Au pourcentage d'arrêt sur un grand disque.
        let big = Gauge { used: (1u64 << 40) / 100 * 98, total: 1 << 40, ..g.clone() };
        assert_eq!(fill_alert(&big, Level::Stop, &a, true).unwrap().1, "Disque /opt rempli à 98 % (seuil d'arrêt : 97 %)");
        // Critique, attention : leur seuil.
        let at = |pct: u64| Gauge { used: (1u64 << 40) / 100 * pct, total: 1 << 40, ..g.clone() };
        assert_eq!(fill_alert(&at(94), Level::Critical, &a, true).unwrap().1, "Disque /opt rempli à 94 % (seuil critique : 93 %)");
        assert_eq!(
            fill_alert(&at(85), Level::Warn, &a, true).unwrap(),
            (
                "full-warn:disk:/opt".to_string(),
                "Disque /opt rempli à 85 % (seuil d'attention : 80 %)".to_string(),
                "Disque /opt de nouveau sous 80 %".to_string()
            )
        );
        assert!(fill_alert(&at(10), Level::Ok, &a, true).is_none());
        // L'une remplace l'autre : pas de « de nouveau sous » quand il monte.
        assert!(same_fill("full-warn:disk:/opt", "full-critical:disk:/opt"));
        assert!(!same_fill("full-warn:disk:/opt", "full-critical:disk:/data"));
        assert!(!same_fill("full-warn:disk:/opt", "full-warn:disk:/opt"));
    }

    #[test]
    fn a_card_is_named_once() {
        let mut c = hardware::Card { id: "7B10A04E".into(), model_name: "DeckLink 8K Pro".into(), ..Default::default() };
        assert_eq!(card_name(&c), "DeckLink 8K Pro");
        c.name = "Régie".into();
        assert_eq!(card_name(&c), "« Régie » (DeckLink 8K Pro)");
        c.model_name.clear();
        c.name.clear();
        assert_eq!(card_name(&c), "DeckLink 7B10A04E");
    }

    #[test]
    fn thresholds_go_up() {
        let mut a = AlertSettings::default();
        assert_eq!((a.disk_warn, a.disk_critical, a.disk_stop, a.disk_stop_gb, a.stop_recordings), (80, 90, 97, 3, true));
        a.disk_critical = 80;
        assert!(a.check().is_err());
        a.disk_critical = 95;
        a.disk_stop = 95;
        assert!(a.check().is_err(), "the stop above the critical threshold");
        a.stop_recordings = false;
        assert!(a.check().is_ok(), "no stop: not checked");
        a.disk_warn = 0;
        assert!(a.check().is_err());
    }

    #[test]
    fn checks() {
        let mut a = AlertSettings::default();
        assert!(a.check().is_ok());
        a.email_to = "ops@example.com, regie@example.com".into();
        assert!(a.check().is_err());
        a.smtp_host = "smtp.example.com".into();
        a.smtp_from = "strata@example.com".into();
        assert!(a.check().is_ok());
        assert_eq!(recipients(&a.email_to), ["ops@example.com", "regie@example.com"]);
        a.email_to = "x@y.z>\r\nRCPT TO:<evil@example.com".into();
        assert!(a.check().is_err());
        a.email_to.clear();
        a.webhook = "ftp://x".into();
        assert!(a.check().is_err());
        assert_eq!(encoded("plain"), "plain");
        assert!(encoded("Entrée coupée").starts_with("=?UTF-8?B?"));
    }

    #[test]
    fn teams_gets_an_adaptive_card() {
        for url in [
            "https://prod-12.westeurope.logic.azure.com:443/workflows/abc/triggers/manual/paths/invoke?api-version=2016-06-01",
            "https://default123.0a.environment.api.powerplatform.com:443/powerautomate/automations/direct/workflows/abc/triggers/manual/paths/invoke",
            "https://contoso.webhook.office.com/webhookb2/abc/IncomingWebhook/def/ghi",
        ] {
            assert!(is_teams(url), "{url}");
        }
        for url in ["https://hooks.slack.com/services/T/B/X", "https://discord.com/api/webhooks/1/x", "https://evil.example.com/logic.azure.com"] {
            assert!(!is_teams(url), "{url}");
        }
        let c = teams_card("⚠️ [regie] Entrée SDI 1 : plus de signal");
        assert_eq!(c["attachments"][0]["contentType"], "application/vnd.microsoft.card.adaptive");
        assert_eq!(c["attachments"][0]["content"]["body"][0]["text"], "⚠️ [regie] Entrée SDI 1 : plus de signal");
    }
}
