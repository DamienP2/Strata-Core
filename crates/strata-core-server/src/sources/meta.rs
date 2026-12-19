//! Ce qu'on donne à une source dans le Core (`source-meta.json`) : son libellé et son logo, repris
//! par les applis (LiveCut, Probe… affichent la source sous ce nom, avec ce logo) ; si elle est
//! active (une source active est écrite en MXL en permanence et offerte aux applis, une source
//! inactive n'existe pas pour elles) ; ses plafonds de ressources.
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
    /// Active ou non ; absent : selon son genre (les sources découvertes sur le réseau, NDI et
    /// AES67, sont inactives tant qu'on ne les active pas ; les autres sont actives).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Une source AES67 active : son SDP, gardé pour la recevoir même quand son annonce manque.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sdp: String,
    /// Ses plafonds de ressources.
    #[serde(skip_serializing_if = "Limits::is_none")]
    pub limits: Limits,
    /// Épinglée (Flux › Routage) : toujours active, même non reliée (`flows::rule`). Pour un
    /// receiver ST 2110, qui n'a pas d'interrupteur ; les autres sources s'épinglent par le leur.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_active: bool,
}

impl Meta {
    fn is_empty(&self) -> bool {
        self.label.is_empty() && self.logo.is_empty() && self.enabled.is_none() && self.sdp.is_empty() && self.limits.is_none() && !self.keep_active
    }
}

/// Les plafonds d'une source, appliqués là où ils ont un sens (le décodage et les fils : un flux
/// réseau ; la bande passante : une source NDI). 0 ou vide : pas de plafond.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    /// Qui décode : `""` (au mieux), `cpu` ou `gpu`.
    pub decode: String,
    /// Fils de décodage au plus.
    pub threads: u8,
    /// Hauteur d'image au plus (l'image est réduite, ses proportions gardées).
    pub max_height: u32,
    /// Images par seconde au plus (la cadence est divisée par deux tant qu'elle dépasse).
    pub max_fps: u32,
    /// NDI : `""` (pleine qualité) ou `low` (le flux réduit de la source, bien plus léger).
    pub bandwidth: String,
}

impl Limits {
    pub fn is_none(&self) -> bool {
        *self == Limits::default()
    }

    pub fn check(&self) -> Result<(), String> {
        if !matches!(self.decode.as_str(), "" | "cpu" | "gpu") {
            return Err("decode: cpu or gpu".into());
        }
        if !matches!(self.bandwidth.as_str(), "" | "low") {
            return Err("bandwidth: low or nothing".into());
        }
        if self.threads > 64 || self.max_fps > 240 || (self.max_height != 0 && !(144..=4320).contains(&self.max_height)) {
            return Err("limit out of range".into());
        }
        Ok(())
    }

    /// Le format écrit d'une image de ce format, sous ces plafonds (largeur paire, proportions
    /// gardées ; cadence divisée par deux tant qu'elle dépasse).
    pub fn apply(&self, v: strata_mxl::Video) -> strata_mxl::Video {
        let mut v = v;
        if self.max_height > 0 && v.height > self.max_height {
            let w = (v.width as u64 * self.max_height as u64 / v.height.max(1) as u64) as u32;
            v.width = (w + 1) & !1;
            v.height = self.max_height & !1;
        }
        if self.max_fps > 0 {
            while v.rate.0 as u64 > self.max_fps as u64 * v.rate.1.max(1) as u64 && v.rate.0.is_multiple_of(2) {
                v.rate.0 /= 2;
            }
        }
        v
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
    (*shared(data_dir)).clone()
}

/// Les mêmes, sans copie (lus à chaque requête : gardés tant que le fichier ne change pas).
pub fn shared(data_dir: &Path) -> std::sync::Arc<BTreeMap<String, Meta>> {
    crate::cached::json(&path(data_dir))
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

/// Change ce qu'on a donné à une source (le reste est gardé).
pub fn update(data_dir: &Path, key: &str, f: impl FnOnce(&mut Meta)) -> Result<(), String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(data_dir);
    let mut m = all.get(key).cloned().unwrap_or_default();
    f(&mut m);
    m.limits.check()?;
    if m.is_empty() {
        all.remove(key);
    } else {
        all.insert(key.to_string(), m);
    }
    strata_core::files::write_json(&path(data_dir), &all, true).map_err(|e| e.to_string())
}

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Donne (ou retire) un libellé et un logo à une source (son état et ses plafonds sont gardés).
pub fn set(data_dir: &Path, key: &str, mut m: Meta) -> Result<(), String> {
    m.label = m.label.trim().to_string();
    if m.label.chars().count() > MAX_LABEL {
        return Err("label too long".into());
    }
    if m.label.chars().any(char::is_control) {
        return Err("label has control characters".into());
    }
    check_logo(&m.logo).map_err(str::to_string)?;
    update(data_dir, key, |x| {
        x.label = m.label;
        x.logo = m.logo;
    })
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
    fn limits_shrink_the_picture_and_halve_the_rate() {
        let v = strata_mxl::Video { width: 3840, height: 2160, rate: (50, 1), interlaced: false };
        let l = Limits { max_height: 1080, max_fps: 25, ..Default::default() };
        let w = l.apply(v);
        assert_eq!((w.width, w.height, w.rate), (1920, 1080, (25, 1)));
        let ntsc = strata_mxl::Video { width: 1280, height: 720, rate: (60000, 1001), interlaced: false };
        assert_eq!(Limits { max_fps: 30, ..Default::default() }.apply(ntsc).rate, (30000, 1001));
        assert!(Limits { decode: "fpga".into(), ..Default::default() }.check().is_err());
        assert_eq!(Limits::default().apply(v), v);
    }

    #[test]
    fn a_source_keeps_its_label_and_logo_until_both_are_cleared() {
        let d = std::env::temp_dir().join(format!("strata-meta-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        set(&d, "sdi/a/1", Meta { label: "  TF1 ".into(), ..Default::default() }).unwrap();
        assert_eq!(load(&d)["sdi/a/1"].label, "TF1");
        assert!(set(&d, "sdi/a/1", Meta { label: "x".repeat(MAX_LABEL + 1), ..Default::default() }).is_err());
        update(&d, "sdi/a/1", |m| m.enabled = Some(false)).unwrap();
        set(&d, "sdi/a/1", Meta::default()).unwrap();
        assert_eq!(load(&d)["sdi/a/1"].enabled, Some(false), "the state stays when the label goes");
        update(&d, "sdi/a/1", |m| m.enabled = None).unwrap();
        assert!(load(&d).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
