//! Les entrées NDI : les sources du réseau choisies dans Entrées › Nouveau (`ndiInputs` de
//! `hardware.json`). Seules elles existent dans l'application (Entrées, Routage, plugins,
//! `/api/sources`), sous la clé `ndi-in/<nom NDI>` ; une source choisie mais absente du réseau
//! reste, hors ligne, et revient seule.
//!
//! Avant, toutes les sources vues sur le réseau étaient des entrées : [`migrate`] choisit, une
//! fois, au démarrage, celles dont on se sert.
use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::HardwareConfig;

/// Le début de la clé d'une source NDI.
pub const KEY: &str = "ndi-in/";

/// Une source NDI choisie.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NdiInput {
    /// Son nom NDI complet, « MACHINE (Caméra 1) ».
    pub id: String,
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= 190 && !name.chars().any(char::is_control)
}

/// Vérifie la liste ; une source choisie deux fois n'y est qu'une fois.
pub fn check(list: &mut Vec<NdiInput>) -> Result<(), String> {
    let mut seen = HashSet::new();
    for i in list.iter_mut() {
        i.id = i.id.trim().to_string();
        if !valid(&i.id) {
            return Err("bad NDI source name".into());
        }
    }
    list.retain(|i| seen.insert(i.id.clone()));
    Ok(())
}

/// Les fichiers du Core où une source est reliée (les réglages des sources sont lus à part).
const CORE_FILES: &[&str] = &["hardware.json", "streams.json", "app-config.json"];
/// Au-delà, ce n'est pas un fichier de réglages.
const MAX_FILE: u64 = 8 << 20;
const MAX_DEPTH: usize = 6;

/// Une fois, au premier démarrage : sont choisies les sources NDI dont on se sert déjà (reliées à
/// une sortie, gardées dans les réglages d'un plugin, actives, ou avec un libellé, un logo ou un
/// réglage). Leurs clés ne changent pas. Une liste déjà là (même vide) n'est plus touchée.
pub fn migrate(data_dir: &Path) {
    let _w = super::write_lock();
    let path = HardwareConfig::path(data_dir);
    // Des réglages illisibles : la reprise attend.
    let fresh = !path.exists();
    if !fresh && strata_core::files::read_json::<HardwareConfig>(&path).is_none() {
        return;
    }
    let mut cfg = HardwareConfig::load(data_dir);
    if !fresh && cfg.ndi_inputs.is_some() {
        return;
    }
    let used = used(data_dir);
    // Un serveur neuf : rien à reprendre.
    if fresh && used.is_empty() {
        return;
    }
    let n = used.len();
    cfg.ndi_inputs = Some(used.into_iter().map(|id| NdiInput { id }).collect());
    match strata_core::files::write_json(&path, &cfg, false) {
        Ok(()) => tracing::info!("NDI : {n} sources déjà utilisées choisies comme entrées"),
        Err(e) => tracing::warn!("NDI : impossible d'enregistrer les entrées choisies : {e}"),
    }
}

/// Les noms des sources NDI dont on se sert.
fn used(data_dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (key, m) in crate::sources::meta::shared(data_dir).iter() {
        // Seulement coupée : personne ne s'en sert.
        let only_off = crate::sources::meta::Meta { enabled: None, ..m.clone() } == Default::default() && m.enabled != Some(true);
        if !only_off {
            note(key, &mut out);
        }
    }
    each_text(data_dir, &mut |x| note(x, &mut out));
    out
}

/// Chaque texte (valeurs et noms de champs) des réglages où une source est reliée : ceux du Core,
/// et ceux des plugins dans leur dossier de données (leurs entrées, leurs enregistreurs…).
pub fn each_text(data_dir: &Path, f: &mut dyn FnMut(&str)) {
    for x in CORE_FILES {
        read(&data_dir.join(x), f);
    }
    walk(&data_dir.join("app-data"), MAX_DEPTH, f);
}

fn walk(dir: &Path, depth: usize, f: &mut dyn FnMut(&str)) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    for e in list.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        if kind.is_dir() && depth > 0 {
            walk(&path, depth - 1, f);
        } else if kind.is_file() && path.extension().is_some_and(|x| x == "json") {
            read(&path, f);
        }
    }
}

