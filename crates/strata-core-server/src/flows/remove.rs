//! Supprimer un flux d'Entrées, de Sorties ou des Mires, avec ses liaisons : tout de suite, sans
//! passer par l'enregistrement des réglages (rien d'autre n'est écrit).
//!
//! POST /api/flows/delete {"node": "s:<clé>" | "d:<id>"} → {"ok": true}
//!
//! Se suppriment : un flux ST 2110, un flux réseau, une entrée NDI choisie, une destination NDI et
//! une mire. Pas ce qui est matériel (un port SDI), écrit par un plugin, ou annoncé par le réseau
//! (AES67).
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    access::Who,
    api::{bad, blocking, require, ApiResult},
    auth::CurrentUser,
    dests::Dest,
    hardware::{Direction, HardwareConfig},
    patterns::PatternsConfig,
    state::Shared,
    streams::StreamsConfig,
};

type Refusal = (StatusCode, String);

#[derive(Deserialize)]
pub struct Body {
    node: String,
}

/// Ce qu'on supprime.
#[derive(Debug, PartialEq)]
enum Item<'a> {
    /// Un flux ST 2110, par son groupe.
    St2110(Direction, &'a str),
    NdiInput(&'a str),
    NdiOutput(&'a str),
    StreamInput(&'a str),
    StreamOutput(&'a str),
    Pattern(&'a str),
}

fn item(node: &str) -> Result<Item<'_>, Refusal> {
    let refused = || bad("this flow cannot be deleted");
    if let Some(key) = node.strip_prefix("s:") {
        return match key.split_once('/').ok_or_else(refused)? {
            ("2110in", g) => Ok(Item::St2110(Direction::Input, g)),
            ("ndi-in", n) => Ok(Item::NdiInput(n)),
            ("stream-in", id) => Ok(Item::StreamInput(id)),
            ("pattern", id) => Ok(Item::Pattern(id)),
            _ => Err(refused()),
        };
    }
    let id = node.strip_prefix("d:").ok_or_else(refused)?;
    match id.split_once(':') {
        Some(("2110", g)) => Ok(Item::St2110(Direction::Output, g)),
        Some(("ndi", n)) => Ok(Item::NdiOutput(n)),
        Some(_) => Err(refused()),
        None => Ok(Item::StreamOutput(id)),
    }
}

/// Retire de la liste ce qui répond à `is` ; rien trouvé : 404.
fn take<T>(list: &mut Vec<T>, is: impl Fn(&T) -> bool) -> Result<(), Refusal> {
    let n = list.len();
    list.retain(|x| !is(x));
    if list.len() == n {
        return Err((StatusCode::NOT_FOUND, "no such flow".into()));
    }
    Ok(())
}

/// Les noms MXL de ce qu'on supprime : ce qu'une destination envoie quand elle y est reliée.
fn names(s: &Shared, item: &Item) -> Vec<String> {
    match item {
        Item::St2110(dir, g) => {
            HardwareConfig::load(&s.data_dir).flows.iter().filter(|f| f.direction == *dir && f.group_key() == *g).map(|f| format!("2110/{}", f.id)).collect()
        }
        Item::NdiInput(n) => vec![format!("{}{n}", crate::hardware::ndi_in::KEY)],
        Item::NdiOutput(id) => vec![crate::hardware::ndi_out::out_flow(id)],
        Item::StreamInput(id) => vec![crate::streams::input_flow(id)],
        Item::StreamOutput(id) => vec![crate::streams::output_flow(id)],
        Item::Pattern(id) => vec![crate::patterns::flow(id)],
    }
}

/// Retire l'objet des réglages, relus sous leur verrou ; rend le domaine changé (`revs`).
fn erase(s: &Shared, item: &Item) -> Result<&'static str, Refusal> {
    let dir = &s.data_dir;
    match item {
        Item::St2110(..) | Item::NdiInput(_) | Item::NdiOutput(_) => {
            let _w = crate::hardware::write_lock();
            let mut hw = HardwareConfig::load(dir);
            match item {
                Item::St2110(d, g) => take(&mut hw.flows, |f| f.direction == *d && f.group_key() == *g)?,
                Item::NdiInput(n) => take(hw.ndi_inputs.get_or_insert_with(Vec::new), |i| i.id == *n)?,
                Item::NdiOutput(n) => take(&mut hw.ndi_outputs, |o| o.id == *n)?,
                _ => {}
            }
            strata_core::files::write_json(&HardwareConfig::path(dir), &hw, false).map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
            s.revs.file_seen("hardware", crate::hardware::revision(dir));
            Ok("hardware")
        }
        Item::StreamInput(_) | Item::StreamOutput(_) => {
            let _w = crate::streams::write_lock();
            let mut cfg = StreamsConfig::load(dir);
            match item {
                Item::StreamInput(id) => take(&mut cfg.inputs, |i| i.id == *id)?,
                Item::StreamOutput(id) => take(&mut cfg.outputs, |o| o.id == *id)?,
                _ => {}
            }
            cfg.save(dir).map_err(bad)?;
            Ok("streams")
        }
        Item::Pattern(id) => {
            let _w = crate::patterns::write_lock();
            let mut cfg = PatternsConfig::load(dir);
            take(&mut cfg.generators, |g| g.id == *id)?;
            cfg.save(dir).map_err(|e| bad(e.to_string()))?;
            Ok("patterns")
        }
    }
}

/// Supprime, puis coupe tout ce qui y était relié. L'objet d'abord : introuvable, rien n'est touché.
fn delete(s: &Shared, who: &Who, node: &str) -> Result<(), Refusal> {
    let item = item(node)?;
    let names = names(s, &item);
    let holder = node.strip_prefix("d:").and_then(|id| crate::dests::plugin_of(s, id));
    let changed = erase(s, &item)?;
    // Les destinations qui l'envoyaient (son image ou un de ses sons).
    let sends = |d: &Dest| names.iter().any(|n| d.source == *n || d.source == crate::streams::audio_of(n));
    for id in crate::dests::cut(s, &sends)? {
        // Déliée, elle est coupée (comme dans le Routage).
        if let Err(e) = crate::dests::set_enabled(s, &id, false) {
            tracing::warn!("{id} : toujours allumée : {}", e.1);
        }
    }
    if let Some(key) = node.strip_prefix("s:") {
        for (p, i) in crate::inputs::taken(s, who).into_iter().filter(|(_, i)| i.source == key) {
            // Un plugin arrêté ou qui refuse n'empêche pas la suppression.
            if let Err(e) = crate::inputs::set_input(s, &p, &i.id, who, "", true) {
                tracing::warn!("{p} : entrée {} toujours réglée sur {key} : {}", i.id, e.1);
            }
        }
        if let Err(e) = crate::sources::meta::update(&s.data_dir, key, |m| *m = Default::default()) {
            tracing::warn!("{key} : {e}");
        }
        s.ondemand.keep_only(|k| k != key);
    }
    if let Some(id) = node.strip_prefix("d:") {
        crate::dests::forget_channel(s, id);
    }
    crate::hardware::reconcile_inputs(s);
    crate::hardware::sap::apply(s);
    if let Some(p) = holder {
        crate::appconf::notify(s, &p);
    }
    // Les liaisons coupées touchent les destinations : matériel et flux réseau.
    for d in ["hardware", "streams", "sources", "outputs"].into_iter().chain((changed == "patterns").then_some("patterns")) {
        s.revs.bump(d);
    }
    crate::access::changed(s);
    Ok(())
}

pub async fn post_delete(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<Body>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = Who::of(&s, &me);
    let (s2, node) = (s.clone(), b.node.clone());
    blocking(move || delete(&s2, &who, &node)).await??;
    crate::nmos::apply(&s).await;
    tracing::info!("flux {} supprimé par {}", b.node, me.username);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_deleted() {
        assert_eq!(item("s:2110in/cam1").unwrap(), Item::St2110(Direction::Input, "cam1"));
        assert_eq!(item("s:ndi-in/PC (A/B)").unwrap(), Item::NdiInput("PC (A/B)"));
        assert_eq!(item("d:ndi:pgm").unwrap(), Item::NdiOutput("pgm"));
        assert_eq!(item("d:yt").unwrap(), Item::StreamOutput("yt"));
        for no in ["s:sdi/c0/1", "d:sdi:c0/1", "s:aes67/239.1.1.1:5004", "s:mxl/abc", "s:plugin/air/A", "o:air/ch:A", ""] {
            assert_eq!(item(no).unwrap_err().0, StatusCode::BAD_REQUEST, "{no}");
        }
    }
}
