//! Le reste de ce qu'un studio a : ses players, la commande de ses écrans par le réseau, ses serveurs de fichiers,
//! l'habillage qu'il peut prendre, son IA.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{
    address,
    devices::{line, Recorder},
    name, valid_id,
};

/// Un player : une voie de Strata Air, un HyperDeck, un vMix. Son image arrive par l'entrée du studio qui porte son
/// identifiant (une `Line` de genre `player`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Player {
    pub id: String,
    /// `air`, `hyperdeck` ou `vmix`.
    pub kind: String,
    pub name: String,
    /// Sa voie d'Air (« B »).
    pub channel: String,
    pub address: String,
    pub user: String,
    pub password: String,
}

/// Un écran qui se commande par le réseau.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Net {
    pub on: bool,
    /// `samsung` (MDC), `lg` (écrans professionnels), `sony` (Bravia), `pjlink` (NEC, Panasonic, Epson…).
    pub brand: String,
    pub address: String,
    /// Le code de la télé (Sony : la clé partagée), le mot de passe PJLink.
    pub key: String,
    /// L'entrée où est branché le studio : `hdmi1` à `hdmi4`, `dp`, `sdi` ; vide : ne pas y toucher.
    pub input: String,
}

pub const BRANDS: [&str; 4] = ["samsung", "lg", "sony", "pjlink"];
const PLUGS: [&str; 6] = ["hdmi1", "hdmi2", "hdmi3", "hdmi4", "dp", "sdi"];

/// Un serveur de fichiers, et ce que le studio y fait.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Depot {
    pub server: String,
    /// On y prend des médias ; on y copie les tournages, dans ce dossier.
    pub read: bool,
    pub write: bool,
    pub dir: String,
}

/// Les habillages de Graphics que le studio peut prendre.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Dress {
    /// Tous ; sinon ceux de `templates`, posés dans une des zones de `layers`.
    pub all: bool,
    pub templates: Vec<String>,
    pub every: bool,
    pub layers: Vec<String>,
}

impl Default for Dress {
    fn default() -> Dress {
        Dress { all: true, templates: Vec::new(), every: true, layers: Vec::new() }
    }
}

/// L'IA du studio.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Ai {
    pub on: bool,
    /// Choisir qui on voit ; écrire la question à reprendre.
    pub direct: bool,
    pub speech: bool,
    /// Titrer et chapitrer un tournage ; préparer les questions d'une émission.
    pub chapters: bool,
    pub questions: bool,
    /// Un service de Système › IA, et un de ses modèles.
    pub provider: String,
    pub model: String,
    /// Les connecteurs MCP dont elle se sert.
    pub mcp: Vec<String>,
    /// Un assistant de l'extérieur peut lire le studio, avec cette clé.
    pub open: bool,
    pub key: String,
}

impl Default for Ai {
    fn default() -> Ai {
        Ai {
            on: true,
            direct: true,
            speech: true,
            chapters: false,
            questions: false,
            provider: String::new(),
            model: String::new(),
            mcp: Vec::new(),
            open: false,
            key: String::new(),
        }
    }
}

/// Un secret : tel quel, sans rien qui casse une ligne.
pub fn secret(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(128).collect()
}

/// Une voie de Strata Air.
pub fn voice(s: &str) -> String {
    s.trim().chars().filter(char::is_ascii_alphanumeric).take(4).collect()
}

/// `taken` : les identifiants des enregistreurs ; un média dit son lecteur par son identifiant, qu'il lise ou enregistre.
pub fn players(l: Vec<Player>, recorders: &[Recorder]) -> Result<Vec<Player>, String> {
    if l.len() > 16 {
        return Err("16 players at most".into());
    }
    let mut ids: HashSet<String> = recorders.iter().map(|r| r.id.clone()).collect();
    let mut out = Vec::new();
    for p in l {
        if !valid_id(&p.id) || !ids.insert(p.id.clone()) {
            return Err("a player has its own id".into());
        }
        let air = match p.kind.as_str() {
            "air" => true,
            "hyperdeck" | "vmix" => false,
            k => return Err(format!("not a player: {k}")),
        };
        let deck = p.kind == "hyperdeck";
        out.push(Player {
            name: name(&p.name)?,
            channel: if air { voice(&p.channel) } else { String::new() },
            address: if air { String::new() } else { address(&p.address)? },
            user: if deck { line(&p.user, 128) } else { String::new() },
            password: if deck { secret(&p.password) } else { String::new() },
            id: p.id,
            kind: p.kind,
        });
    }
    Ok(out)
}

