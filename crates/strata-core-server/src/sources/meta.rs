//! Le libellé et le logo donnés à une source dans le Core (`source-meta.json`), repris par les
//! applis : LiveCut, Probe… affichent la source sous ce nom, avec ce logo.
//!
//! Le logo est une petite image (réduite dans le navigateur à 128 px au plus), gardée en
//! `data:` PNG, WebP ou JPEG : jamais de SVG (il pourrait porter du script).
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

/// Ce qu'on a donné à une source.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Meta {
    /// Le libellé montré dans les applis (vide : son nom d'origine).
    pub label: String,
    /// Le logo, en `data:image/…;base64,…` (vide : aucun).
    pub logo: String,
}

impl Meta {
    fn is_empty(&self) -> bool {
        self.label.is_empty() && self.logo.is_empty()
    }
}

/// Le plus gros logo accepté (après réduction, il pèse quelques Ko).
pub const MAX_LOGO: usize = 96 * 1024;
/// Le plus long libellé.
pub const MAX_LABEL: usize = 80;

fn path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("source-meta.json")
}

/// Toutes les sources renommées ou avec un logo, par clé.
pub fn load(data_dir: &Path) -> BTreeMap<String, Meta> {
    strata_core::files::read_json(&path(data_dir)).unwrap_or_default()
}

/// Un logo acceptable : une image matricielle en base64, pas trop lourde.
pub fn check_logo(logo: &str) -> Result<(), &'static str> {
    if logo.is_empty() {
        return Ok(());
    }
    if logo.len() > MAX_LOGO {
        return Err("logo too large");
    }
    let Some(b64) = ["data:image/png;base64,", "data:image/webp;base64,", "data:image/jpeg;base64,"].iter().find_map(|p| logo.strip_prefix(p)) else {
        return Err("logo must be a PNG, WebP or JPEG image");
    };
    if b64.is_empty() || !b64.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'=') {
        return Err("logo is not base64");
    }
    Ok(())
}

/// Donne (ou retire) un libellé et un logo à une source.
pub fn set(data_dir: &Path, key: &str, mut m: Meta) -> Result<(), String> {
    m.label = m.label.trim().to_string();
    if m.label.chars().count() > MAX_LABEL {
        return Err("label too long".into());
    }
    if m.label.chars().any(char::is_control) {
        return Err("label has control characters".into());
    }
    check_logo(&m.logo).map_err(str::to_string)?;
    let mut all = load(data_dir);
    if m.is_empty() {
        all.remove(key);
    } else {
        all.insert(key.to_string(), m);
    }
    strata_core::files::write_json(&path(data_dir), &all, true).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_is_a_small_raster_image() {
        assert!(check_logo("").is_ok());
        assert!(check_logo("data:image/png;base64,iVBORw0KGgo=").is_ok());
        assert!(check_logo("data:image/svg+xml;base64,PHN2Zz4=").is_err());
        assert!(check_logo("data:image/png;base64,<script>").is_err());
        assert!(check_logo(&format!("data:image/png;base64,{}", "A".repeat(MAX_LOGO))).is_err());
    }

    #[test]
    fn a_source_keeps_its_label_and_logo_until_both_are_cleared() {
        let d = std::env::temp_dir().join(format!("strata-meta-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        set(&d, "sdi/a/1", Meta { label: "  TF1 ".into(), logo: String::new() }).unwrap();
        assert_eq!(load(&d)["sdi/a/1"].label, "TF1");
        assert!(set(&d, "sdi/a/1", Meta { label: "x".repeat(MAX_LABEL + 1), logo: String::new() }).is_err());
        set(&d, "sdi/a/1", Meta::default()).unwrap();
        assert!(load(&d).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
