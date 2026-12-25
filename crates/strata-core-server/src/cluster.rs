//! Plusieurs serveurs, un seul cockpit (brief § 4 bis).
//!
//! - **Identité** : chaque serveur a une clé Ed25519 (`<données>/server-key.pk8`, privée) ; son
//!   identifiant est tiré de sa clé publique.
//! - **Rattacher** : le maître donne un code d'invitation (une fois, 10 minutes) ; le membre l'envoie
//!   avec sa clé publique, le maître répond avec la sienne. Les deux messages sont scellés par le code
//!   (HMAC) : sans lui, personne ne s'interpose. Ensuite, chaque requête entre eux est signée.
//! - **Battement** : le membre ouvre la connexion vers le maître (jamais l'inverse) toutes les 3 s :
//!   son nom, ses applis actives et leur état, ses problèmes en cours, son MOS (sa Newsroom, ses
//!   appareils). Le maître répond avec ses groupes et le MOS de tous les serveurs (le sien, celui
//!   des membres) : chacun sait quelles Newsroom tournent ailleurs et quels appareils les suivent.
//!   Sans battement depuis 10 s, le membre est injoignable.
//! - **Connexion unique** : sans session, un membre renvoie au maître, qui renvoie aussitôt avec un
//!   jeton signé (identité, groupes, 60 s, une fois). Le maître tombé, le membre garde ses comptes
//!   locaux (secours).
//! - **Détacher** : depuis le maître ou depuis le membre ; le membre redevient autonome.
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path as UrlPath, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
    signature::{self, Ed25519KeyPair, KeyPair},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{self, CurrentUser, MaybeUser, User},
    logs::now_ms,
    sso::enc,
    state::{AppState, Shared},
};

mod rooms;

/// Validité d'un code d'invitation.
const INVITE_TTL: Duration = Duration::from_secs(600);
/// Un membre sans battement depuis ce temps est injoignable.
const UP_FOR: Duration = Duration::from_secs(10);
const BEAT_EVERY: Duration = Duration::from_secs(3);
/// Écart d'horloge toléré sur une requête signée, et durée d'un jeton de connexion.
const SKEW_MS: i64 = 60_000;
const TOKEN_MS: i64 = 60_000;
const STATE_COOKIE: &str = "strata_cluster_state";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub name: String,
    /// L'adresse de son Core (`https://strata02.regie.fr/`).
    pub url: String,
    /// Sa clé publique (base64url).
    pub key: String,
    pub joined: i64,
    /// L'adresse IP d'où il parle au maître (relevée au rattachement et à chaque battement) : le
    /// maître le joint par elle, son nom ne se résolvant peut-être pas ici.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addr: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MasterRef {
    pub id: String,
    pub name: String,
    pub url: String,
    pub key: String,
    /// L'autorité du maître (HTTPS fait par Strata), pour vérifier son certificat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<String>,
    pub joined: i64,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
struct ClusterFile {
    members: Vec<Member>,
    master: Option<MasterRef>,
}

/// Le dernier battement d'un membre (côté maître).
#[derive(Clone)]
struct Live {
    at: Instant,
    beat: Beat,
}

/// Ce qu'un membre dit de lui toutes les 3 s.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Beat {
    pub name: String,
    pub version: String,
    pub apps: Vec<BeatApp>,
    pub problems: usize,
    /// Son MOS : sa Newsroom, ses appareils.
    pub mos: crate::mos::PeerMos,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BeatApp {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub url: String,
    pub up: bool,
}

pub struct Cluster {
    path: PathBuf,
    key: Ed25519KeyPair,
    /// L'identifiant de ce serveur (tiré de sa clé publique).
    pub id: String,
    file: Mutex<ClusterFile>,
    invites: Mutex<Vec<(String, Instant)>>,
    live: Mutex<HashMap<String, Live>>,
    /// Côté membre : le dernier battement réussi, la dernière erreur.
    master_ok: Mutex<Option<Instant>>,
    master_error: Mutex<Option<String>>,
    /// Côté membre : l'avance de l'horloge du maître sur la sienne (ms), relevée à chaque réponse
    /// signée du maître. Les dates échangées sont celles du maître : un écart d'horloge entre les
    /// deux serveurs (PTP d'un côté, NTP de l'autre) n'empêche rien.
    skew: std::sync::atomic::AtomicI64,
    /// Les jetons de connexion déjà servis (une fois chacun).
    used: Mutex<HashMap<String, i64>>,
    /// Les signatures de requêtes déjà reçues (pas de rejeu pendant leur minute de validité).
    seen: Mutex<HashMap<String, i64>>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha256(b: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, b).as_ref())
}

/// Un code d'invitation lisible : 10 caractères sans ambiguïté, « ABCD-EFGH-JK ».
fn new_code() -> String {
    const ALPHA: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut b = [0u8; 10];
    let _ = SystemRandom::new().fill(&mut b);
    let s: String = b.iter().map(|x| ALPHA[(*x as usize) % ALPHA.len()] as char).collect();
    format!("{}-{}-{}", &s[..4], &s[4..8], &s[8..])
}

