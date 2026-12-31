//! Le plateau d'un studio, à l'échelle (en mètres, le centre de la table à l'origine) : son décor (un fichier GLB,
//! sinon celui d'usage), sa table et ses places, ses écrans. Le Core les garde ; ses pages et celles du plugin en
//! font le modèle en trois dimensions.
//!
//! Un repère : `x` vers la droite et `z` vers le public vus de face, `y` vers le haut ; les deux murs de fond du
//! décor d'usage sont à `x` et à `z` négatifs. Une hauteur à 0 : pas encore placé, les pages lui trouvent une place.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    gear::{self, Net},
    name, valid_id, Studio,
};

/// Le plus gros décor.
pub const MOST: u64 = 60 << 20;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Decor {
    /// Son fichier (`GET /api/studios/decor/{file}`) ; vide : le décor d'usage.
    pub file: String,
    /// Le nom qu'il avait, son poids.
    pub name: String,
    pub size: u64,
    /// Où il est par rapport à la table, et combien il est tourné (degrés).
    pub x: f64,
    pub z: f64,
    pub turn: i16,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Table {
    /// `round`, `rect`, `radio` (un trapèze ouvert au milieu, [`RADIO`] places) ; `none` : elle est déjà dans le décor.
    pub shape: String,
    /// Son diamètre, ou sa longueur ; sa profondeur (`rect`, `radio`).
    pub size: f64,
    pub depth: f64,
    /// Combien elle est tournée (degrés).
    pub turn: i16,
    /// L'angle de chaque place autour de la table (degrés).
    pub places: Vec<i16>,
    /// La place du présentateur, à partir de 0.
    pub host: u8,
}

/// Les places d'une table radio, au plus.
pub const RADIO: usize = 5;

impl Default for Table {
    fn default() -> Table {
        Table { shape: "round".into(), size: 2.36, depth: 1.2, turn: 0, places: vec![139, 189, 239, 289], host: 0 }
    }
}

/// Un écran du plateau : une sortie du plugin, le canal `set-<id>` du studio.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Screen {
    pub id: String,
    pub name: String,
    /// Debout (9:16).
    pub tall: bool,
    /// La largeur de son image.
    pub width: f64,
    /// Le milieu de son image, et vers où il regarde (degrés ; 0 : le public).
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub turn: i16,
    /// Sur un pied.
    pub stand: bool,
    /// Ce qu'il montre au repos : vide, le fond de l'émission ; `black`, rien.
    pub back: String,
    pub net: Net,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Set {
    pub decor: Decor,
    pub table: Table,
    pub screens: Vec<Screen>,
}

/// Une longueur entre ces bornes, au centimètre.
pub fn metres(v: f64, from: f64, to: f64) -> f64 {
    let v = if v.is_finite() { v.clamp(from, to) } else { from.max(0.0) };
    (v * 100.0).round() / 100.0
}

/// Une position dans le studio.
pub fn at(v: f64) -> f64 {
    metres(if v.is_finite() { v } else { 0.0 }, -30.0, 30.0)
}

/// Une hauteur ; 0 : pas placé.
pub fn high(v: f64) -> f64 {
    if v > 0.0 {
        metres(v, 0.1, 15.0)
    } else {
        0.0
    }
}

pub fn angle(v: i16) -> i16 {
    v.rem_euclid(360)
}

pub fn clean(s: Set) -> Result<Set, String> {
    let d = s.decor;
    let decor = if d.file.is_empty() {
        Decor::default()
    } else if valid_file(&d.file) {
        Decor { name: super::devices::line(&d.name, 120), x: at(d.x), z: at(d.z), turn: angle(d.turn), ..d }
    } else {
        return Err("this set file does not exist".into());
    };
    let t = s.table;
    let mut table = Table {
        shape: if ["rect", "radio", "none"].contains(&t.shape.as_str()) { t.shape } else { "round".into() },
        size: metres(t.size, 0.4, 8.0),
        depth: metres(t.depth, 0.4, 5.0),
        turn: angle(t.turn),
        places: t.places.into_iter().take(16).map(angle).collect(),
        host: t.host,
    };
    if table.shape == "radio" && table.places.len() > RADIO {
        return Err(format!("{RADIO} people at most at a radio table"));
    }
    if table.places.is_empty() {
        table.places = vec![180];
    }
    table.host = table.host.min(table.places.len() as u8 - 1);
    let mut screens: Vec<Screen> = Vec::new();
    if s.screens.len() > 8 {
        return Err("8 screens at most".into());
    }
    for x in s.screens {
        if !valid_id(&x.id) || screens.iter().any(|y| y.id == x.id) {
            return Err("a screen has its own id".into());
        }
        let back = if x.back == "black" { x.back } else { String::new() };
        let net = gear::net(x.net)?;
        screens.push(Screen {
            back,
            net,
            name: name(&x.name)?,
            width: metres(x.width, 0.2, 12.0),
            x: at(x.x),
            y: high(x.y),
            z: at(x.z),
            turn: angle(x.turn),
            ..x
        });
    }
    Ok(Set { decor, table, screens })
}

pub fn dir(data: &Path) -> PathBuf {
    data.join("decors")
}

/// Le nom d'un décor gardé : ni chemin, ni autre chose.
pub fn valid_file(f: &str) -> bool {
    f.strip_suffix(".glb").is_some_and(valid_id)
}

/// Un GLB complet que les pages savent ouvrir, ou ce qui ne va pas.
pub fn check(b: &[u8]) -> Result<(), String> {
    let word = |i: usize| b.get(i..i + 4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize);
    let not = || "this is not a GLB file".to_string();
    if !b.starts_with(b"glTF") || word(4) != Some(2) {
        return Err(not());
    }
    if word(8) != Some(b.len()) {
        return Err("the file did not arrive whole".into());
    }
    let len = word(12).filter(|_| b.get(16..20) == Some(b"JSON")).ok_or_else(not)?;
    let doc: Value = b.get(20..20 + len).and_then(|j| serde_json::from_slice(j).ok()).ok_or_else(not)?;
    let list = |k: &str| doc[k].as_array().cloned().unwrap_or_default();
    let away = |v: &Value| v["uri"].as_str().is_some_and(|u| !u.starts_with("data:"));
    if list("buffers").iter().chain(&list("images")).any(away) {
        return Err("this file needs others: export everything in one GLB".into());
    }
    let packed = ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_meshopt_compression", "KHR_texture_basisu"];
    if list("extensionsRequired").iter().any(|e| packed.iter().any(|p| e == p)) {
        return Err("this file is compressed: export it without compression".into());
    }
    if list("meshes").is_empty() {
        return Err("there is nothing in this file".into());
    }
    Ok(())
}

/// Les décors dont aucun studio ne se sert, gardés une semaine : un changement en attente peut encore les prendre.
pub fn sweep(data: &Path, studios: &[Studio]) {
    let Ok(l) = std::fs::read_dir(dir(data)) else { return };
    for e in l.flatten() {
        let used = studios.iter().any(|s| e.file_name().to_str() == Some(&s.set.decor.file));
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if !used && old.is_some_and(|t| t > Duration::from_secs(7 * 86_400)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn glb(json: &str) -> Vec<u8> {
        let mut j = json.as_bytes().to_vec();
        j.resize(j.len().next_multiple_of(4), b' ');
        let mut b = b"glTF".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend((20 + j.len() as u32).to_le_bytes());
        b.extend((j.len() as u32).to_le_bytes());
        b.extend(b"JSON");
        b.extend(j);
        b
    }

    #[test]
    fn a_decor_is_one_whole_file() {
        let ok = glb(r#"{"asset":{"version":"2.0"},"meshes":[{}],"buffers":[{"byteLength":4}]}"#);
        assert_eq!(check(&ok), Ok(()));
        assert!(check(b"PK\x03\x04").is_err() && check(&ok[..ok.len() - 4]).is_err() && check(&glb("{")).is_err());
        assert!(check(&glb(r#"{"meshes":[{}],"images":[{"uri":"mur.png"}]}"#)).unwrap_err().contains("others"));
        assert!(check(&glb(r#"{"meshes":[{}],"extensionsRequired":["KHR_draco_mesh_compression"]}"#)).unwrap_err().contains("compressed"));
        assert!(check(&glb(r#"{"meshes":[]}"#)).is_err());
        assert!(valid_file("d-1.glb") && !valid_file("../d.glb") && !valid_file("d.png") && !valid_file(".glb"));
    }

    #[test]
    fn a_set_stays_in_its_bounds() {
        let s = clean(Set {
            table: Table { shape: "?".into(), size: f64::NAN, places: vec![-10, 725], host: 9, ..Table::default() },
            screens: vec![Screen { id: "mur".into(), name: " Mur ".into(), width: 99.0, x: 1.234, y: -2.0, turn: -90, ..Screen::default() }],
            ..Set::default()
        })
        .unwrap();
        assert_eq!((s.table.shape.as_str(), s.table.size, s.table.places.as_slice(), s.table.host), ("round", 0.4, &[350, 5][..], 1));
        let x = &s.screens[0];
        assert_eq!((x.name.as_str(), x.width, x.x, x.y, x.turn), ("Mur", 12.0, 1.23, 0.0, 270));
        assert!(clean(Set { decor: Decor { file: "../x".into(), ..Decor::default() }, ..Set::default() }).is_err());
        let radio = |n: usize| clean(Set { table: Table { shape: "radio".into(), turn: -45, places: vec![0; n], ..Table::default() }, ..Set::default() });
        assert_eq!(radio(5).unwrap().table.turn, 315);
        assert!(radio(6).is_err());
        // Un studio d'avant a le plateau d'usage.
        assert_eq!(serde_json::from_str::<Set>("{}").unwrap(), Set::default());
    }
}
