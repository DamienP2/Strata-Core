//! Qui est là, et sur quelle page : chaque onglet ouvert dit au Core sa page et s'il sert
//! (`POST /api/presence`, à chaque changement et toutes les 15 s) ; le flux `/api/events` de
//! l'onglet le garde présent tant qu'il est ouvert (un onglet caché bat moins souvent).
//!
//! Un onglet sans signe depuis 30 s, et sans flux ouvert, est parti. Plusieurs onglets d'une même
//! personne sont une seule personne (par page : active si l'un l'est). Chaque arrivée, départ,
//! changement de page ou d'état augmente la révision `presence` : les pages ouvertes relisent.
use axum::{extract::State, routing::get, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::{api::ApiResult, auth::CurrentUser, logs::now_ms, state::Shared};

/// Sans signe depuis ce temps (et sans flux ouvert) : parti.
pub const GONE_MS: i64 = 30_000;

/// Un onglet ouvert.
#[derive(Clone, Debug)]
struct Tab {
    user: String,
    name: String,
    page: String,
    active: bool,
    /// Depuis quand cet état (ms) : actif depuis, ou inactif depuis la dernière action.
    since: i64,
    /// Le dernier signe (ms).
    seen: i64,
}

/// Une personne sur une page (ses onglets de cette page réunis).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Spot {
    pub page: String,
    pub active: bool,
    pub since: i64,
}

/// Une personne présente, avec ses pages (la plus récente d'abord).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub name: String,
    pub pages: Vec<Spot>,
}

#[derive(Default)]
pub struct Presence {
    /// (compte, onglet) → l'onglet.
    tabs: Mutex<HashMap<(String, String), Tab>>,
    /// (compte, onglet) → ses flux `/api/events` ouverts.
    streams: Mutex<HashMap<(String, String), u32>>,
    /// Ce que montrait la dernière liste (pour ne dire que les vrais changements).
    shape: Mutex<String>,
}

/// Ce que l'onglet dit.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Beat {
    pub tab: String,
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub active: bool,
    /// Depuis combien de temps (ms) personne n'y a touché.
    #[serde(default)]
    pub idle_ms: i64,
    /// L'onglet se ferme.
    #[serde(default)]
    pub gone: bool,
}

fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

impl Presence {
    /// Un signe d'un onglet. Vrai si ce qu'on voit a changé.
    pub fn beat(&self, user: &str, name: &str, b: &Beat, now: i64) -> bool {
        let key = (user.to_string(), clean(&b.tab, 64));
        {
            let mut tabs = self.tabs.lock().unwrap_or_else(|e| e.into_inner());
            if b.gone {
                tabs.remove(&key);
            } else {
                let page = clean(&b.page, 200);
                let idle_since = now - b.idle_ms.clamp(0, 7 * 86_400_000);
                let t = tabs.entry(key).or_insert_with(|| Tab {
                    user: user.into(),
                    name: name.into(),
                    page: page.clone(),
                    active: b.active,
                    since: now,
                    seen: now,
                });
                if t.active != b.active || t.page != page {
                    t.since = if b.active { now } else { idle_since };
                } else if !b.active {
                    t.since = idle_since;
                }
                t.active = b.active;
                t.page = page;
                t.name = name.into();
                t.seen = now;
            }
        }
        self.changed()
    }

    /// Un flux `/api/events` de l'onglet s'ouvre (`true`) ou se ferme.
    pub fn stream(&self, user: &str, tab: &str, open: bool) {
        let key = (user.to_string(), clean(tab, 64));
        let mut st = self.streams.lock().unwrap_or_else(|e| e.into_inner());
        let n = st.entry(key.clone()).or_insert(0);
        if open {
            *n += 1;
        } else {
            *n = n.saturating_sub(1);
            // Le flux fermé : l'onglet a encore 30 s (depuis son dernier signe) pour se montrer.
            if *n == 0 {
                st.remove(&key);
            }
        }
    }

    /// Retire les onglets partis. Vrai si ce qu'on voit a changé.
    pub fn sweep(&self, now: i64) -> bool {
        {
            let streams = self.streams.lock().unwrap_or_else(|e| e.into_inner());
            self.tabs.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, t| streams.contains_key(k) || now - t.seen < GONE_MS);
        }
        self.changed()
    }

    /// Les comptes qui ne sont plus là (supprimés, désactivés) : leurs onglets aussi.
    pub fn keep_users(&self, alive: impl Fn(&str) -> bool) -> bool {
        self.tabs.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, t| alive(&t.user));
        self.changed()
    }

    /// Les personnes présentes : une par compte, ses onglets réunis par page.
    pub fn people(&self) -> Vec<Person> {
        let tabs = self.tabs.lock().unwrap_or_else(|e| e.into_inner());
        let mut by: BTreeMap<String, Person> = BTreeMap::new();
        for t in tabs.values() {
            let p = by.entry(t.user.clone()).or_insert_with(|| Person { id: t.user.clone(), name: t.name.clone(), pages: Vec::new() });
            match p.pages.iter_mut().find(|s| s.page == t.page) {
                None => p.pages.push(Spot { page: t.page.clone(), active: t.active, since: t.since }),
                Some(s) => {
                    // Active si l'un des onglets l'est (depuis le premier) ; sinon inactive depuis la
                    // dernière action.
                    s.since = match (s.active, t.active) {
                        (true, true) => s.since.min(t.since),
                        (true, false) => s.since,
                        (false, true) => t.since,
                        (false, false) => s.since.max(t.since),
                    };
                    s.active |= t.active;
                }
            }
        }
        let mut out: Vec<Person> = by.into_values().collect();
        for p in &mut out {
            // La page la plus récente d'abord : une page active, puis la dernière touchée.
            p.pages.sort_by(|a, b| b.active.cmp(&a.active).then(b.since.cmp(&a.since)));
        }
        out
    }

    /// Ce qui se voit a changé depuis la dernière fois (qui, où, actif ou non).
    fn changed(&self) -> bool {
        let shape: String = self
            .people()
            .iter()
            .map(|p| format!("{}|{}|{};", p.id, p.name, p.pages.iter().map(|s| format!("{}:{}", s.page, s.active)).collect::<Vec<_>>().join(",")))
            .collect();
        let mut last = self.shape.lock().unwrap_or_else(|e| e.into_inner());
        if *last == shape {
            false
        } else {
            *last = shape;
            true
        }
    }
}