fn clean_code(c: &str) -> String {
    c.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

fn mac(code: &str, body: &[u8]) -> String {
    let k = hmac::Key::new(hmac::HMAC_SHA256, clean_code(code).as_bytes());
    hex(hmac::sign(&k, body).as_ref())
}

fn mac_ok(code: &str, body: &[u8], given: &str) -> bool {
    let k = hmac::Key::new(hmac::HMAC_SHA256, clean_code(code).as_bytes());
    let Some(tag) = (0..given.len() / 2).map(|i| u8::from_str_radix(given.get(i * 2..i * 2 + 2)?, 16).ok()).collect::<Option<Vec<u8>>>() else { return false };
    hmac::verify(&k, body, &tag).is_ok()
}

fn verify(key_b64: &str, msg: &[u8], sig_b64: &str) -> bool {
    let (Ok(key), Ok(sig)) = (B64.decode(key_b64), B64.decode(sig_b64)) else { return false };
    signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(msg, &sig).is_ok()
}

/// Ce qu'on signe d'une requête : méthode, chemin, date, empreinte du corps.
fn request_msg(method: &str, path: &str, date: i64, body: &[u8]) -> Vec<u8> {
    format!("{method}\n{path}\n{date}\n{}", sha256(body)).into_bytes()
}

fn response_msg(date: i64, body: &[u8]) -> Vec<u8> {
    format!("RESPONSE\n{date}\n{}", sha256(body)).into_bytes()
}

impl Cluster {
    pub fn load(data_dir: &Path) -> Self {
        let key_path = data_dir.join("server-key.pk8");
        let key = std::fs::read(&key_path).ok().and_then(|b| Ed25519KeyPair::from_pkcs8(&b).ok()).unwrap_or_else(|| {
            let pk8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("a server key");
            let _ = std::fs::create_dir_all(data_dir);
            if let Err(e) = strata_core::files::write_atomic(&key_path, pk8.as_ref(), true) {
                tracing::warn!("impossible de garder la clé du serveur : {e}");
            }
            Ed25519KeyPair::from_pkcs8(pk8.as_ref()).expect("a server key")
        });
        let id = sha256(key.public_key().as_ref())[..12].to_string();
        let path = data_dir.join("cluster.json");
        let file = strata_core::files::read_json(&path).unwrap_or_default();
        Cluster {
            path,
            key,
            id,
            file: Mutex::new(file),
            invites: Mutex::default(),
            live: Mutex::default(),
            master_ok: Mutex::default(),
            master_error: Mutex::default(),
            skew: std::sync::atomic::AtomicI64::new(0),
            used: Mutex::default(),
            seen: Mutex::default(),
        }
    }

    /// L'heure du maître (ms) : la sienne sur le maître, corrigée de l'écart relevé sur un membre.
    pub fn clock(&self) -> i64 {
        now_ms() + self.skew.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Avance l'horloge de ce serveur (essais : un maître pas à l'heure).
    #[doc(hidden)]
    pub fn shift_clock(&self, ms: i64) {
        self.skew.fetch_add(ms, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn public_key(&self) -> String {
        B64.encode(self.key.public_key().as_ref())
    }

    fn sign(&self, msg: &[u8]) -> String {
        B64.encode(self.key.sign(msg).as_ref())
    }

    fn save(&self, f: &ClusterFile) -> Result<(), String> {
        strata_core::files::write_json(&self.path, f, false).map_err(|e| format!("cannot save the servers: {e}"))
    }

    pub fn master(&self) -> Option<MasterRef> {
        self.file.lock().unwrap_or_else(|e| e.into_inner()).master.clone()
    }

    pub fn members(&self) -> Vec<Member> {
        self.file.lock().unwrap_or_else(|e| e.into_inner()).members.clone()
    }

    /// Côté membre : le maître a répondu il y a moins de 10 s.
    pub fn master_up(&self) -> bool {
        self.master_ok.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < UP_FOR)
    }

    /// Côté maître : les membres joignables, avec leur dernier battement.
    pub fn live_members(&self) -> Vec<(Member, Option<Beat>)> {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        self.members()
            .into_iter()
            .map(|m| {
                let b = live.get(&m.id).filter(|l| l.at.elapsed() < UP_FOR).map(|l| l.beat.clone());
                (m, b)
            })
            .collect()
    }

    /// Vérifie une requête signée par un membre : son identifiant.
    fn check_member(&self, method: &str, path: &str, headers: &HeaderMap, body: &[u8]) -> Result<Member, (StatusCode, String)> {
        let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let (id, date, sig) = (get("x-strata-server"), get("x-strata-date").parse::<i64>().unwrap_or(0), get("x-strata-signature"));
        if (self.clock() - date).abs() > SKEW_MS {
            return Err((StatusCode::UNAUTHORIZED, "the clocks of the two servers differ by more than a minute".into()));
        }
        let Some(m) = self.members().into_iter().find(|m| m.id == id) else {
            return Err((StatusCode::GONE, "unknown server".into()));
        };
        if !verify(&m.key, &request_msg(method, path, date, body), &sig) {
            return Err((StatusCode::UNAUTHORIZED, "bad signature".into()));
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.clock();
        seen.retain(|_, at| now - *at <= 2 * SKEW_MS);
        if seen.insert(sig, now).is_some() {
            return Err((StatusCode::UNAUTHORIZED, "this request was already received".into()));
        }
        Ok(m)
    }

    /// Côté membre : vérifie une requête signée par son maître.
    fn check_master(&self, method: &str, path: &str, headers: &HeaderMap, body: &[u8]) -> Result<MasterRef, (StatusCode, String)> {
        let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let (id, date, sig) = (get("x-strata-server"), get("x-strata-date").parse::<i64>().unwrap_or(0), get("x-strata-signature"));
        if (self.clock() - date).abs() > SKEW_MS {
            return Err((StatusCode::UNAUTHORIZED, "the clocks of the two servers differ by more than a minute".into()));
        }
        let Some(m) = self.master().filter(|m| m.id == id) else {
            return Err((StatusCode::GONE, "unknown server".into()));
        };
        if !verify(&m.key, &request_msg(method, path, date, body), &sig) {
            return Err((StatusCode::UNAUTHORIZED, "bad signature".into()));
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.clock();
        seen.retain(|_, at| now - *at <= 2 * SKEW_MS);
        if seen.insert(sig, now).is_some() {
            return Err((StatusCode::UNAUTHORIZED, "this request was already received".into()));
        }
        Ok(m)
    }

    /// Une réponse signée par ce serveur.
    fn signed(&self, status: StatusCode, v: Value) -> Response {
        let body = v.to_string().into_bytes();
        let date = self.clock();
        let sig = self.sign(&response_msg(date, &body));
        let mut res = (status, [(header::CONTENT_TYPE, "application/json")], body).into_response();
        res.headers_mut().insert("x-strata-date", HeaderValue::from(date));
        if let Ok(v) = HeaderValue::from_str(&sig) {
            res.headers_mut().insert("x-strata-signature", v);
        }
        res
    }
}

// ---------- Les appels vers le maître (côté membre) ----------

/// Le client HTTP vers les autres serveurs, gardé (connexions et TLS réutilisés d'un battement à
/// l'autre). Leurs certificats ne sont pas vérifiés : le rattachement est scellé par le code, puis
/// chaque requête et chaque réponse est signée par la clé du serveur.
fn agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
                .timeout_global(Some(Duration::from_secs(5)))
                .http_status_as_error(false)
                .proxy(None)
                .user_agent(format!("strata-core/{}", strata_core::VERSION))
                .build()
                .into()
        })
        .clone()
}

/// L'adresse d'un membre pour le joindre : son adresse, avec l'IP d'où il parle quand on la connaît
/// (son nom ne se résout peut-être pas ici ; son certificat n'est pas vérifié, voir `call_member`).
fn reach(m: &Member) -> String {
    let Some(ip) = m.addr.as_deref().filter(|a| !a.is_empty()) else { return m.url.clone() };
    let (scheme, rest) = m.url.split_once("://").unwrap_or(("http", m.url.as_str()));
    let (auth, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let port = if auth.ends_with(']') { None } else { auth.rsplit_once(':').map(|(_, p)| p).filter(|p| p.chars().all(|c| c.is_ascii_digit())) };
    let host = if ip.contains(':') { format!("[{ip}]") } else { ip.to_string() };
    match port {
        Some(p) => format!("{scheme}://{host}:{p}/{path}"),
        None => format!("{scheme}://{host}/{path}"),
    }
}

fn join_url(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

/// Un appel signé au maître : (statut, corps), réponse vérifiée. Refusé pour l'heure, il repart
/// aussitôt une fois, calé sur celle de la réponse.
fn call_master(c: &Cluster, m: &MasterRef, path: &str, body: &Value) -> Result<(u16, Value), String> {
    let before = c.skew.load(std::sync::atomic::Ordering::Relaxed);
    let r = call_master_once(c, m, path, body)?;
    let moved = (c.skew.load(std::sync::atomic::Ordering::Relaxed) - before).abs() > SKEW_MS / 2;
    if r.0 == 401 && moved {
        return call_master_once(c, m, path, body);
    }
    Ok(r)
}

fn call_master_once(c: &Cluster, m: &MasterRef, path: &str, body: &Value) -> Result<(u16, Value), String> {
    let bytes = body.to_string().into_bytes();
    let date = c.clock();
    let sig = c.sign(&request_msg("POST", path, date, &bytes));
    // Son certificat n'est pas vérifié (joint par une adresse IP, un nom qu'il ne couvre pas, une
    // autorité inconnue ici) : la signature de la réponse suffit, comme vers un membre.
    let res = agent()
        .post(&join_url(&m.url, path))
        .header("content-type", "application/json")
        .header("x-strata-server", &c.id)
        .header("x-strata-date", &date.to_string())
        .header("x-strata-signature", &sig)
        .send(&bytes[..])
        .map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    let rdate: i64 = res.headers().get("x-strata-date").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let rsig = res.headers().get("x-strata-signature").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let rbody = res.into_body().read_to_vec().map_err(|e| e.to_string())?;
    if !verify(&m.key, &response_msg(rdate, &rbody), &rsig) {
        return Err(format!("the answer of {} is not signed by it (HTTP {status})", m.name));
    }
    // Son heure, signée : la nôtre s'y cale pour les prochains échanges.
    c.skew.store(rdate - now_ms(), std::sync::atomic::Ordering::Relaxed);
    Ok((status, serde_json::from_slice(&rbody).unwrap_or(Value::Null)))
}

// ---------- Les appels vers un membre (côté maître) ----------

/// Un appel signé à un membre, réponse vérifiée par sa clé. Son certificat n'est pas vérifié
/// (HTTPS fait par Strata, sans autorité connue du maître) : la signature de la réponse suffit.
fn call_member(c: &Cluster, m: &Member, path: &str, body: &Value, wait: Duration) -> Result<(u16, Value), String> {
    let bytes = body.to_string().into_bytes();
    let date = c.clock();
    let sig = c.sign(&request_msg("POST", path, date, &bytes));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
        .timeout_global(Some(wait))
        .http_status_as_error(false)
        .build()
        .into();
    let res = agent
        .post(&join_url(&reach(m), path))
        .header("content-type", "application/json")
        .header("x-strata-server", &c.id)
        .header("x-strata-date", &date.to_string())
        .header("x-strata-signature", &sig)
        .send(&bytes[..])
        .map_err(|e| e.to_string())?;
    let status = res.status().as_u16();
    let rdate: i64 = res.headers().get("x-strata-date").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let rsig = res.headers().get("x-strata-signature").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let rbody = res.into_body().read_to_vec().map_err(|e| e.to_string())?;
    if (c.clock() - rdate).abs() > SKEW_MS || !verify(&m.key, &response_msg(rdate, &rbody), &rsig) {
        return Err(format!("the answer of {} is not signed by it (HTTP {status})", m.name));
    }
    Ok((status, serde_json::from_slice(&rbody).unwrap_or(Value::Null)))
}

/// Côté maître : pour chaque membre, les applis permises à cette personne ; None quand le membre
/// ne répond pas (ou est d'une version qui ne sait pas) : ses applis sont alors toutes montrées.
pub async fn members_access(s: &Shared, who: &crate::access::Who) -> HashMap<String, Option<Vec<String>>> {
    let body = json!({ "who": who });
    let calls = s.cluster.live_members().into_iter().filter(|(_, b)| b.as_ref().is_some_and(|b| !b.apps.is_empty())).map(|(m, _)| {
        let (s, body) = (s.clone(), body.clone());
        async move {
            let id = m.id.clone();
            let r = match tokio::task::spawn_blocking(move || call_member(&s.cluster, &m, "/api/cluster/access", &body, Duration::from_millis(2500))).await {
                Ok(Ok(r)) => Some(r),
                Ok(Err(e)) => {
                    tracing::debug!("who has access on {id}: {e}");
                    None
                }
                Err(_) => None,
            };
            let apps = r.filter(|(st, _)| *st == 200).and_then(|(_, v)| serde_json::from_value::<Vec<String>>(v["apps"].clone()).ok());
            (id, apps)
        }
    });
    futures_util::future::join_all(calls).await.into_iter().collect()
}

/// Côté membre : les applis permises à une personne connectée au maître.
async fn access(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(e) = s.cluster.check_master("POST", "/api/cluster/access", &headers, &body) {
        return e.into_response();
    }
    #[derive(Deserialize)]
    struct Ask {
        who: crate::access::Who,
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(&body) else {
        return s.cluster.signed(StatusCode::BAD_REQUEST, json!({ "error": "bad request" }));
    };
    let local: Vec<_> = s.apps.list().into_iter().filter(|a| a.active && a.compatible).collect();
    let ok = crate::access::filter(&s.data_dir, local, &ask.who).await;
    s.cluster.signed(StatusCode::OK, json!({ "apps": ok.iter().map(|a| a.manifest.id.clone()).collect::<Vec<_>>() }))
}

/// Ce que le membre dit de lui.
async fn beat_of(s: &Shared) -> Beat {
    let cfg = s.config.load();
    let host = member_host(s);
    let mut apps = Vec::new();
    for a in s.apps.list().into_iter().filter(|a| a.active && a.compatible) {
        let up = crate::supervisor::answers(a.manifest.port).await;
        apps.push(BeatApp {
            url: cfg.app_url_at(&a.manifest.id, a.manifest.port, host.as_deref()),
            id: a.manifest.id,
            name: a.manifest.name,
            icon: a.manifest.icon,
            up,
        });
    }
    let s2 = s.clone();
    let mos = tokio::task::spawn_blocking(move || crate::mos::peer_mos(&s2)).await.unwrap_or_default();
    Beat { name: cfg.name.clone(), version: strata_core::VERSION.into(), apps, problems: s.alerts.active().len(), mos }
}

/// Le nom (et le port) sous lequel ce membre s'est rattaché : `strata02.regie.fr:8080`.
pub(crate) fn member_host(s: &AppState) -> Option<String> {
    s.config.load().member_url.as_deref().and_then(|u| u.split("://").nth(1)).map(|r| r.trim_end_matches('/').to_string())
}

/// Le membre bat toutes les 3 s tant que le Core tourne.
pub fn start(s: &Shared) {
    let weak: Weak<AppState> = Arc::downgrade(s);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(BEAT_EVERY).await;
            let Some(s) = weak.upgrade() else { return };
            let Some(m) = s.cluster.master() else { continue };
            let beat = beat_of(&s).await;
            let s2 = s.clone();
            let r = tokio::task::spawn_blocking(move || call_master(&s2.cluster, &m, "/api/cluster/beat", &json!(beat))).await;
            match r {
                Ok(Ok((200, v))) => {
                    *s.cluster.master_ok.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
                    *s.cluster.master_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    // Les groupes du maître, et son nom.
                    let groups: Vec<(String, String)> = v["groups"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|g| Some((g["id"].as_str()?.to_string(), g["name"].as_str()?.to_string())))
                        .collect();
                    let accounts: Option<HashMap<String, bool>> = serde_json::from_value(v["accounts"].clone()).ok();
                    let s2 = s.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Some(new) = s2.groups.mirror(groups) {
                            tracing::info!("groupes du maître copiés");
                            // Comme un groupe créé ici : aucun accès tant qu'on ne le lui donne pas.
                            for id in &new {
                                crate::appconf::close_to_new_group(&s2, id);
                            }
                        }
                        // Un maître d'avant ne le dit pas.
                        if let Some(a) = accounts {
                            s2.auth.follow_master(&a);
                        }
                    })
                    .await;
                    // Le MOS des autres serveurs ; le maître, joint par l'adresse où on l'a rattaché.
                    let master_host = s.cluster.master().map(|m| host_of(&m.url)).unwrap_or_default();
                    let peers: Vec<crate::mos::Peer> = serde_json::from_value::<Vec<crate::mos::Peer>>(v["mos"].clone())
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|p| p.id != s.cluster.id)
                        .map(|mut p| {
                            if p.host.is_empty() {
                                p.host = master_host.clone();
                            }
                            p
                        })
                        .collect();
                    s.mos.set_peers(peers);
                    if let Some(name) = v["name"].as_str() {
                        let mut f = s.cluster.file.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(mm) = f.master.as_mut().filter(|mm| mm.name != name) {
                            mm.name = name.to_string();
                            // Écrit sous le verrou : deux changements s'écrivent dans l'ordre.
                            let _ = s.cluster.save(&f);
                            drop(f);
                        }
                    }
                }
                Ok(Ok((410, _))) => {
                    // Le maître ne nous connaît plus : détaché de là-bas.
                    tracing::warn!("détaché par le maître");
                    forget_master(&s);
                }
                Ok(Ok((code, v))) => {
                    *s.cluster.master_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.as_str().map_or_else(|| format!("HTTP {code}"), str::to_string))
                }
                Ok(Err(e)) => *s.cluster.master_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e),
                Err(_) => {}
            }
        }
    });
}

