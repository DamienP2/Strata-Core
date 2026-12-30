//! La fiche d'une appli : `strata-app.toml`, livrée avec chaque release d'appli et posée dans
//! `<données du Core>/apps/<id>/` à l'installation.
//!
//! ```toml
//! id = "livecut"
//! name = "LiveCut"
//! version = "0.3.0"
//! icon = "scissors"   # une icône lucide
//! port = 8101         # le port interne de son service (jamais exposé : le Core relaie)
//!
//! [requires]
//! core = ">=0.1, <1"  # les versions du Core acceptées
//!
//! [run]               # facultatif : sans lui, l'appli est lancée à part (en développement)
//! command = "bin/strata-livecut"   # relatif au dossier de l'appli, ou absolu
//! args = ["serve"]
//!
//! [relay]             # facultatif
//! public = ["/output/"]  # chemins servis sans connexion (sorties pour un mélangeur…)
//!
//! [alone]             # facultatif : ce qu'un poste déclaré ouvre sans que personne ne se connecte
//! paths = ["/*/control/", "/api/"]   # ses chemins
//! rights = ["studio.run"]            # les droits du poste dans l'appli
//! asks = { call = ["call.invite"] }  # ce qu'il fait faire à d'autres plugins à travers elle
//!
//! [[storage]]         # facultatif : un espace où elle écrit ; le Core lui donne son dossier
//! id = "clips"
//! name = "Clips"
//! local = true        # écriture continue : un disque de ce serveur, ou un NAS assez rapide
//! rate = 120          # facultatif (local) : le débit d'écriture demandé à un NAS, en Mo/s
//! usage = "/strata/storage/clips"  # facultatif : le détail de l'occupation par type de fichier
//! full = "/strata/storage/full"    # facultatif : où le Core lui dit d'arrêter d'y écrire (disque plein)
//!
//! [sends]             # facultatif : elle envoie des fichiers vers les serveurs de stockage du Core
//! name = "Envois de clips"
//!
//! [reads]             # facultatif : elle lit des fichiers sur les serveurs de stockage du Core
//! name = "Lecture des players"
//!
//! [outputs]           # facultatif : elle alimente les destinations du Core qui lui sont réservées
//! name = "Sorties"
//! kinds = ["sdi", "ndi", "2110", "ip"]   # celles qu'elle sait alimenter (vide : toutes)
//! audio = false       # true : du son seulement (un flux ST 2110 son seul)
//! channels = "/strata/outputs"   # ses canaux, à qui le Core donne leurs sorties
//! live = "/strata/live"   # ce qui passe sur ses canaux en ce moment (tally, titre, temps restant)
//!
//! [inputs]            # facultatif : ses entrées, à qui le Core donne leur source
//! path = "/strata/inputs"   # GET : ses entrées ; PUT <path>/<id> : la source d'une entrée
//!
//! [studios]           # facultatif : elle fait tourner les studios du Core
//! path = "/strata/studios"  # POST : les studios ; GET : ce qui est branché
//! multiple = true     # facultatif : autant d'entrées qu'on relie de sources (POST, DELETE)
//!
//! [[rights]]          # facultatif : ses droits, donnés aux groupes du Core dans ses réglages
//! id = "clips.create"
//! group = "Clips"
//! name = "Créer des clips"
//!
//! [scopes]            # facultatif : ses droits peuvent être limités par source du Core
//! sources = true
//!
//! [mos]               # facultatif : ses objets MOS, proposés à la rédaction (NRCS) par le Core
//! objects = "/strata/mos/objects"
//! plugin = "/mos/plugin"   # sa page de plugin HTML5 pour la rédaction
//! kind = "cg"              # ce qu'il fournit : cg, video, audio, record, stream…
//! channels = "/strata/mos/channels"   # ses canaux, qu'une régie se réserve
//! create = "/strata/mos/create"       # où la rédaction lui réserve une place (un objet à remplir)
//!
//! [control]           # facultatif : ce qu'elle écoute elle-même (onglet Contrôle du Core)
//! osc = 9000          # son port OSC (UDP) par défaut
//! tcp = 9001          # son port du protocole texte (TCP) par défaut
//! tsl = 9002          # son port de tally TSL (UDP) par défaut
//! devices = ["midi"]  # les périphériques qu'elle sait ouvrir : usb, midi, gpi
//!
//! [api]               # facultatif : son API (onglet API du Core)
//! http = "/api/v1"    # le début de ses chemins HTTP (relayés par le Core : un chemin public)
//! events = "/api/v1/events"   # son WebSocket de retours
//! state = "/strata/api/state" # où le Core lit son état vivant
//!
//! [[api.commands]]    # ses commandes, telles qu'on les envoie par chaque protocole
//! id = "take"
//! group = "Antenne"
//! name = "Prendre"
//! http = "POST /{channel}/take/{item}"
//! osc = "/livecut/{channel}/take/{item}"
//! tcp = "{channel} take {item}"
//! params = [{ id = "channel", name = "Canal", choices = "channel", example = "main" }]
//!
//! [[api.vars]]        # ses retours d'état (variables)
//! id = "{channel}_onair"
//! name = "À l'antenne"
//! osc = "/livecut/state/{channel}/onair"
//!
//! [[ai]]              # facultatif : un besoin d'IA ; le Core en télécharge les modèles, elle les fait tourner
//! id = "people.matte"
//! name = "Découpe des personnes"
//! models = ["modnet-yolox", "sam2.1-tiny", "maxine-aigs"]   # ceux du catalogue du Core qu'elle sait faire tourner
//! default = "modnet-yolox"
//! notify = "/strata/ai"   # facultatif : où le Core lui dit le modèle choisi (sinon /strata/changed)
//! test = "/strata/ai/test" # facultatif : où le Core lui demande d'essayer un modèle
//! ```
//!
//! `settings = "/strata/settings"` (avant les tables) : où elle décrit ses réglages propres, que le
//! Core affiche dans ses réglages et lui renvoie.
//!
//! `convention = "/strata/convention"` (avant les tables) : où elle donne la convention d'adressage
//! multicast ST 2110 qu'elle tient (Network) ; le Core la suit pour ses flux envoyés.
//!
//! Le contrat complet (variables d'environnement, en-têtes d'identité) : docs/APPLIS.md.
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Pourquoi une fiche est refusée.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("cannot read {0}: {1}")]
    Read(String, std::io::Error),
    #[error("{0}: {1}")]
    Parse(String, toml::de::Error),
    #[error("{0}: {1}")]
    Invalid(String, String),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Requires {
    /// Les versions du Core acceptées (`>=0.1, <1`).
    pub core: VersionReq,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AppManifest {
    /// Minuscules, chiffres et tirets : c'est aussi son sous-domaine (`livecut.strata01…`).
    pub id: String,
    /// Le nom affiché (« LiveCut »).
    pub name: String,
    pub version: Version,
    /// Le nom d'une icône lucide (« scissors »), ou son logo (`logo.svg` de l'appli, en `data:`).
    #[serde(default)]
    pub icon: String,
    /// Le port interne du service de l'appli.
    pub port: u16,
    pub requires: Requires,
    /// Comment le Core lance l'appli ; absent : elle est lancée à part, le Core ne fait que la relayer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    #[serde(default)]
    pub relay: Relay,
    /// Ce qu'un poste déclaré (Core › Postes) ouvre sans que personne ne se connecte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alone: Option<Alone>,
    /// Ses pages publiques peuvent passer par Strata Gate, vers Internet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<GateDecl>,
    /// Le chemin où l'appli dit si quelqu'un y a accès (`/strata/access`) ; absent : tout le monde.
    /// Le Core l'appelle avec les en-têtes `X-Strata-*` de la personne ; l'appli répond
    /// `{"access": true|false}` (ou 403). Le cockpit ne montre que les applis permises.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<String>,
    /// Où l'appli décrit ses réglages propres (`/strata/settings`) : `GET` les sections, leurs champs
    /// et leurs valeurs ; `PUT` les valeurs changées. Le Core les affiche dans ses réglages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
    /// Elle est l'accueil du serveur (`/strata/home`) : une fois active, la page du Core y mène.
    /// `GET` → `{"public": "/p/"}`, sa page sans connexion (un chemin public), ou `{}` : aucune.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// Les espaces où elle écrit : le Core crée leur dossier, en choisit la place et la limite.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage: Vec<StorageDecl>,
    /// Elle envoie des fichiers vers les serveurs de stockage du Core (lesquels : ses réglages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sends: Option<SendsDecl>,
    /// Elle lit des fichiers sur les serveurs de stockage du Core (lesquels : ses réglages, à part
    /// de ceux où elle envoie).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<SendsDecl>,
    /// Elle alimente des destinations du Core (celles réservées pour elle, dans chaque destination).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<OutputsDecl>,
    /// Ses entrées (un recorder, une caméra…) : chacune prend une source du Core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<InputsDecl>,
    /// Elle fait tourner les studios (son onglet Studios).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studios: Option<StudiosDecl>,
    /// Ce qu'elle sait limiter par poste (`inputs`, `outputs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<String>,
    /// Parmi eux, ceux qui touchent une antenne : on y passe d'un poste qui a ce canal (page Postes), on
    /// les prépare de partout.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prep: Vec<String>,
    /// Où elle donne la convention d'adressage multicast ST 2110 qu'elle tient (Network) :
    /// `GET` → `{"convention": {…}}`. Le Core la suit pour ses flux envoyés (docs/APPLIS.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convention: Option<String>,
    /// Ses droits, que le Core donne aux groupes et lui transmet (`X-Strata-Rights`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rights: Vec<RightDecl>,
    #[serde(default)]
    pub scopes: Scopes,
    /// Ses objets MOS, que le Core propose à la rédaction (NRCS) ; absent : aucun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mos: Option<MosDecl>,
    /// Ce qu'elle écoute elle-même (OSC, TCP) et les périphériques qu'elle ouvre : onglet Contrôle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<ControlDecl>,
    /// Son API : ses commandes et ses retours d'état, montrés dans l'onglet API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<ApiDecl>,
    /// Ses unités de test (Réglages › Tests) : ce qu'elle fait tourner pour que le Core mesure ce
    /// qu'en coûte une, et la réserve qu'on lui donne ; absent : pas de ligne pour elle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<TestsDecl>,
    /// Ses besoins d'IA (Réglages › Système › IA) : pour chacun, les modèles du catalogue du Core
    /// qu'elle sait faire tourner ; le Core les télécharge et lui dit celui qui est choisi.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai: Vec<AiNeed>,
}

/// Un besoin d'IA (`[[ai]]`) : ce qu'elle fait d'un modèle, et ceux qu'elle sait faire tourner.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct AiNeed {
    /// Minuscules, chiffres, `.`, `-`, `_` (`people.matte`).
    pub id: String,
    /// Ce qu'il fait (« Découpe des personnes »).
    pub name: String,
    /// Les modèles du catalogue du Core qu'elle sait faire tourner (`modnet-yolox`), dans l'ordre montré.
    pub models: Vec<String>,
    /// Celui choisi tant qu'on n'a rien choisi ; vide : le premier.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default: String,
    /// Où le Core lui dit le modèle choisi (`POST`, le même objet que `ai.<id>` du runtime) ; absent :
    /// `POST /strata/changed`, puis elle relit son runtime.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify: Option<String>,
    /// Où le Core lui demande d'essayer un modèle téléchargé (`POST`, même objet) : elle répond
    /// `{"ms": 4.2}` (par image) ou `{"speed": 18}` (× le temps réel), ou `{"error": "…"}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
}