fn read(path: &Path, f: &mut dyn FnMut(&str)) {
    if std::fs::metadata(path).map_or(true, |m| m.len() > MAX_FILE) {
        return;
    }
    let Ok(text) = std::fs::read(path) else { return };
    if let Ok(v) = serde_json::from_slice::<Value>(&text) {
        texts(&v, f);
    }
}

fn texts(v: &Value, f: &mut dyn FnMut(&str)) {
    match v {
        Value::String(x) => f(x),
        Value::Array(l) => l.iter().for_each(|x| texts(x, f)),
        Value::Object(o) => {
            for (k, x) in o {
                f(k);
                texts(x, f);
            }
        }
        _ => {}
    }
}

fn note(x: &str, out: &mut BTreeSet<String>) {
    let Some(name) = x.strip_prefix(KEY) else { return };
    // Le son d'une source est `<clé>/audio`.
    let name = name.strip_suffix("/audio").unwrap_or(name).trim();
    if valid(name) {
        out.insert(name.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("strata-ndi-in-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn chosen(d: &Path) -> Option<Vec<String>> {
        HardwareConfig::load(d).ndi_inputs.map(|l| l.into_iter().map(|i| i.id).collect())
    }

    #[test]
    fn the_sources_in_use_are_chosen_once() {
        let d = dir("carry");
        let put = |f: &str, v: Value| {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, serde_json::to_vec(&v).unwrap()).unwrap();
        };
        put("hardware.json", serde_json::json!({ "ndiOutputs": [{ "id": "n", "name": "N", "source": "ndi-in/REGIE (Sortie)" }] }));
        put("streams.json", serde_json::json!({ "outputs": [{ "id": "yt", "name": "YT", "source": "ndi-in/REGIE (Réseau)", "url": "rtmp://x" }] }));
        put(
            "source-meta.json",
            serde_json::json!({
                "ndi-in/REGIE (Nommée)": { "label": "Plateau" },
                "ndi-in/REGIE (Active)": { "enabled": true },
                "ndi-in/REGIE (Coupée)": { "enabled": false },
                "sdi/c/1": { "label": "x" },
            }),
        );
        put("app-data/livecut/recorders.json", serde_json::json!([{ "id": "r", "url": "ndi-in/REGIE (Enregistrée)" }]));
        put("app-data/air/sub/channels.json", serde_json::json!({ "in": { "ndi-in/REGIE (Air)/audio": 1 } }));
        let want: BTreeSet<String> = ["Sortie", "Réseau", "Nommée", "Active", "Enregistrée", "Air"].iter().map(|n| format!("REGIE ({n})")).collect();
        migrate(&d);
        assert_eq!(chosen(&d).unwrap().into_iter().collect::<BTreeSet<_>>(), want);
        assert_eq!(HardwareConfig::load(&d).ndi_outputs[0].source, "ndi-in/REGIE (Sortie)", "the links stay");
        // Une fois : une source retirée ensuite ne revient pas.
        let mut cfg = HardwareConfig::load(&d);
        cfg.ndi_inputs = Some(vec![]);
        strata_core::files::write_json(&HardwareConfig::path(&d), &cfg, false).unwrap();
        migrate(&d);
        assert_eq!(chosen(&d), Some(vec![]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_server_without_hardware_settings_keeps_its_sources() {
        let d = dir("no-hardware");
        std::fs::write(d.join("source-meta.json"), r#"{"ndi-in/PC (A)": {"enabled": true}}"#).unwrap();
        migrate(&d);
        assert_eq!(chosen(&d), Some(vec!["PC (A)".to_string()]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_is_written_without_readable_settings() {
        let d = dir("unreadable");
        migrate(&d);
        assert!(!d.join("hardware.json").exists());
        std::fs::write(d.join("hardware.json"), b"{ broken").unwrap();
        migrate(&d);
        assert_eq!(std::fs::read(d.join("hardware.json")).unwrap(), b"{ broken");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_is_chosen_once_and_checked() {
        let mut l = vec![NdiInput { id: " PC (A) ".into() }, NdiInput { id: "PC (A)".into() }];
        check(&mut l).unwrap();
        assert_eq!(l, [NdiInput { id: "PC (A)".into() }]);
        assert!(check(&mut vec![NdiInput::default()]).is_err());
    }
}