fn forget_master(s: &AppState) {
    let mut f = s.cluster.file.lock().unwrap_or_else(|e| e.into_inner());
    f.master = None;
    // Écrit sous le verrou : deux changements s'écrivent dans l'ordre.
    let _ = s.cluster.save(&f);
    drop(f);
    *s.cluster.master_ok.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *s.cluster.master_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = s.update_config(|c| {
        c.member_url = None;
        Ok(())
    });
}

// ---------- Les routes ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/cluster", get(read))
        .route("/api/cluster/invite", post(invite))
        .route("/api/cluster/enrol", post(enrol))
        .route("/api/cluster/beat", post(beat))
        .route("/api/cluster/access", post(access))
        .route("/api/cluster/leave", post(leave))
        .route("/api/cluster/members/{id}", delete(remove))
        .merge(rooms::routes())
        .route("/api/cluster/join", post(join))
        .route("/api/cluster/detach", post(detach))
        .route("/api/cluster/authorize", get(authorize))
        .route("/api/cluster/login", get(login))
        .route("/api/cluster/callback", get(callback))
}

/// Ce serveur et les autres.
async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let c = &s.cluster;
    let master = c
        .master()
        .map(|m| json!({"id": m.id, "name": m.name, "url": m.url, "joined": m.joined, "up": c.master_up(), "error": c.master_error.lock().unwrap_or_else(|e| e.into_inner()).clone()}));
    let members: Vec<Value> = c
        .live_members()
        .into_iter()
        .map(|(m, b)| json!({"id": m.id, "name": b.as_ref().map_or(m.name.clone(), |b| b.name.clone()), "url": m.url, "addr": m.addr, "joined": m.joined, "up": b.is_some(), "version": b.as_ref().map(|b| b.version.clone()), "apps": b.as_ref().map_or(0, |b| b.apps.len()), "problems": b.as_ref().map_or(0, |b| b.problems)}))
        .collect();
    Ok(Json(json!({"id": c.id, "role": if master.is_some() { "member" } else { "master" }, "master": master, "members": members})))
}