impl AiNeed {
    /// Le modèle choisi tant qu'on n'a rien choisi.
    pub fn default_model(&self) -> Option<&str> {
        if !self.default.is_empty() {
            Some(self.default.as_str())
        } else {
            self.models.first().map(String::as_str)
        }
    }
}

/// `[tests]` : les unités qu'elle sait faire tourner à la demande du Core.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct TestsDecl {
    /// Sa route de test (`/strata/test`) : `POST {"unit", "count", "seconds"}` fait tourner
    /// `count` unités pendant `seconds` puis répond ; `DELETE` arrête un test en cours ; `GET`
    /// donne les unités ouvertes en ce moment (`{"running": {"<unité>": 3}}`).
    pub path: String,
    pub units: Vec<TestUnit>,
}

/// Une unité de test (`[[tests.units]]`) : un canal, un invité…
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct TestUnit {
    /// Minuscules, chiffres, tirets (`channel`).
    pub id: String,
    /// Ce qu'est une unité (« canal ProRes 1080p50 »).
    pub name: String,
    /// Une icône lucide (`radio`) ; vide : celle de l'appli.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

/// Les sortes de périphériques qu'une appli peut ouvrir (`[control] devices`).
pub const DEVICE_KINDS: [&str; 3] = ["usb", "midi", "gpi"];

/// `[control]` : les ports qu'elle écoute elle-même (réglés dans le Core, qui les lui donne) et
/// les périphériques qu'elle sait ouvrir.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ControlDecl {
    /// Son port OSC (UDP) par défaut ; absent : pas d'OSC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub osc: Option<u16>,
    /// Son port du protocole texte (TCP) par défaut ; absent : pas de TCP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp: Option<u16>,
    /// Son port de tally TSL (UDP) par défaut ; absent : pas de TSL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tsl: Option<u16>,
    /// Les périphériques qu'elle ouvre : `usb` (HID), `midi`, `gpi`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
}

