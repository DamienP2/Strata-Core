//! Le catalogue des applis Strata (Bibliothèque) : les dépôts connus (`catalog.json`, dans le Core)
//! et ceux trouvés tout seuls — tout dépôt `StrataApp-*` du propriétaire du dépôt du Core (son nom,
//! son icône lus dans sa `strata-app.toml`) —, et pour chacun ce que GitHub en dit — sa
//! description, sa dernière release qui accepte ce Core — et s'il est déjà installé ici.
//! N'y figurent que les applis installables (une release qui accepte ce Core) ou déjà installées.
//! L'installation passe par l'installateur habituel.
//!
//! GitHub limite les appels sans clé (60 par heure) : les réponses sont gardées une heure, et la
//! clé d'une appli installée (ou celle du dépôt du Core) sert quand il y en a une.
use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::{
    api::{blocking, require, ApiResult},
    auth::CurrentUser,
    install::{agent, gh_get, pick},
    state::Shared,
};

const KEEP: Duration = Duration::from_secs(3600);

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Entry {
    pub repo: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    /// Une phrase, si le dépôt n'a pas de description sur GitHub.
    #[serde(default)]
    pub summary: String,
}

pub fn entries() -> Vec<Entry> {
    serde_json::from_str(include_str!("../catalog.json")).expect("catalog.json")
}

/// Le préfixe des dépôts d'applis trouvés tout seuls.
pub const PREFIX: &str = "StrataApp-";

/// Les dépôts `StrataApp-*` de `owner` : ses dépôts publics, et ceux que chaque clé laisse voir
/// (GitHub ne liste un dépôt privé que pour `/user/repos`, avec une clé qui y a accès). Nom et
/// icône d'après leur `strata-app.toml`, sinon d'après le nom du dépôt.
/// Chaque dépôt vient avec la clé qui l'a fait voir.
fn discover(api: &str, owner: &str, keys: &[String]) -> Vec<(Entry, String)> {
    let a = agent();
    // (le dépôt, sa description, la clé qui l'a fait voir)
    let mut seen: Vec<(String, String, String)> = Vec::new();
    let mut list_pages = |base: &str, key: &str| {
        for page in 1..=5 {
            let url = format!("{base}{}per_page=100&page={page}", if base.contains('?') { '&' } else { '?' });
            let Some(list) = gh_get(&a, &url, owner, key, "application/vnd.github+json")
                .ok()
                .and_then(|mut r| r.body_mut().with_config().limit(8 << 20).read_to_vec().ok())
                .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
            else {
                break;
            };
            let n = list.len();
            for r in list {
                let (Some(full), Some(name)) = (r["full_name"].as_str(), r["name"].as_str()) else { continue };
                let mine = full.split('/').next().is_some_and(|o| o.eq_ignore_ascii_case(owner));
                if !mine || r["archived"].as_bool() == Some(true) || !name.to_ascii_lowercase().starts_with(&PREFIX.to_ascii_lowercase()) {
                    continue;
                }
                if !seen.iter().any(|(f, _, _)| f.eq_ignore_ascii_case(full)) {
                    seen.push((full.to_string(), r["description"].as_str().unwrap_or("").to_string(), key.to_string()));
                }
            }
            if n < 100 {
                break;
            }
        }
    };
    let first = keys.iter().find(|k| !k.is_empty()).cloned().unwrap_or_default();
    list_pages(&format!("{api}/users/{owner}/repos"), &first);
    let mut done: Vec<&str> = Vec::new();
    for k in keys.iter().filter(|k| !k.is_empty()) {
        if !done.contains(&k.as_str()) {
            done.push(k);
            list_pages(&format!("{api}/user/repos?affiliation=owner,collaborator,organization_member"), k);
        }
    }
    seen.into_iter()
        .map(|(full, summary, key)| {
            let short = full.split('/').nth(1).map(|n| n[PREFIX.len().min(n.len())..].to_string()).unwrap_or_default();
            let mut e = Entry { repo: full.clone(), name: short, icon: String::new(), summary };
            if let Some(toml) = app_toml(&a, api, &full, &key) {
                if let Some(n) = toml.get("name").and_then(|v| v.as_str()) {
                    e.name = n.to_string();
                }
                if let Some(i) = toml.get("icon").and_then(|v| v.as_str()) {
                    e.icon = i.to_string();
                }
            }
            if let Some(l) = app_logo(&a, api, &full, &key) {
                e.icon = l;
            }
            (e, key)
        })
        .collect()
}