/// Garde l'onglet présent tant que son flux d'événements est ouvert.
pub struct StreamGuard {
    s: Shared,
    user: String,
    tab: String,
}

impl StreamGuard {
    pub fn open(s: &Shared, user: &str, tab: &str) -> Self {
        s.presence.stream(user, tab, true);
        StreamGuard { s: s.clone(), user: user.into(), tab: tab.into() }
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.s.presence.stream(&self.user, &self.tab, false);
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/presence", get(read).post(beat))
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "me": me.id, "people": s.presence.people() })))
}

async fn beat(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Beat>) -> ApiResult<Json<Value>> {
    if s.presence.beat(&me.id, me.name(), &b, now_ms()) {
        s.revs.bump("presence");
    }
    Ok(Json(json!({ "ok": true })))
}

/// Retire les absents toutes les 5 s.
pub fn start(s: &Shared) {
    let weak = Arc::downgrade(s);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let Some(s) = weak.upgrade() else { return };
            let gone = s.presence.sweep(now_ms());
            let users = s.auth.users();
            let left = s.presence.keep_users(|id| users.iter().any(|u| u.id == id && !u.disabled));
            if gone || left {
                s.revs.bump("presence");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(tab: &str, page: &str, active: bool, idle_ms: i64) -> Beat {
        Beat { tab: tab.into(), page: page.into(), active, idle_ms, gone: false }
    }

    #[test]
    fn a_silent_tab_leaves_after_30_s_unless_its_stream_is_open() {
        let p = Presence::default();
        assert!(p.beat("u1", "Marie", &b("t1", "/reglages/journal", true, 0), 1_000));
        assert!(!p.beat("u1", "Marie", &b("t1", "/reglages/journal", true, 0), 5_000), "nothing new to say");
        assert!(!p.sweep(30_000), "seen 25 s ago");
        assert!(p.sweep(36_000));
        assert!(p.people().is_empty());
        // Un onglet caché bat peu, mais son flux est ouvert : il reste.
        p.beat("u2", "Samir", &b("t2", "/", false, 0), 40_000);
        p.stream("u2", "t2", true);
        assert!(!p.sweep(400_000));
        assert_eq!(p.people().len(), 1);
        p.stream("u2", "t2", false);
        assert!(p.sweep(400_000));
        assert!(p.people().is_empty());
        // Fermé : parti tout de suite.
        p.beat("u3", "Julie", &b("t3", "/", true, 0), 1_000);
        assert!(p.beat("u3", "Julie", &Beat { gone: true, ..b("t3", "", false, 0) }, 2_000));
        assert!(p.people().is_empty());
    }

    #[test]
    fn several_tabs_of_one_person_are_one_person() {
        let p = Presence::default();
        p.beat("u1", "Marie", &b("a", "/reglages/journal", false, 240_000), 1_000_000);
        p.beat("u1", "Marie", &b("b", "/reglages/journal", true, 0), 1_000_000);
        p.beat("u1", "Marie", &b("c", "/reglages/applis/air", false, 60_000), 1_000_000);
        p.beat("u2", "Samir", &b("d", "/reglages/journal", false, 240_000), 1_000_000);
        p.beat("u2", "Samir", &b("e", "/reglages/journal", false, 30_000), 1_000_000);
        let people = p.people();
        assert_eq!(people.len(), 2);
        let marie = &people[0];
        assert_eq!(marie.name, "Marie");
        assert_eq!(marie.pages.len(), 2);
        assert_eq!(marie.pages[0], Spot { page: "/reglages/journal".into(), active: true, since: 1_000_000 });
        assert_eq!(marie.pages[1], Spot { page: "/reglages/applis/air".into(), active: false, since: 940_000 });
        // Inactif partout : depuis la dernière action, celle de l'onglet le plus récent.
        assert_eq!(people[1].pages, vec![Spot { page: "/reglages/journal".into(), active: false, since: 970_000 }]);
        // Un changement de page se voit ; un battement de plus, non.
        assert!(p.beat("u2", "Samir", &b("e", "/", true, 0), 1_001_000));
        assert!(!p.beat("u2", "Samir", &b("e", "/", true, 0), 1_002_000));
        assert!(p.keep_users(|id| id == "u1"));
        assert_eq!(p.people().len(), 1);
    }
}