/// `[api]` : son API, que le Core montre (onglet API) sans rien en faire lui-même.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ApiDecl {
    /// Le début de ses chemins HTTP (`/api/v1`) : relayés par le Core, donc dans `[relay] public`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// Son WebSocket de retours d'état (`/api/v1/events`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<String>,
    /// Où le Core lit son état vivant (`GET`, voir docs/APPLIS.md).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandDecl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<VarDecl>,
}

/// Une commande de l'appli (`[[api.commands]]`) : la même par chaque protocole.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct CommandDecl {
    pub id: String,
    /// Le groupe où elle est rangée à l'écran (« Antenne »).
    pub group: String,
    pub name: String,
    pub description: String,
    /// Le verbe et le chemin, après `[api] http` : `POST /{channel}/take/{item}` (`WS` : un WebSocket).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    /// L'adresse OSC (`/livecut/{channel}/take/{item}`), suivie de ses arguments s'il y en a.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub osc: Option<String>,
    /// La ligne du protocole texte (`{channel} take {item}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    /// Le corps envoyé en HTTP, s'il y en a un (`{"name": "{value}"}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamDecl>,
    /// Un exemple de réponse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
}

/// Un paramètre d'une commande : `{id}` dans ses adresses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ParamDecl {
    pub id: String,
    pub name: String,
    /// `text`, `number` ou `bool`.
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub description: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// Une liste de son état vivant (`choices.<nom>`) où choisir la valeur (une touche assignée).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<String>,
    /// La valeur des exemples.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
}

/// Un retour d'état (`[[api.vars]]`) : une variable, une par canal quand son id en a un.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct VarDecl {
    /// `{channel}_onair` : son état vivant en donne les instances (`main_onair`).
    pub id: String,
    pub name: String,
    pub description: String,
    /// L'adresse OSC envoyée à chaque changement (`/livecut/state/{channel}/onair`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub osc: Option<String>,
}

/// `[mos]` : l'appli est un connecteur de la rédaction (le service MOS du Core) — des objets à
/// placer dans les sujets, une page de plugin HTML5, des canaux (sorties, enregistreurs, programmes).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct MosDecl {
    /// Où le Core lit ses objets (`GET`, JSON `{"objects": [...]}`) : `/strata/mos/objects`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub objects: String,
    /// Sa page de plugin HTML5 pour la rédaction (`/mos/plugin`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// Ce qu'il fournit à une émission : `cg`, `video`, `audio`, `record`, `stream`…
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Où le Core lit ses canaux (`GET`, JSON `{"channels": [{"id", "name"}]}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<String>,
    /// Où la rédaction lui réserve une place (`POST`, JSON : l'objet à remplir, ou à retirer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create: Option<String>,
    /// Où le Core lit la clé de son plugin HTML5 (`GET`, JSON `{"key": "…"}`) : ajoutée à
    /// l'adresse du plugin donnée à une rédaction d'un autre serveur, qui l'ouvre sans session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Un espace où l'appli écrit (`[[storage]]`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StorageDecl {
    /// Minuscules, chiffres, tirets : il donne la variable `STRATA_STORAGE_<ID>` et le dossier.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Écriture continue (des boucles…) : un disque de ce serveur, ou un serveur de stockage monté
    /// dont le débit d'écriture mesuré atteint `rate`.
    #[serde(default)]
    pub local: bool,
    /// Le débit d'écriture continue qu'il lui faut (Mo/s, base 1000), pour un espace `local` sur un
    /// serveur de stockage ; absent : `DEFAULT_RATE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// La clé d'un de ses réglages propres (la durée de conservation) montré avec cet espace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<String>,
    /// Facultatif : son chemin (chez elle) qui détaille l'occupation de l'espace par type de
    /// fichier, `{"parts": [{"name": "Images", "bytes": 123}]}` ; absent : pas de détail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
    /// Facultatif : son chemin (chez elle) où le Core lui dit que l'espace est plein, ou qu'il ne
    /// l'est plus (`POST {"space", "full", "dir", "free", "total"}`) : plein, elle arrête proprement
    /// d'y écrire (ses enregistrements fermés et lisibles) et n'en commence pas d'autre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<String>,
}

impl StorageDecl {
    /// Le débit d'écriture demandé à un serveur de stockage quand la fiche ne le dit pas (Mo/s).
    pub const DEFAULT_RATE: f64 = 100.0;

    /// Le débit d'écriture qu'il faut à cet espace s'il est `local` (Mo/s).
    pub fn needed_rate(&self) -> f64 {
        self.rate.filter(|r| r.is_finite() && *r > 0.0).unwrap_or(Self::DEFAULT_RATE)
    }
}

/// `[sends]` : elle envoie des fichiers vers les serveurs de stockage du Core.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SendsDecl {
    pub name: String,
}

/// `[outputs]` : elle alimente des destinations du Core (celles qui lui sont réservées).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct OutputsDecl {
    pub name: String,
    /// Les types de destinations qu'elle sait alimenter : `ip` (flux réseau), `ndi`, `sdi`, `2110` ;
    /// vide : tous.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    /// Elle n'envoie que du son : seulement les destinations sans image (un flux ST 2110 son seul).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audio: bool,
    /// Où le Core lit ses canaux (`GET`, `{"channels": [{"id", "name", "many", "outputs"}]}`) : le
    /// Core donne à chacun ses sorties (Réglages › l'appli). Absent : ses sorties, sans canal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<String>,
    /// Où elle dit ce qui passe sur ses canaux (`GET`, `{"channels": [{"id", "tally", "title",
    /// "next", "leftMs", "totalMs", "endMs", "running"}]}`) : les autres applis (Multiview) l'y
    /// lisent, à l'adresse que le Core joint à chacune de ses sources (`live`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<String>,
}

impl OutputsDecl {
    /// Peut-elle alimenter une destination de ce type (`ip`/`stream`, `ndi`, `sdi`, `2110`) ;
    /// `audio_only` : une destination sans image.
    pub fn feeds(&self, kind: &str, audio_only: bool) -> bool {
        let kind = if kind == "stream" { "ip" } else { kind };
        let typed = self.kinds.is_empty()
            || self.kinds.iter().any(|k| k.trim().eq_ignore_ascii_case(kind) || (kind == "ip" && k.trim().eq_ignore_ascii_case("stream")));
        typed && (!self.audio || audio_only)
    }
}