/// Oublie ce que GitHub a dit (une clé vient de changer).
pub fn forget() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// La fiche `strata-app.toml` d'un dépôt (sa branche par défaut).
fn app_toml(a: &ureq::Agent, api: &str, repo: &str, key: &str) -> Option<toml::Table> {
    let mut r = gh_get(a, &format!("{api}/repos/{repo}/contents/strata-app.toml"), repo, key, "application/vnd.github.raw+json").ok()?;
    let text = r.body_mut().with_config().limit(1 << 16).read_to_string().ok()?;
    text.parse::<toml::Table>().ok()
}

/// Le logo d'un dépôt (`logo.svg`, sa branche par défaut), en adresse `data:`.
fn app_logo(a: &ureq::Agent, api: &str, repo: &str, key: &str) -> Option<String> {
    let mut r = gh_get(a, &format!("{api}/repos/{repo}/contents/logo.svg"), repo, key, "application/vnd.github.raw+json").ok()?;
    strata_core::manifest::logo_url(&r.body_mut().with_config().limit(64 << 10).read_to_vec().ok()?)
}

/// Les applis du catalogue : celles de `catalog.json`, puis celles trouvées (sans doublon).
pub fn merged(mut known: Vec<Entry>, found: Vec<Entry>) -> Vec<Entry> {
    for f in found {
        if !known.iter().any(|k| k.repo.eq_ignore_ascii_case(&f.repo)) {
            known.push(f);
        }
    }
    known
}

/// Ce que GitHub dit d'un dépôt.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct Remote {
    description: String,
    /// L'identifiant de l'appli (release.json) et sa dernière version qui accepte ce Core.
    app: Option<String>,
    version: Option<String>,
    /// Pourquoi il n'y a rien à installer (pas encore de release Strata, Core trop ancien…).
    error: Option<String>,
}

/// (quand, les applis du catalogue, ce que GitHub a dit de chaque dépôt).
type Looked = (Instant, Vec<Entry>, Vec<(String, Remote)>);
static CACHE: Mutex<Option<Looked>> = Mutex::new(None);