pub fn net(n: Net) -> Result<Net, String> {
    if n.brand.is_empty() && n.address.trim().is_empty() {
        return Ok(Net::default());
    }
    let brand = if BRANDS.contains(&n.brand.as_str()) { n.brand } else { "pjlink".into() };
    let input = if PLUGS.contains(&n.input.as_str()) { n.input } else { String::new() };
    Ok(Net { on: n.on, brand, address: address(&n.address)?, key: secret(&n.key), input })
}

/// Un dossier du serveur, jamais au-dessus.
pub fn folder(dir: &str) -> String {
    let dir = line(dir, 300);
    let l: Vec<&str> = dir.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
    l.join("/")
}

pub fn depots(l: Vec<Depot>) -> Vec<Depot> {
    let mut seen = HashSet::new();
    let l = l.into_iter().map(|d| Depot { server: line(&d.server, 64), dir: folder(&d.dir), ..d });
    l.filter(|d| !d.server.is_empty() && seen.insert(d.server.clone())).take(32).collect()
}

fn ids(l: Vec<String>, most: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    l.into_iter().map(|x| line(&x, 128)).filter(|x| !x.is_empty() && seen.insert(x.clone())).take(most).collect()
}

pub fn dress(d: Dress) -> Dress {
    Dress { all: d.all, templates: ids(d.templates, 2000), every: d.every, layers: ids(d.layers, 200) }
}

pub fn ai(a: Ai) -> Result<Ai, String> {
    let key = secret(&a.key);
    // Une porte ouverte a toujours une vraie clé.
    if a.open && key.len() < 24 {
        return Err("the key of the assistant is too short".into());
    }
    Ok(Ai { provider: line(&a.provider, 64), model: line(&a.model, 128), mcp: ids(a.mcp, 16), key, ..a })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_and_their_screens() {
        let p = |id: &str, kind: &str, a: &str| Player {
            id: id.into(),
            kind: kind.into(),
            name: id.into(),
            channel: " b ".into(),
            address: a.into(),
            user: "u".into(),
            password: "p".into(),
        };
        let l = players(vec![p("a", "air", "10.0.0.1"), p("h", "hyperdeck", "10.0.0.2"), p("v", "vmix", "")], &[]).unwrap();
        assert_eq!(
            l.iter().map(|x| (x.channel.as_str(), x.address.as_str(), x.user.as_str())).collect::<Vec<_>>(),
            [("b", "", ""), ("", "10.0.0.2", "u"), ("", "", "")]
        );
        let r = [Recorder { id: "h".into(), ..Recorder::default() }];
        for bad in [vec![p("h", "air", "")], vec![p("x", "tape", "")], vec![p("x", "vmix", "a b")]] {
            assert!(players(bad, &r).is_err());
        }
        let n = net(Net { on: true, brand: "?".into(), address: " 10.0.0.3 ".into(), key: "a\nb".into(), input: "vga".into() }).unwrap();
        assert_eq!((n.brand.as_str(), n.address.as_str(), n.key.as_str(), n.input.as_str()), ("pjlink", "10.0.0.3", "ab", ""));
        assert_eq!(net(Net { on: true, ..Net::default() }).unwrap(), Net::default());
    }

    #[test]
    fn servers_dress_and_ai() {
        let d = |s: &str, dir: &str| Depot { server: s.into(), dir: dir.into(), write: true, read: false };
        assert_eq!(depots(vec![d("nas", "/A/../B/"), d("", "x"), d("nas", "y")]), [d("nas", "A/B")]);
        assert!(Dress::default().all && Ai::default().on && Ai::default().direct && !Ai::default().open);
        assert_eq!(dress(Dress { templates: vec!["a".into(), "a".into(), " ".into()], ..Dress::default() }).templates, ["a"]);
        assert!(ai(Ai { open: true, key: "court".into(), ..Ai::default() }).is_err() && ai(Ai { open: true, key: "0".repeat(32), ..Ai::default() }).is_ok());
    }
}