/// `[inputs]` : ses entrées, chacune avec sa source du Core. L'appli garde la source de chacune (la
/// même que dans ses pages) ; le Core la lit et la change chez elle.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct InputsDecl {
    /// `GET` : `{"inputs": [{"id", "name", "source", "kinds", "relay", "busy", "locked"}]}` ;
    /// `PUT <path>/<id>` `{"source", "force"}` : sa source.
    pub path: String,
    /// Autant d'entrées qu'on veut : relier une source en crée une (`POST <path>` `{"source"}` →
    /// `{"id"}`), la délier la retire (`DELETE <path>/<id>`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
}

/// `[studios]` : elle fait tourner les studios réglés dans le Core (Réglages › Strata Studio). Chacun est un
/// bloc de sa carte dans le Routage : ses entrées et ses canaux disent leur studio (`block`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct StudiosDecl {
    /// `POST` `{"studios": [...]}` à chaque changement ; `GET` : ce qui est branché.
    pub path: String,
}

/// Un droit de l'appli (`[[rights]]`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RightDecl {
    /// Minuscules, chiffres, `.`, `-`, `_` (`clips.create`).
    pub id: String,
    pub name: String,
    /// Le groupe de droits où il est rangé (« Clips »).
    #[serde(default)]
    pub group: String,
    /// Donné à tous les groupes tant qu'on n'a rien réglé.
    #[serde(default)]
    pub default: bool,
    /// D'où il vient, quand un droit plus large est séparé en plusieurs : le groupe qui avait l'un de
    /// ces droits le reçoit, une seule fois, à la mise à jour de l'appli. `"*"` : l'action était
    /// ouverte à tous ceux qui ont l'accès. Ne change plus une fois publié (il serait repris encore).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
}

/// `[scopes]` : ce par quoi ses droits peuvent être limités.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Scopes {
    /// Par source du Core et par groupe (`X-Strata-Sources`).
    #[serde(default)]
    pub sources: bool,
}

/// Les `{noms}` d'une adresse : `{` puis minuscules, chiffres ou `_`, puis `}`. Le reste (les
/// accolades d'un corps JSON fixe, `{"mode": "continuous"}`) n'en est pas.
pub fn placeholders(s: &str) -> Vec<&str> {
    s.split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}').map(|(n, _)| n))
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
        .collect()
}

/// Les verbes d'une commande HTTP (`WS` : un WebSocket).
pub const HTTP_VERBS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "WS"];

impl ApiDecl {
    fn check(&self) -> Result<(), String> {
        for (k, p) in [("http", &self.http), ("events", &self.events), ("state", &self.state)] {
            if p.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err(format!("[api] {k} must be a path (/api/v1)"));
            }
        }
        let mut seen = std::collections::HashSet::new();
        for c in &self.commands {
            if !valid_key(&c.id, ".-_") || !seen.insert(c.id.as_str()) {
                return Err(format!("[[api.commands]] ids are unique, lower-case letters, digits, . - _: {:?}", c.id));
            }
            if c.name.trim().is_empty() {
                return Err(format!("[[api.commands]] {} needs a name", c.id));
            }
            if c.http.is_none() && c.osc.is_none() && c.tcp.is_none() {
                return Err(format!("[[api.commands]] {}: http, osc or tcp", c.id));
            }
            if let Some(h) = &c.http {
                let ok = h.split_once(' ').is_some_and(|(v, p)| HTTP_VERBS.contains(&v) && p.starts_with('/') && !p.contains(' ') && !p.contains(".."));
                if !ok {
                    return Err(format!("[[api.commands]] {}: http is a verb and a path (POST /{{channel}}/take)", c.id));
                }
            }
            if c.osc.as_deref().is_some_and(|o| !o.starts_with('/')) {
                return Err(format!("[[api.commands]] {}: an OSC address starts with /", c.id));
            }
            let mut names = std::collections::HashSet::new();
            for p in &c.params {
                if !valid_key(&p.id, "_") || !names.insert(p.id.as_str()) {
                    return Err(format!("[[api.commands]] {}: parameter ids are unique, lower-case letters, digits, _: {:?}", c.id, p.id));
                }
                if !matches!(p.kind.as_str(), "" | "text" | "number" | "bool") {
                    return Err(format!("[[api.commands]] {}: a parameter is text, number or bool", c.id));
                }
            }
            for a in [&c.http, &c.osc, &c.tcp, &c.body].into_iter().flatten() {
                if let Some(n) = placeholders(a).into_iter().find(|n| !names.contains(n)) {
                    return Err(format!("[[api.commands]] {}: {{{n}}} is not one of its parameters", c.id));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for v in &self.vars {
            let bare: String = v.id.chars().filter(|c| !matches!(c, '{' | '}')).collect();
            if !valid_key(&bare, "_") || !seen.insert(v.id.as_str()) {
                return Err(format!("[[api.vars]] ids are unique, lower-case letters, digits, _ and {{names}}: {:?}", v.id));
            }
            if v.name.trim().is_empty() {
                return Err(format!("[[api.vars]] {} needs a name", v.id));
            }
        }
        Ok(())
    }
}

/// Un chemin de l'appli (`/strata/settings`) : commence par `/`, sans requête, espace ni `..`.
fn valid_path(p: &str) -> bool {
    p.starts_with('/') && !p.contains(['?', '#', ' ']) && !p.contains("..")
}

/// Un identifiant court : minuscules, chiffres et `extra`.
fn valid_key(s: &str, extra: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Run {
    /// Le programme : relatif au dossier de l'appli (`bin/strata-livecut`), ou absolu.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Ce qu'une appli ouvre par Strata Gate (ses chemins `[relay] public`, à `<appli>.<domaine de Gate>`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GateDecl {
    /// `GET` → `{"udp": "ip:port", "tcp": "ip:port", "sessions": [{"id", "name", "since", "kbps", "ms"}]}` :
    /// où porter son TURN, et qui est là. `POST <path>/cut` `{"id"}` : raccrocher.
    pub path: String,
    /// Qui passe par là, en quelques mots.
    #[serde(default)]
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Relay {
    /// Les débuts de chemin servis sans connexion (`/output/`) : le Core les relaie sans identité.
    #[serde(default)]
    pub public: Vec<String>,
}

impl Relay {
    /// Ce chemin est-il public ?
    pub fn is_public(&self, path: &str) -> bool {
        under(&self.public, path)
    }
}

/// Ce qu'un poste déclaré ouvre sans que personne ne se connecte (une tablette de studio) : le Core le
/// relaie au nom du poste, avec ces droits. Un ordinateur inconnu voit un code, à donner à un
/// administrateur qui l'ajoute dans Postes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Alone {
    /// Les débuts de chemin ouverts au poste.
    pub paths: Vec<String>,
    /// Ses droits dans l'appli (des `[[rights]]` de cette fiche).
    #[serde(default)]
    pub rights: Vec<String>,
    /// Ce que le poste peut faire faire à d'autres plugins à travers celui-ci : par plugin, des droits
    /// de ce plugin-là.
    #[serde(default)]
    pub asks: std::collections::BTreeMap<String, Vec<String>>,
}

impl Alone {
    pub fn opens(&self, path: &str) -> bool {
        under(&self.paths, path)
    }
}

/// Un début de chemin d'une fiche : ni `/`, ni que des `*`, ce serait tout ouvrir.
fn start(p: &str) -> bool {
    p.starts_with('/') && !p.contains("..") && p.split('/').any(|s| !s.is_empty() && s != "*")
}

/// Ce chemin est-il sous l'un de ces débuts ?
/// Un chemin ambigu (`..`, `.`, `//`, `\`, ou ces signes encodés en %) ne l'est jamais : l'appli
/// pourrait le ramener à une adresse privée (`/output/../api`).
fn under(starts: &[String], path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let ambiguous = path.contains("//")
        || path.contains('\\')
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || path.split('/').any(|seg| seg == "." || seg == "..");
    if ambiguous {
        return false;
    }
    // Segment par segment : `/health` couvre `/health` et `/health/…`, pas `/healthX` ; `*` est un segment
    // quelconque (`/*/regie` : la régie de chaque studio).
    starts.iter().any(|p| {
        let mut at = path.split('/');
        let mut want = p.trim_end_matches('/').split('/');
        want.all(|w| at.next().is_some_and(|seg| w == seg || (w == "*" && !seg.is_empty())))
    })
}

/// Le logo d'une appli (`logo.svg`) en adresse `data:`, qui voyage avec son nom partout où son
/// icône va ; rien s'il n'est pas un SVG ou s'il est trop gros.
pub fn logo_url(svg: &[u8]) -> Option<String> {
    use base64::Engine;
    let head = String::from_utf8_lossy(&svg[..svg.len().min(512)]).to_ascii_lowercase();
    if svg.len() > 64 << 10 || !head.contains("<svg") {
        return None;
    }
    Some(format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg)))
}

impl AppManifest {
    /// Lit et vérifie une fiche.
    pub fn parse(text: &str, origin: &str) -> Result<Self, ManifestError> {
        let m: AppManifest = toml::from_str(text).map_err(|e| ManifestError::Parse(origin.to_string(), e))?;
        m.check().map_err(|e| ManifestError::Invalid(origin.to_string(), e))?;
        Ok(m)
    }

