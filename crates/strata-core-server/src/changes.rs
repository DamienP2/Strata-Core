//! Les changements en attente de chaque personne (Réglages du Core) : faits dans n'importe quelle
//! page, gardés ici tant qu'elle ne les a ni enregistrés ni annulés (rechargement, autre onglet,
//! autre navigateur). Le Core ne les lit pas : la page les applique elle-même en enregistrant
//! (`web/src/changes`), par les routes de chaque réglage.
//!
//! `GET /api/me/changes` → `{"changes": [...], "at": ms}` ; `PUT` `{"changes": [...]}` les remplace.
//! Un fichier par compte, `<données>/changes/<id>.json`, lisible du seul service.
use axum::{extract::State, routing::get, Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::{
    api::{bad, blocking, ApiResult},
    auth::CurrentUser,
    state::Shared,
};

/// Au plus, par personne.
const MAX_CHANGES: usize = 500;
const MAX_BYTES: usize = 4 * 1024 * 1024;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/me/changes", get(read).put(write))
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    changes: Vec<Value>,
    #[serde(default)]
    at: i64,
}

fn path(data_dir: &Path, user: &str) -> Option<PathBuf> {
    // L'identifiant d'un compte : lettres, chiffres, tirets.
    (!user.is_empty() && user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| data_dir.join("changes").join(format!("{user}.json")))
}

fn load(data_dir: &Path, user: &str) -> Saved {
    path(data_dir, user).and_then(|p| strata_core::files::read_json(&p)).unwrap_or_default()
}

async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    let s2 = s.clone();
    let saved = blocking(move || load(&s2.data_dir, &me.id)).await?;
    Ok(Json(json!({ "changes": saved.changes, "at": saved.at })))
}

#[derive(Deserialize)]
struct Body {
    changes: Vec<Value>,
}

async fn write(State(s): State<Shared>, CurrentUser(me): CurrentUser, body: axum::body::Bytes) -> ApiResult<Json<Value>> {
    if body.len() > MAX_BYTES {
        return Err(bad("too many changes"));
    }
    let b: Body = serde_json::from_slice(&body).map_err(|e| bad(format!("bad changes: {e}")))?;
    if b.changes.len() > MAX_CHANGES {
        return Err(bad("too many changes"));
    }
    if b.changes.iter().any(|c| !c.is_object()) {
        return Err(bad("bad changes"));
    }
    let s2 = s.clone();
    let at = blocking(move || {
        let p = path(&s2.data_dir, &me.id).ok_or_else(|| bad("no such account"))?;
        if b.changes.is_empty() {
            let _ = std::fs::remove_file(&p);
            return Ok(0);
        }
        let at = crate::logs::now_ms();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| bad(format!("cannot keep the changes: {e}")))?;
        }
        strata_core::files::write_json(&p, &Saved { changes: b.changes, at }, true).map_err(|e| bad(format!("cannot keep the changes: {e}")))?;
        Ok::<_, (axum::http::StatusCode, String)>(at)
    })
    .await??;
    Ok(Json(json!({ "at": at })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_per_account() {
        let d = std::env::temp_dir().join(format!("strata-changes-{}", strata_core::new_id()));
        assert!(path(&d, "../x").is_none());
        assert!(path(&d, "").is_none());
        assert_eq!(path(&d, "u-1").unwrap(), d.join("changes/u-1.json"));
        assert!(load(&d, "u-1").changes.is_empty());
    }
}