/// Un code d'invitation pour rattacher un serveur.
async fn invite(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if s.cluster.master().is_some() {
        return Err(bad("this server is a member: invite from its master"));
    }
    let code = new_code();
    let mut inv = s.cluster.invites.lock().unwrap_or_else(|e| e.into_inner());
    inv.retain(|(_, t)| t.elapsed() < INVITE_TTL);
    inv.push((code.clone(), Instant::now()));
    tracing::info!("invitation faite par {}", me.username);
    Ok(Json(json!({"code": code, "expiresAt": now_ms() + INVITE_TTL.as_millis() as i64})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Enrol {
    id: String,
    name: String,
    url: String,
    key: String,
}

/// Côté maître : un serveur se rattache avec un code. Scellé par le code dans les deux sens.
async fn enrol(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let given = headers.get("x-strata-mac").and_then(|v| v.to_str().ok()).unwrap_or_default();
    let code = {
        let mut inv = s.cluster.invites.lock().unwrap_or_else(|e| e.into_inner());
        inv.retain(|(_, t)| t.elapsed() < INVITE_TTL);
        let i = inv.iter().position(|(c, _)| mac_ok(c, &body, given));
        i.map(|i| inv.remove(i).0)
    };
    let Some(code) = code else {
        return (StatusCode::FORBIDDEN, "this code is not valid (wrong, used or expired)").into_response();
    };
    let Ok(e) = serde_json::from_slice::<Enrol>(&body) else { return (StatusCode::BAD_REQUEST, "unreadable").into_response() };
    if e.id == s.cluster.id {
        return (StatusCode::BAD_REQUEST, "a server cannot join itself").into_response();
    }
    // Son identifiant vient de sa clé : un code ne permet pas de prendre la place d'un autre membre.
    if B64.decode(&e.key).map(|k| sha256(&k)[..12].to_string()).ok().as_deref() != Some(e.id.as_str()) {
        return (StatusCode::BAD_REQUEST, "the server id does not match its key").into_response();
    }
    let member = Member {
        id: e.id.clone(),
        name: e.name.trim().chars().take(80).collect(),
        url: e.url.clone(),
        key: e.key.clone(),
        joined: now_ms(),
        addr: Some(peer.ip().to_canonical().to_string()),
    };
    {
        let mut f = s.cluster.file.lock().unwrap_or_else(|e| e.into_inner());
        f.members.retain(|m| m.id != member.id);
        f.members.push(member.clone());
        if let Err(e) = s.cluster.save(&f) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
        }
    }
    tracing::info!("{} ({}) a rejoint ce cockpit", member.name, member.url);
    let cfg = s.config.load();
    let ca = (cfg.https.mode == crate::config::HttpsMode::Strata).then(|| s.tls.ca_pem()).flatten();
    let answer = json!({"id": s.cluster.id, "name": cfg.name, "key": s.cluster.public_key(), "ca": ca}).to_string();
    let m = mac(&code, answer.as_bytes());
    ([(header::CONTENT_TYPE, "application/json".to_string()), (header::HeaderName::from_static("x-strata-mac"), m)], answer).into_response()
}

/// Le nom d'hôte d'une adresse (`https://strata02.regie.fr:8080/` → `strata02.regie.fr`).
pub(crate) fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    if let Some(v6) = auth.strip_prefix('[') {
        return v6.split(']').next().unwrap_or("").to_string();
    }
    auth.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(auth, |(h, _)| h).to_string()
}

/// Côté maître : le MOS des membres joignables (chacun joint par l'adresse de son rattachement).
fn members_mos(c: &Cluster) -> Vec<crate::mos::Peer> {
    c.live_members()
        .into_iter()
        .filter_map(|(m, b)| {
            b.map(|b| crate::mos::Peer { host: m.addr.clone().unwrap_or_else(|| host_of(&m.url)), name: b.name.clone(), id: m.id, mos: b.mos })
        })
        .collect()
}

/// Côté maître : le battement d'un membre. Répond avec le MOS de tous les serveurs (le maître,
/// les membres).
async fn beat(State(s): State<Shared>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Bytes) -> Response {
    let m = match s.cluster.check_member("POST", "/api/cluster/beat", &headers, &body) {
        Ok(m) => m,
        Err((code, e)) => return s.cluster.signed(code, json!(e)),
    };
    // L'adresse d'où il parle : gardée si elle change (DHCP, autre carte).
    let ip = peer.ip().to_canonical().to_string();
    if m.addr.as_deref() != Some(ip.as_str()) {
        let mut f = s.cluster.file.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(x) = f.members.iter_mut().find(|x| x.id == m.id) {
            x.addr = Some(ip);
            // Écrit sous le verrou : deux changements s'écrivent dans l'ordre.
            let _ = s.cluster.save(&f);
            drop(f);
        }
    }
    let b: Beat = serde_json::from_slice(&body).unwrap_or_default();
    s.cluster.live.lock().unwrap_or_else(|e| e.into_inner()).insert(m.id.clone(), Live { at: Instant::now(), beat: b });
    let groups: Vec<Value> = s.groups.list().into_iter().map(|g| json!({"id": g.id, "name": g.name})).collect();
    let members = members_mos(&s.cluster);
    s.mos.set_peers(members.clone());
    let s2 = s.clone();
    let own = tokio::task::spawn_blocking(move || crate::mos::peer_mos(&s2)).await.unwrap_or_default();
    let name = s.config.load().name.clone();
    let mut mos = vec![crate::mos::Peer { id: s.cluster.id.clone(), name: name.clone(), host: String::new(), mos: own }];
    mos.extend(members);
    let accounts: HashMap<String, bool> = s.auth.users().into_iter().filter(|u| !u.disabled).map(|u| (u.id, u.admin)).collect();
    s.cluster.signed(StatusCode::OK, json!({"name": name, "groups": groups, "mos": mos, "accounts": accounts}))
}

fn drop_member(s: &AppState, id: &str) -> Option<Member> {
    let mut f = s.cluster.file.lock().unwrap_or_else(|e| e.into_inner());
    let i = f.members.iter().position(|m| m.id == id)?;
    let m = f.members.remove(i);
    // Écrit sous le verrou : deux changements s'écrivent dans l'ordre.
    let _ = s.cluster.save(&f);
    drop(f);
    s.cluster.live.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    Some(m)
}

/// Côté maître : un membre se détache.
async fn leave(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    match s.cluster.check_member("POST", "/api/cluster/leave", &headers, &body) {
        Ok(m) => {
            drop_member(&s, &m.id);
            tracing::info!("{} a quitté ce cockpit", m.name);
            s.cluster.signed(StatusCode::OK, json!({"ok": true}))
        }
        Err((code, e)) => s.cluster.signed(code, json!(e)),
    }
}

/// Côté maître : détacher un membre.
async fn remove(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let m = drop_member(&s, &id).ok_or_else(|| bad("no such server"))?;
    tracing::info!("{} détaché par {}", m.name, me.username);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Join {
    master_url: String,
    code: String,
}

/// Côté membre : se rattacher au cockpit d'un maître.
async fn join(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap, Json(b): Json<Join>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if s.cluster.master().is_some() {
        return Err(bad("this server is already a member: detach it first"));
    }
    if !s.cluster.members().is_empty() {
        return Err(bad("this server has members: detach them first"));
    }
    let master_url = b.master_url.trim().trim_end_matches('/').to_string();
    if !(master_url.starts_with("https://") || master_url.starts_with("http://")) {
        return Err(bad("the address of the master starts with https://"));
    }
    let cfg = s.config.load();
    // L'adresse de ce Core, vue du navigateur qui l'administre (avec son port s'il en a un).
    let my_url = cfg.core_url_by(auth::host(&headers));
    let req = json!({"id": s.cluster.id, "name": cfg.name, "url": my_url, "key": s.cluster.public_key()}).to_string();
    let code = b.code.clone();
    let req_mac = mac(&code, req.as_bytes());
    let url = join_url(&master_url, "/api/cluster/enrol");
    let (status, rmac, body) = blocking(move || -> Result<(u16, String, Vec<u8>), String> {
        let res = agent()
            .post(&url)
            .header("content-type", "application/json")
            .header("x-strata-mac", &req_mac)
            .send(req.as_bytes())
            .map_err(|e| format!("cannot reach the master: {e}"))?;
        let status = res.status().as_u16();
        let m = res.headers().get("x-strata-mac").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        Ok((status, m, res.into_body().read_to_vec().map_err(|e| e.to_string())?))
    })
    .await?
    .map_err(bad)?;
    if status != 200 {
        let why = String::from_utf8_lossy(&body).into_owned();
        return Err(bad(if why.is_empty() { format!("the master answered HTTP {status}") } else { why }));
    }
    if !mac_ok(&code, &body, &rmac) {
        return Err(bad("the answer does not come from the master (sealed with another code)"));
    }
    let v: Value = serde_json::from_slice(&body).map_err(|_| bad("unreadable answer"))?;
    let m = MasterRef {
        id: v["id"].as_str().unwrap_or_default().into(),
        name: v["name"].as_str().unwrap_or_default().into(),
        url: master_url,
        key: v["key"].as_str().unwrap_or_default().into(),
        ca: v["ca"].as_str().map(str::to_string),
        joined: now_ms(),
    };
    {
        let mut f = s.cluster.file.lock().unwrap_or_else(|e| e.into_inner());
        f.master = Some(m.clone());
        s.cluster.save(&f).map_err(bad)?;
    }
    let s2 = s.clone();
    blocking(move || {
        s2.update_config(|c| {
            c.member_url = Some(my_url);
            Ok(())
        })
    })
    .await?
    .map_err(bad)?;
    tracing::info!("cockpit de {} ({}) rejoint par {}", m.name, m.url, me.username);
    Ok(Json(json!({"ok": true, "master": {"name": m.name, "url": m.url}})))
}

/// Côté membre : se détacher (le maître est prévenu s'il répond).
async fn detach(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let m = s.cluster.master().ok_or_else(|| bad("this server is not a member"))?;
    let s2 = s.clone();
    let told = blocking(move || call_master(&s2.cluster, &m, "/api/cluster/leave", &json!({})).is_ok()).await?;
    forget_master(&s);
    tracing::info!("détaché de son maître par {}", me.username);
    Ok(Json(json!({"ok": true, "told": told})))
}

// ---------- La connexion unique ----------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Token {
    iss: String,
    aud: String,
    exp: i64,
    nonce: String,
    user: TokenUser,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct TokenUser {
    id: String,
    username: String,
    display_name: String,
    admin: bool,
    groups: Vec<String>,
    lang: String,
    theme: String,
}

#[derive(Deserialize)]
struct AuthorizeQuery {
    server: String,
    state: String,
    #[serde(default)]
    next: String,
}

/// Côté maître : un membre demande qui est l'utilisateur. Connecté : retour aussitôt au membre avec
/// un jeton signé ; sinon, la connexion du cockpit d'abord, qui ramène ici.
async fn authorize(State(s): State<Shared>, MaybeUser(user): MaybeUser, headers: HeaderMap, Query(q): Query<AuthorizeQuery>) -> Response {
    let Some(m) = s.cluster.members().into_iter().find(|m| m.id == q.server) else {
        return (StatusCode::BAD_REQUEST, "unknown server").into_response();
    };
    let Some(u) = user else {
        let here = format!("/api/cluster/authorize?server={}&state={}&next={}", enc(&q.server), enc(&q.state), enc(&q.next));
        let cfg = s.config.load();
        return Redirect::to(&format!("{}?next={}", cfg.core_url_at(auth::host(&headers)), enc(&here))).into_response();
    };
    let t = Token {
        iss: s.cluster.id.clone(),
        aud: m.id.clone(),
        exp: s.cluster.clock() + TOKEN_MS,
        nonce: q.state.chars().take(64).collect(),
        user: TokenUser {
            id: u.id.clone(),
            username: u.username.clone(),
            display_name: u.display_name.clone(),
            admin: u.admin,
            groups: u.groups.clone(),
            lang: u.lang.clone(),
            theme: u.theme.clone(),
        },
    };
    let payload = B64.encode(serde_json::to_vec(&t).unwrap_or_default());
    let sig = s.cluster.sign(payload.as_bytes());
    Redirect::to(&format!("{}?token={payload}.{sig}&next={}", join_url(&m.url, "/api/cluster/callback"), enc(&q.next))).into_response()
}

#[derive(Deserialize)]
struct LoginQuery {
    #[serde(default)]
    next: String,
}

fn state_cookie(v: &str, headers: &HeaderMap) -> HeaderValue {
    let secure = if auth::is_https(headers) { "; Secure" } else { "" };
    let age = if v.is_empty() { 0 } else { 300 };
    HeaderValue::from_str(&format!("{STATE_COOKIE}={v}; Path=/api/cluster; HttpOnly; SameSite=Lax; Max-Age={age}{secure}")).expect("cookie")
}

/// Côté membre : se connecter par le maître (ou, s'il ne répond pas, ici avec un compte local).
async fn login(State(s): State<Shared>, headers: HeaderMap, Query(q): Query<LoginQuery>) -> Response {
    let cfg = s.config.load();
    let local = format!("{}?next={}", cfg.core_url_at(auth::host(&headers)), enc(&q.next));
    let Some(m) = s.cluster.master().filter(|_| s.cluster.master_up()) else {
        return Redirect::to(&format!("{local}&local=1")).into_response();
    };
    let mut b = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut b);
    let state = hex(&b);
    let url = format!("{}?server={}&state={state}&next={}", join_url(&m.url, "/api/cluster/authorize"), enc(&s.cluster.id), enc(&q.next));
    let mut res = Redirect::to(&url).into_response();
    res.headers_mut().insert(header::SET_COOKIE, state_cookie(&state, &headers));
    res
}

#[derive(Deserialize)]
struct CallbackQuery {
    token: String,
    #[serde(default)]
    next: String,
}

/// Côté membre : le maître revient avec le jeton ; la session s'ouvre ici.
async fn callback(State(s): State<Shared>, headers: HeaderMap, Query(q): Query<CallbackQuery>) -> Response {
    let fail = |why: &str| {
        tracing::warn!("connexion par le maître refusée : {why}");
        (StatusCode::FORBIDDEN, format!("sign-in through the master refused: {why}")).into_response()
    };
    let Some(m) = s.cluster.master() else { return fail("not a member") };
    let Some((payload, sig)) = q.token.split_once('.') else { return fail("unreadable token") };
    if !verify(&m.key, payload.as_bytes(), sig) {
        return fail("bad signature");
    }
    let Some(t) = B64.decode(payload).ok().and_then(|b| serde_json::from_slice::<Token>(&b).ok()) else { return fail("unreadable token") };
    let state = auth::cookie(&headers, STATE_COOKIE).unwrap_or_default();
    if t.iss != m.id || t.aud != s.cluster.id || t.exp < s.cluster.clock() || state.is_empty() || t.nonce != state {
        return fail("token not for this server, expired or not asked here");
    }
    {
        let mut used = s.cluster.used.lock().unwrap_or_else(|e| e.into_inner());
        let now = s.cluster.clock();
        used.retain(|_, exp| *exp > now);
        if used.insert(t.nonce.clone(), t.exp).is_some() {
            return fail("token already used");
        }
    }
    let u = t.user;
    let key = format!("master|{}", u.id);
    let groups: Vec<String> = u.groups.into_iter().filter(|g| s.groups.exists(g)).collect();
    let r = s.auth.edit(|list| match list.iter().position(|x| x.sso == key) {
        Some(i) => {
            let x = &mut list[i];
            if x.disabled {
                return Err("disabled".into());
            }
            x.display_name = if u.display_name.is_empty() { u.username.clone() } else { u.display_name.clone() };
            x.admin = u.admin;
            x.groups = groups.clone();
            x.lang = u.lang.clone();
            x.theme = u.theme.clone();
            Ok(x.clone())
        }
        None => {
            let mut x = User::from_directory(crate::sso::free_username(&u.username, list), u.display_name.clone(), u.admin, groups.clone(), key.clone());
            x.lang = u.lang.clone();
            x.theme = u.theme.clone();
            list.push(x.clone());
            Ok(x)
        }
    });
    let user = match r {
        Ok(u) => u,
        Err(e) if e == "disabled" => return fail("this account is disabled on this server"),
        Err(e) => return fail(&e),
    };
    tracing::info!("{} connecté par {}", user.username, m.name);
    crate::audit::sign(&s, Some(&user), "", "", "Signed in", &m.name);
    let token = s.auth.open_session(&user.id);
    let cfg = s.config.load();
    let domain = cfg.cookie_domain(auth::host(&headers));
    let mut res = Redirect::to(&cfg.safe_return(Some(&q.next))).into_response();
    res.headers_mut().insert(header::SET_COOKIE, auth::session_cookie(&token, &headers, domain.as_deref()));
    res.headers_mut().append(header::SET_COOKIE, state_cookie("", &headers));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_macs_and_signatures() {
        let code = new_code();
        assert_eq!(code.len(), 12);
        assert_eq!(clean_code(&code.to_lowercase().replace('-', " ")), clean_code(&code));
        let m = mac(&code, b"hello");
        assert!(mac_ok(&code.to_lowercase(), b"hello", &m));
        assert!(!mac_ok(&code, b"hellO", &m));
        assert!(!mac_ok("AAAA-AAAA-AA", b"hello", &m));
        let dir = std::env::temp_dir().join(format!("strata-cluster-{}", strata_core::new_id()));
        let c = Cluster::load(&dir);
        let again = Cluster::load(&dir);
        assert_eq!(c.id, again.id, "the key is kept");
        let sig = c.sign(b"msg");
        assert!(verify(&c.public_key(), b"msg", &sig));
        assert!(!verify(&c.public_key(), b"msG", &sig));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