    /// Lit `strata-app.toml` dans un dossier d'appli.
    pub fn read(dir: &Path) -> Result<Self, ManifestError> {
        let path = dir.join("strata-app.toml");
        let origin = path.display().to_string();
        let text = std::fs::read_to_string(&path).map_err(|e| ManifestError::Read(origin.clone(), e))?;
        let mut m = Self::parse(&text, &origin)?;
        // Son logo, s'il en apporte un (`logo.svg` à côté de sa fiche) : il remplace l'icône.
        if let Some(l) = std::fs::read(dir.join("logo.svg")).ok().and_then(|b| logo_url(&b)) {
            m.icon = l;
        }
        Ok(m)
    }

    fn check(&self) -> Result<(), String> {
        valid_id(&self.id)?;
        if self.name.trim().is_empty() {
            return Err("the app needs a name".into());
        }
        if self.port < 1024 {
            return Err("the app's port must be 1024 or more".into());
        }
        if let Some(a) = &self.access {
            if !a.starts_with('/') || a.contains(['?', '#', ' ']) {
                return Err("access must be a path (/strata/access)".into());
            }
        }
        if let Some(run) = &self.run {
            if run.command.trim().is_empty() {
                return Err("[run] needs a command".into());
            }
        }
        if let Some(p) = self.relay.public.iter().find(|p| !start(p)) {
            return Err(format!("[relay] public paths start with / and are not / alone: {p:?}"));
        }
        if let Some(a) = &self.alone {
            if a.paths.is_empty() || a.paths.iter().any(|p| !start(p) || p.starts_with("/strata")) {
                return Err("[alone] paths start with / and are not / alone".into());
            }
            if let Some(r) = a.rights.iter().find(|r| !self.rights.iter().any(|x| x.id == **r)) {
                return Err(format!("[alone] rights are declared in [[rights]]: {r:?}"));
            }
        }
        if self.settings.as_deref().is_some_and(|p| !valid_path(p)) {
            return Err("settings must be a path (/strata/settings)".into());
        }
        if self.home.as_deref().is_some_and(|p| !valid_path(p)) {
            return Err("home must be a path (/strata/home)".into());
        }
        if let Some(m) = &self.mos {
            if !m.objects.is_empty() && !valid_path(&m.objects) {
                return Err("[mos] objects must be a path (/strata/mos/objects)".into());
            }
            if m.objects.is_empty() && m.plugin.is_none() && m.channels.is_none() {
                return Err("[mos] needs objects, plugin or channels".into());
            }
            if m.channels.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err("[mos] channels must be a path (/strata/mos/channels)".into());
            }
            if m.create.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err("[mos] create must be a path (/strata/mos/create)".into());
            }
            if m.key.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err("[mos] key must be a path (/strata/mos/key)".into());
            }
            if m.kind.len() > 24 || !m.kind.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
                return Err("[mos] kind is a short lowercase word (cg, video, stream…)".into());
            }
            if m.plugin.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err("[mos] plugin must be a path (/mos/plugin)".into());
            }
        }
        if let Some(o) = &self.outputs {
            if o.channels.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err("[outputs] channels must be a path (/strata/outputs)".into());
            }
            if o.live.as_deref().is_some_and(|p| !valid_path(p)) {
                return Err("[outputs] live must be a path (/strata/live)".into());
            }
        }
        if self.inputs.as_ref().is_some_and(|i| !valid_path(&i.path)) {
            return Err("[inputs] path must be a path (/strata/inputs)".into());
        }
        if self.studios.as_ref().is_some_and(|i| !valid_path(&i.path)) {
            return Err("[studios] path must be a path (/strata/studios)".into());
        }
        if let Some(c) = &self.control {
            if [c.osc, c.tcp, c.tsl].into_iter().flatten().any(|p| p < 1024) {
                return Err("[control] ports are 1024 or more".into());
            }
            if c.osc.is_some() && c.osc == c.tsl {
                return Err("[control] osc and tsl are two UDP ports".into());
            }
            if let Some(d) = c.devices.iter().find(|d| !DEVICE_KINDS.contains(&d.as_str())) {
                return Err(format!("[control] devices are usb, midi or gpi: {d:?}"));
            }
        }
        if let Some(a) = &self.api {
            a.check()?;
        }
        if let Some(t) = &self.tests {
            if !valid_path(&t.path) {
                return Err("[tests] path must be a path (/strata/test)".into());
            }
            let mut seen = std::collections::HashSet::new();
            for u in &t.units {
                if !valid_key(&u.id, "-") || !seen.insert(u.id.as_str()) {
                    return Err(format!("[[tests.units]] ids are unique, lower-case letters, digits and dashes: {:?}", u.id));
                }
                if u.name.trim().is_empty() {
                    return Err(format!("[[tests.units]] {} needs a name", u.id));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for st in &self.storage {
            if !valid_key(&st.id, "-") || !seen.insert(st.id.as_str()) {
                return Err(format!("[[storage]] ids are unique, lower-case letters, digits and dashes: {:?}", st.id));
            }
            if st.name.trim().is_empty() {
                return Err(format!("[[storage]] {} needs a name", st.id));
            }
            if st.full.as_deref().is_some_and(|p| !p.starts_with('/')) {
                return Err(format!("[[storage]] {}: full is a path that starts with /", st.id));
            }
            if st.rate.is_some_and(|r| !r.is_finite() || r <= 0.0 || r > 100_000.0) {
                return Err(format!("[[storage]] {}: rate is in MB/s, more than 0", st.id));
            }
        }
        let mut seen = std::collections::HashSet::new();
        for n in &self.ai {
            if !valid_key(&n.id, ".-_") || !seen.insert(n.id.as_str()) {
                return Err(format!("[[ai]] ids are unique, lower-case letters, digits, . - _: {:?}", n.id));
            }
            if n.name.trim().is_empty() {
                return Err(format!("[[ai]] {} needs a name", n.id));
            }
            if n.models.is_empty() || n.models.len() > 32 || n.models.iter().any(|m| !valid_key(m, ".-_")) {
                return Err(format!("[[ai]] {}: models are 1 to 32 ids of the Core's catalogue", n.id));
            }
            if !n.default.is_empty() && !n.models.contains(&n.default) {
                return Err(format!("[[ai]] {}: default is one of its models", n.id));
            }
            for (k, p) in [("notify", &n.notify), ("test", &n.test)] {
                if p.as_deref().is_some_and(|p| !valid_path(p)) {
                    return Err(format!("[[ai]] {}: {k} must be a path (/strata/ai)", n.id));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for r in &self.rights {
            if !valid_key(&r.id, ".-_") || !seen.insert(r.id.as_str()) {
                return Err(format!("[[rights]] ids are unique, lower-case letters, digits, . - _: {:?}", r.id));
            }
            if r.name.trim().is_empty() {
                return Err(format!("[[rights]] {} needs a name", r.id));
            }
            if let Some(w) = r.was.iter().find(|w| *w != "*" && !valid_key(w, ".-_")) {
                return Err(format!("[[rights]] {}: was lists the ids of older rights, or \"*\": {w:?}", r.id));
            }
        }
        Ok(())
    }

    /// Cette appli accepte-t-elle ce Core ?
    pub fn accepts(&self, core: &Version) -> bool {
        accepts(&self.requires.core, core)
    }
}

/// `core` est-il dans la plage ? Une préversion du Core est acceptée comme la version qu'elle précède
/// (`0.2.0-rc.1` passe `>=0.2`), ce que semver refuse par défaut.
pub fn accepts(req: &VersionReq, core: &Version) -> bool {
    if req.matches(core) {
        return true;
    }
    if !core.pre.is_empty() {
        let release = Version::new(core.major, core.minor, core.patch);
        return req.matches(&release);
    }
    false
}

/// Un identifiant d'appli : 2 à 32 minuscules, chiffres ou tirets, commençant par une lettre.
pub fn valid_id(id: &str) -> Result<(), String> {
    let ok = (2..=32).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(format!("invalid app id: {id:?} (2 to 32 lower-case letters, digits or dashes)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVECUT: &str = r#"
id = "livecut"
name = "LiveCut"
version = "0.3.0"
icon = "scissors"
port = 8101

[requires]
core = ">=0.1, <1"
"#;

    #[test]
    fn test_units_are_declared() {
        let m = AppManifest::parse(&format!("{LIVECUT}[tests]\npath = \"/strata/test\"\n[[tests.units]]\nid = \"channel\"\nname = \"canal 1080p50\"\n"), "t")
            .unwrap();
        let t = m.tests.unwrap();
        assert_eq!((t.path.as_str(), t.units[0].id.as_str(), t.units[0].name.as_str()), ("/strata/test", "channel", "canal 1080p50"));
        assert!(AppManifest::parse(&format!("{LIVECUT}[tests]\npath = \"x\"\n"), "t").is_err());
        assert_eq!(AppManifest::parse(&format!("home = \"/strata/home\"\n{LIVECUT}"), "t").unwrap().home.as_deref(), Some("/strata/home"));
        assert!(AppManifest::parse(&format!("home = \"home\"\n{LIVECUT}"), "t").is_err());
        assert!(AppManifest::parse(&format!("{LIVECUT}[tests]\npath = \"/t\"\n[[tests.units]]\nid = \"A\"\nname = \"a\"\n"), "t").is_err());
    }

    #[test]
    fn ai_needs_are_declared() {
        let ai = "[[ai]]\nid = \"people.matte\"\nname = \"Découpe\"\nmodels = [\"modnet-yolox\", \"sam2.1-tiny\"]\ndefault = \"sam2.1-tiny\"\nnotify = \"/strata/ai\"\n";
        let m = AppManifest::parse(&format!("{LIVECUT}{ai}"), "t").unwrap();
        assert_eq!((m.ai[0].id.as_str(), m.ai[0].default_model(), m.ai[0].notify.as_deref()), ("people.matte", Some("sam2.1-tiny"), Some("/strata/ai")));
        let first = AiNeed { models: vec!["a".into()], ..Default::default() };
        assert_eq!(first.default_model(), Some("a"));
        // Un défaut qui n'est pas l'un de ses modèles, aucun modèle, un chemin qui n'en est pas un.
        assert!(AppManifest::parse(&format!("{LIVECUT}{}", ai.replace("default = \"sam2.1-tiny\"", "default = \"x\"")), "t").is_err());
        assert!(AppManifest::parse(&format!("{LIVECUT}[[ai]]\nid = \"a\"\nname = \"A\"\nmodels = []\n"), "t").is_err());
        assert!(AppManifest::parse(&format!("{LIVECUT}{}", ai.replace("/strata/ai", "ai")), "t").is_err());
        assert!(AppManifest::parse(&format!("{LIVECUT}{ai}{ai}"), "t").is_err());
    }

    #[test]
    fn outputs_kinds() {
        let all = OutputsDecl { name: "S".into(), ..Default::default() };
        assert!(all.feeds("sdi", false) && all.feeds("stream", false) && all.feeds("2110", true));
        let sound = OutputsDecl { name: "S".into(), audio: true, ..Default::default() };
        assert!(!sound.feeds("sdi", false) && !sound.feeds("2110", false) && sound.feeds("2110", true));
        let net = OutputsDecl { name: "S".into(), kinds: vec!["IP".into(), "ndi".into()], ..Default::default() };
        assert!(net.feeds("stream", false) && net.feeds("ndi", false) && !net.feeds("sdi", false));
        let o = AppManifest::parse(&format!("{LIVECUT}[outputs]\nname = \"S\"\nchannels = \"/strata/outputs\"\n"), "t").unwrap().outputs.unwrap();
        assert_eq!(o.channels.as_deref(), Some("/strata/outputs"));
        assert!(AppManifest::parse(&format!("{LIVECUT}[outputs]\nname = \"S\"\nchannels = \"outputs\"\n"), "t").is_err());
        let o = AppManifest::parse(&format!("{LIVECUT}[outputs]\nname = \"S\"\nlive = \"/strata/live\"\n"), "t").unwrap().outputs.unwrap();
        assert_eq!(o.live.as_deref(), Some("/strata/live"));
        assert!(AppManifest::parse(&format!("{LIVECUT}[outputs]\nname = \"S\"\nlive = \"http://x\"\n"), "t").is_err());
    }

    #[test]
    fn inputs_path() {
        let i = AppManifest::parse(&format!("{LIVECUT}[inputs]\npath = \"/strata/inputs\"\n"), "t").unwrap().inputs.unwrap();
        assert_eq!(i.path, "/strata/inputs");
        assert!(!i.multiple);
        let m = AppManifest::parse(&format!("{LIVECUT}[inputs]\npath = \"/strata/inputs\"\nmultiple = true\n"), "t").unwrap().inputs.unwrap();
        assert!(m.multiple);
        assert!(AppManifest::parse(&format!("{LIVECUT}[inputs]\npath = \"inputs\"\n"), "t").is_err());
        assert!(AppManifest::parse(LIVECUT, "t").unwrap().inputs.is_none());
    }

    #[test]
    fn an_app_brings_its_logo() {
        let d = std::env::temp_dir().join(format!("strata-logo-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("strata-app.toml"), LIVECUT).unwrap();
        assert_eq!(AppManifest::read(&d).unwrap().icon, "scissors");
        std::fs::write(d.join("logo.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).unwrap();
        assert!(AppManifest::read(&d).unwrap().icon.starts_with("data:image/svg+xml;base64,"));
        // Pas un SVG : l'icône reste.
        std::fs::write(d.join("logo.svg"), "PNG").unwrap();
        assert_eq!(AppManifest::read(&d).unwrap().icon, "scissors");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn reads_a_manifest() {
        let m = AppManifest::parse(LIVECUT, "test").unwrap();
        assert_eq!(m.id, "livecut");
        assert_eq!(m.version, Version::new(0, 3, 0));
        assert!(m.accepts(&Version::new(0, 1, 0)));
        assert!(m.accepts(&Version::new(0, 9, 4)));
        assert!(!m.accepts(&Version::new(1, 0, 0)));
        assert!(!m.accepts(&Version::new(0, 0, 9)));
        assert!(m.accepts(&Version::parse("0.2.0-rc.1").unwrap()), "a pre-release counts as its release");
        assert!(m.run.is_none());
        assert!(!m.relay.is_public("/output/a"));
    }

    #[test]
    fn run_and_public_paths() {
        let text = format!("{LIVECUT}\n[run]\ncommand = \"bin/livecut\"\nargs = [\"serve\"]\n\n[relay]\npublic = [\"/output/\", \"/health\"]\n");
        let m = AppManifest::parse(&text, "t").unwrap();
        assert_eq!(m.run.as_ref().unwrap().args, ["serve"]);
        assert!(m.relay.is_public("/output/pgm.html"));
        assert!(m.relay.is_public("/output"));
        assert!(m.relay.is_public("/health"));
        assert!(!m.relay.is_public("/api/state"));
        // Ni détour, ni préfixe sans frontière.
        assert!(!m.relay.is_public("/output/../api/state"));
        assert!(!m.relay.is_public("/output/%2e%2e/api/state"));
        assert!(!m.relay.is_public("/output//x"));
        assert!(!m.relay.is_public("/healthX"));
        assert!(m.relay.is_public("/health/live"));
        for all in ["/", "/*", "/*/", "//"] {
            assert!(AppManifest::parse(&text.replace("/health", all), "t").is_err(), "{all} would open everything");
        }
        // Un segment quelconque, à sa place.
        let m = AppManifest::parse(&text.replace("/health", "/*/retour/*"), "t").unwrap();
        assert!(m.relay.is_public("/voltaire/retour/4F2K") && m.relay.is_public("/voltaire/retour/4F2K/x"));
        for no in ["/voltaire/retour", "/voltaire/retour/", "/voltaire/regie/x", "/a/b/retour/x", "//retour/x"] {
            assert!(!m.relay.is_public(no), "{no}");
        }
        assert!(AppManifest::parse(&text.replace("bin/livecut", " "), "t").is_err());
    }

    #[test]
    fn declarations() {
        let text = format!("settings = \"/strata/settings\"\n{LIVECUT}\n[[storage]]\nid = \"loops\"\nname = \"Enregistrements\"\nlocal = true\nrate = 150\nfull = \"/strata/storage/full\"\nkeep = \"programmedKeepDays\"\n\n[[storage]]\nid = \"clips\"\nname = \"Clips\"\nusage = \"/strata/storage/clips\"\n\n[sends]\nname = \"Envois\"\n\n[[rights]]\nid = \"clips.create\"\ngroup = \"Clips\"\nname = \"Créer des clips\"\ndefault = true\n\n[scopes]\nsources = true\n");
        let m = AppManifest::parse(&text, "t").unwrap();
        assert_eq!(m.settings.as_deref(), Some("/strata/settings"));
        assert_eq!(m.storage.len(), 2);
        assert!(m.storage[0].local && !m.storage[1].local);
        assert_eq!(m.storage[0].keep.as_deref(), Some("programmedKeepDays"));
        assert_eq!((m.storage[0].needed_rate(), m.storage[1].needed_rate()), (150.0, StorageDecl::DEFAULT_RATE));
        assert_eq!((m.storage[0].full.as_deref(), m.storage[1].full.as_deref()), (Some("/strata/storage/full"), None));
        assert_eq!((m.storage[0].usage.as_deref(), m.storage[1].usage.as_deref()), (None, Some("/strata/storage/clips")));
        assert_eq!(m.sends.as_ref().unwrap().name, "Envois");
        assert!(m.reads.is_none());
        let r = AppManifest::parse(&format!("{text}\n[reads]\nname = \"Lecture\"\n"), "t").unwrap();
        assert_eq!(r.reads.unwrap().name, "Lecture");
        assert!(m.rights[0].default);
        assert!(m.scopes.sources);
        assert!(AppManifest::parse(&text.replace("\"clips\"", "\"loops\""), "t").is_err(), "two spaces with one id");
        assert!(AppManifest::parse(&text.replace("clips.create", "Clips Create"), "t").is_err(), "bad right id");
        assert!(AppManifest::parse(LIVECUT, "t").unwrap().storage.is_empty());
    }

    #[test]
    fn mos() {
        let text = format!("{LIVECUT}\n[mos]\nobjects = \"/strata/mos/objects\"\nplugin = \"/mos/plugin\"\n");
        let m = AppManifest::parse(&text, "t").unwrap();
        let mos = m.mos.as_ref().unwrap();
        assert_eq!(mos.objects, "/strata/mos/objects");
        assert_eq!(mos.plugin.as_deref(), Some("/mos/plugin"));
        let m = AppManifest::parse(&format!("{LIVECUT}\n[mos]\nobjects = \"/o\"\n"), "t").unwrap();
        assert!(m.mos.unwrap().plugin.is_none());
        assert!(AppManifest::parse(LIVECUT, "t").unwrap().mos.is_none());
        assert!(AppManifest::parse(&format!("{LIVECUT}\n[mos]\n"), "t").is_err(), "objects, plugin or channels");
        let m = AppManifest::parse(&format!("{LIVECUT}\n[mos]\nkind = \"stream\"\nchannels = \"/strata/mos/channels\"\n"), "t").unwrap().mos.unwrap();
        assert_eq!((m.kind.as_str(), m.channels.as_deref(), m.objects.as_str()), ("stream", Some("/strata/mos/channels"), ""));
        assert!(AppManifest::parse(&format!("{LIVECUT}\n[mos]\nobjects = \"/o\"\nkind = \"CG 1\"\n"), "t").is_err());
        assert!(AppManifest::parse(&text.replace("/strata/mos/objects", "strata/mos"), "t").is_err());
        assert!(AppManifest::parse(&text.replace("/mos/plugin", "/../x"), "t").is_err());
        assert!(AppManifest::parse(&text.replace("/mos/plugin", "/p?x=1"), "t").is_err());
        let k = AppManifest::parse(&format!("{text}key = \"/strata/mos/key\"\n"), "t").unwrap().mos.unwrap();
        assert_eq!(k.key.as_deref(), Some("/strata/mos/key"));
        assert!(AppManifest::parse(&format!("{text}key = \"k\"\n"), "t").is_err());
    }

    #[test]
    fn control_and_api() {
        let text = format!(
            "{LIVECUT}\n[control]\nosc = 9000\ntcp = 9001\ndevices = [\"midi\"]\n\n[api]\nhttp = \"/api/v1\"\nstate = \"/strata/api/state\"\n\n\
             [[api.commands]]\nid = \"take\"\ngroup = \"Antenne\"\nname = \"Prendre\"\nhttp = \"POST /{{channel}}/take/{{item}}\"\nosc = \"/x/{{channel}}/take/{{item}}\"\n\
             params = [{{ id = \"channel\", name = \"Canal\", choices = \"channel\" }}, {{ id = \"item\", name = \"Élément\", type = \"text\" }}]\n\n\
             [[api.vars]]\nid = \"{{channel}}_onair\"\nname = \"À l'antenne\"\nosc = \"/x/state/{{channel}}/onair\"\n"
        );
        let m = AppManifest::parse(&text, "t").unwrap();
        let c = m.control.as_ref().unwrap();
        assert_eq!((c.osc, c.tcp, c.devices.as_slice()), (Some(9000), Some(9001), &["midi".to_string()][..]));
        let a = m.api.as_ref().unwrap();
        assert_eq!(a.commands[0].params[0].choices.as_deref(), Some("channel"));
        assert_eq!(a.vars[0].id, "{channel}_onair");
        assert_eq!(placeholders("POST /{channel}/take/{item}"), ["channel", "item"]);
        assert_eq!(placeholders(r#"{"mode": "continuous", "v": "{value}"}"#), ["value"]);
        assert!(placeholders(r#"{"mode": "continuous"}"#).is_empty());
        let fixed = text.replace("\"\nparams = [", "\"\nbody = '{\"mode\": \"continuous\"}'\nparams = [");
        assert!(fixed.contains("continuous"));
        assert!(AppManifest::parse(&fixed, "t").is_ok(), "a fixed JSON body");
        let tsl = AppManifest::parse(&text.replace("tcp = 9001", "tcp = 9001\ntsl = 9002"), "t").unwrap();
        assert_eq!(tsl.control.unwrap().tsl, Some(9002));
        assert!(AppManifest::parse(&text.replace("tcp = 9001", "tsl = 900"), "t").is_err(), "low TSL port");
        assert!(AppManifest::parse(&text.replace("tcp = 9001", "tsl = 9000"), "t").is_err(), "TSL on the OSC port");
        assert!(AppManifest::parse(&text.replace("{item}\"\nosc", "{nope}\"\nosc"), "t").is_err(), "unknown parameter");
        assert!(AppManifest::parse(&text.replace("POST /", "SEND /"), "t").is_err(), "bad verb");
        assert!(AppManifest::parse(&text.replace("\"midi\"", "\"serial\""), "t").is_err(), "bad device kind");
        assert!(AppManifest::parse(&text.replace("osc = 9000", "osc = 900"), "t").is_err(), "low port");
        assert!(AppManifest::parse(&text.replace("type = \"text\"", "type = \"blob\""), "t").is_err(), "bad type");
        assert!(AppManifest::parse(LIVECUT, "t").unwrap().api.is_none());
    }

    #[test]
    fn refuses_bad_manifests() {
        assert!(AppManifest::parse("id = \"x\"", "t").is_err(), "missing fields");
        assert!(AppManifest::parse(&LIVECUT.replace("livecut", "Live Cut"), "t").is_err(), "bad id");
        assert!(AppManifest::parse(&LIVECUT.replace("8101", "80"), "t").is_err(), "low port");
        assert!(AppManifest::parse(&LIVECUT.replace(">=0.1, <1", "whatever"), "t").is_err(), "bad range");
        assert!(valid_id("multiview").is_ok());
        assert!(valid_id("a").is_err());
        assert!(valid_id("1app").is_err());
        assert!(valid_id("app-").is_err());
    }
}