fn look(api: &str, repo: &str, key: &str) -> Remote {
    let a = agent();
    let description = gh_get(&a, &format!("{api}/repos/{repo}"), repo, key, "application/vnd.github+json")
        .ok()
        .and_then(|mut r| r.body_mut().with_config().limit(1 << 20).read_to_vec().ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["description"].as_str().map(String::from))
        .unwrap_or_default();
    match pick(&a, api, repo, key) {
        Ok((_, file)) => Remote { description, app: Some(file.name), version: Some(file.version.to_string()), error: None },
        Err(e) => Remote { description, error: Some(e), ..Default::default() },
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ask {
    /// Relire GitHub, sans attendre l'heure.
    refresh: bool,
}

async fn index(State(s): State<Shared>, CurrentUser(me): CurrentUser, Query(q): Query<Ask>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let cached = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(at, _, _)| !q.refresh && at.elapsed() < KEEP)
        .map(|(at, l, v)| (*at, l.clone(), v.clone()));
    let sources = s.installer.sources();
    let (checked_at, list, remote) = match cached {
        Some(c) => c,
        None => {
            let api = s.installer.api();
            let core_key = s.installer.core_key();
            // Les dépôts StrataApp-* du propriétaire du dépôt du Core.
            let owner = s.config.load().updates.core_repo.split('/').next().unwrap_or("DamienP2").to_string();
            // Les clés connues : celle du Core, puis celles des applis installées.
            let mut keys = vec![core_key.clone()];
            keys.extend(sources.values().map(|src| src.key.clone()).filter(|k| !k.is_empty()));
            let api2 = api.clone();
            let found = blocking(move || discover(&api2, &owner, &keys)).await?;
            let found_keys: Vec<(String, String)> = found.iter().map(|(e, k)| (e.repo.clone(), k.clone())).collect();
            let list = merged(entries(), found.into_iter().map(|(e, _)| e).collect());
            let wanted: Vec<(String, String)> = list
                .iter()
                .map(|e| {
                    let key = sources
                        .values()
                        .find(|src| src.repo.eq_ignore_ascii_case(&e.repo))
                        .map(|src| src.key.clone())
                        .filter(|k| !k.is_empty())
                        .or_else(|| found_keys.iter().find(|(r, _)| r.eq_ignore_ascii_case(&e.repo)).map(|(_, k)| k.clone()))
                        .unwrap_or_else(|| core_key.clone());
                    (e.repo.clone(), key)
                })
                .collect();
            let remote = blocking(move || {
                std::thread::scope(|sc| {
                    let handles: Vec<_> = wanted.iter().map(|(repo, key)| sc.spawn(|| (repo.clone(), look(&api, repo, key)))).collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect::<Vec<_>>()
                })
            })
            .await?;
            let now = Instant::now();
            *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((now, list.clone(), remote.clone()));
            (now, list, remote)
        }
    };
    let apps = s.apps.list();
    let out: Vec<Value> = list
        .iter()
        .filter_map(|e| {
            let r = remote.iter().find(|(repo, _)| repo == &e.repo).map(|(_, r)| r.clone()).unwrap_or_default();
            // Installée : venue de ce dépôt, ou du même identifiant.
            let id = sources.iter().find(|(_, src)| src.repo.eq_ignore_ascii_case(&e.repo)).map(|(id, _)| id.clone()).or(r.app.clone());
            let installed = id.as_deref().and_then(|id| apps.iter().find(|a| a.manifest.id == id));
            // Seulement ce qu'on peut installer (une release qui accepte ce Core), ou déjà là.
            if r.version.is_none() && installed.is_none() {
                return None;
            }
            Some(json!({
                "repo": e.repo,
                "name": e.name,
                "icon": e.icon,
                "description": if r.description.is_empty() { e.summary.clone() } else { r.description.clone() },
                "app": id,
                "version": r.version,
                "error": r.error,
                "installed": installed.map(|a| a.manifest.version.to_string()),
                "active": installed.is_some_and(|a| a.active),
            }))
        })
        .collect();
    Ok(Json(json!({ "apps": out, "checkedSecsAgo": checked_at.elapsed().as_secs(), "key": !s.installer.core_key().is_empty() })))
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/apps/catalog", get(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_apps_join_the_known_ones() {
        let e = |repo: &str, name: &str| Entry { repo: repo.into(), name: name.into(), icon: String::new(), summary: String::new() };
        let all = merged(vec![e("DamienP2/Strata-Cut", "LiveCut")], vec![e("DamienP2/StrataApp-Probe", "Strata Probe"), e("damienp2/strata-cut", "dup")]);
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].name, "Strata Probe");
    }

    /// Un faux GitHub : la liste des dépôts du propriétaire, et la fiche d'une appli.
    #[test]
    fn strata_app_repositories_are_found() {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming().flatten().take(16) {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let mut line = String::new();
                while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                let body = if path.starts_with("/user/repos") {
                    r#"[{"full_name":"DamienP2/StrataApp-Secret","name":"StrataApp-Secret","private":true},{"full_name":"Other/StrataApp-Else","name":"StrataApp-Else"}]"#.to_string()
                } else if path.starts_with("/users/DamienP2/repos") {
                    r#"[{"full_name":"DamienP2/StrataApp-Probe","name":"StrataApp-Probe","description":"La sonde"},{"full_name":"DamienP2/Strata-Core","name":"Strata-Core"},{"full_name":"DamienP2/StrataApp-Old","name":"StrataApp-Old","archived":true}]"#.to_string()
                } else if path == "/repos/DamienP2/StrataApp-Probe/contents/strata-app.toml" {
                    "id = \"probe\"\nname = \"Strata Probe\"\nicon = \"activity\"\n".to_string()
                } else if path == "/repos/DamienP2/StrataApp-Secret/contents/logo.svg" {
                    r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#.to_string()
                } else {
                    String::new()
                };
                let status = if body.is_empty() { "404 Not Found" } else { "200 OK" };
                let mut c = c;
                let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let found = discover(&api, "DamienP2", &[String::new()]);
        assert_eq!(found.len(), 1, "{found:?}");
        let e = &found[0].0;
        assert_eq!(
            (e.repo.as_str(), e.name.as_str(), e.icon.as_str(), e.summary.as_str()),
            ("DamienP2/StrataApp-Probe", "Strata Probe", "activity", "La sonde")
        );
        // Avec une clé : les dépôts privés qu'elle voit, du même propriétaire seulement.
        let found = discover(&api, "DamienP2", &["k".to_string()]);
        let repos: Vec<_> = found.iter().map(|(e, k)| (e.repo.as_str(), k.as_str())).collect();
        assert_eq!(repos, [("DamienP2/StrataApp-Probe", "k"), ("DamienP2/StrataApp-Secret", "k")]);
        assert_eq!(found[1].0.name, "Secret");
        // Son logo (`logo.svg`) remplace l'icône.
        assert!(found[1].0.icon.starts_with("data:image/svg+xml;base64,"), "{}", found[1].0.icon);
    }
}

#[cfg(test)]
mod catalog_file {
    #[test]
    fn the_catalog_reads() {
        let e = super::entries();
        assert!(e.len() >= 8);
        assert!(e.iter().all(|x| crate::install::parse_repo(&x.repo).is_ok() && !x.name.is_empty()));
    }
}
