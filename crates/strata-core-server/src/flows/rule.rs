//! La règle d'activation, sans rien autour (testable) : « non relié = non activé ».
//!
//! - Une source non reliée est **en veille** : rien ne tourne, son aperçu reste possible à la
//!   demande. Elle est **active** si elle est reliée (une destination, une entrée de plugin, un
//!   plugin qui la lit), branchée par NMOS, épinglée (son interrupteur), en écoute (SRT listener,
//!   RTMP poussé, UDP unicast), ou si c'est une entrée SDI.
//! - Une destination non reliée est arrêtée, sauf une sortie SDI (noir et genlock) ; une
//!   épingle la garde (noir).
//! - NMOS est une seconde autorité : ce qu'un contrôleur a branché ou débranché n'est pas contredit.
//!
//! Les interrupteurs des pages de flux restent, et se lisent ainsi :
//!
//! | Flux | Allumé | Coupé |
//! |---|---|---|
//! | Mire, entrée IP en tirage, source NDI / AES67 | épinglée : toujours active | automatique : active si reliée, en veille sinon |
//! | Entrée SDI, entrée IP en écoute | active | coupée (jamais activée) |
//! | Receiver 2110 (pas d'interrupteur : branché dès qu'il a ses adresses) | épingle à part (`keepActive` de `source-meta.json`) | automatique |
//! | Receiver 2110 branché / débranché par NMOS | actif | coupé (NMOS décide) |
//! | Sortie IP, NDI, sender 2110 | envoie si reliée | coupée (le lien reste) |
//! | Sender 2110 allumé par NMOS | envoie (du noir sans source) | coupé |
use std::collections::{HashMap, HashSet};

/// Ce qu'est une source, pour la règle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Une entrée SDI : toujours active (coupée seulement à la main).
    Sdi,
    /// Un receiver ST 2110 ; `nmos` : ce que le contrôleur a réglé (branché ou débranché), s'il
    /// est le dernier à l'avoir fait.
    Rx2110 { nmos: Option<bool> },
    /// Un receiver ST 2110 sans adresse : rien à recevoir.
    Unset,
    /// Une entrée réseau ; `listens` : le Core attend qu'on la lui envoie (SRT listener, RTMP
    /// poussé, UDP / RTP unicast).
    Ip { listens: bool },
    /// Une source NDI ou AES67 du réseau, reçue à la demande.
    Network,
    /// Une mire du Core.
    Pattern,
    /// Écrite par un plugin, ou le flux d'une destination : le Core ne la démarre ni ne l'arrête.
    Outside,
}

/// Pourquoi une source est active (la cause courte montrée).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Elle va vers une destination.
    Linked,
    /// L'entrée d'un plugin l'a prise.
    Input(String),
    /// Un plugin la lit (Multiview, Probe…), sans entrée déclarée.
    Read(String),
    /// Branchée par le contrôleur NMOS.
    Nmos,
    /// Épinglée (son interrupteur).
    Pinned,
    /// En écoute : l'émetteur distant décide.
    Listens,
    /// Une entrée SDI.
    Sdi,
    /// Pas tenue par le Core (un plugin l'écrit).
    Outside,
}

impl Why {
    pub fn cause(&self) -> String {
        match self {
            Why::Linked => "reliée".into(),
            Why::Input(p) => format!("entrée de {p}"),
            Why::Read(p) => format!("lue par {p}"),
            Why::Nmos => "NMOS".into(),
            Why::Pinned => "épinglée".into(),
            Why::Listens => "en écoute".into(),
            Why::Sdi => "entrée SDI".into(),
            Why::Outside => "plugin".into(),
        }
    }
}

/// Ce que la règle décide pour une source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Active(Why),
    /// En veille : rien ne tourne (aperçu à la demande).
    Standby,
    /// Coupée : jamais activée (son interrupteur, ou NMOS l'a débranchée).
    Off(&'static str),
}

impl Decision {
    pub fn active(&self) -> bool {
        matches!(self, Decision::Active(_))
    }
}

/// Qui se sert des sources (par clé de source).
#[derive(Clone, Debug, Default)]
pub struct Uses {
    /// Reliées à une destination.
    pub linked: HashSet<String>,
    /// Prises par l'entrée d'un plugin : le plugin.
    pub inputs: HashMap<String, String>,
    /// Lues par un plugin : le plugin.
    pub readers: HashMap<String, String>,
}

/// La règle pour une source. `switch` : son interrupteur (allumée).
pub fn decide(kind: Kind, switch: bool, key: &str, uses: &Uses) -> Decision {
    let used = || {
        if uses.linked.contains(key) {
            Some(Why::Linked)
        } else if let Some(p) = uses.inputs.get(key) {
            Some(Why::Input(p.clone()))
        } else {
            uses.readers.get(key).map(|p| Why::Read(p.clone()))
        }
    };
    let auto = |switch: bool| match (switch, used()) {
        (true, _) => Decision::Active(Why::Pinned),
        (false, Some(w)) => Decision::Active(w),
        (false, None) => Decision::Standby,
    };
    match kind {
        Kind::Outside => Decision::Active(Why::Outside),
        Kind::Sdi if switch => Decision::Active(Why::Sdi),
        Kind::Ip { listens: true } if switch => Decision::Active(Why::Listens),
        Kind::Sdi | Kind::Ip { listens: true } => Decision::Off("coupée"),
        Kind::Unset => Decision::Off("sans adresse"),
        Kind::Rx2110 { nmos: Some(true) } => Decision::Active(Why::Nmos),
        Kind::Rx2110 { nmos: Some(false) } => Decision::Off("débranchée par NMOS"),
        Kind::Rx2110 { nmos: None } | Kind::Ip { listens: false } | Kind::Network | Kind::Pattern => auto(switch),
    }
}

/// Un sender ST 2110 : envoie-t-il ? `enabled` : son interrupteur ; `linked` : une source, un
/// plugin, ou une appli qui écrit son flux ; `nmos` : le contrôleur NMOS l'a réglé en dernier
/// (`master_enable`) ; `pinned` : épinglé (garder le noir).
pub fn sender_runs(enabled: bool, linked: bool, nmos: bool, pinned: bool) -> bool {
    enabled && (linked || nmos || pinned)
}

/// Une sortie SDI non reliée envoie du noir (calé sur le genlock) : sauf coupée, ou un connecteur
/// qui peut aussi recevoir et n'est pas épinglé (il écoute : un signal qui arrive en fait une
/// entrée).
pub fn sdi_black(off: bool, can_receive: bool, pinned: bool) -> bool {
    !off && (!can_receive || pinned)
}

/// Une destination NDI : envoie-t-elle ? Reliée et allumée ; non reliée (ni source, ni plugin) et
/// épinglée : du noir.
pub fn ndi_runs(enabled: bool, source: &str, plugin: &str, pinned: bool) -> bool {
    if source.trim().is_empty() {
        pinned && plugin.is_empty()
    } else {
        enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uses() -> Uses {
        Uses {
            linked: ["pattern/bars".to_string()].into(),
            inputs: [("2110in/cam1".to_string(), "LiveCut".to_string())].into(),
            readers: [("ndi-in/GFX".to_string(), "Multiview".to_string())].into(),
        }
    }

    #[test]
    fn a_source_nobody_uses_sleeps() {
        let u = uses();
        assert_eq!(decide(Kind::Pattern, false, "pattern/other", &u), Decision::Standby);
        assert_eq!(decide(Kind::Ip { listens: false }, false, "stream-in/yt", &u), Decision::Standby);
        assert_eq!(decide(Kind::Network, false, "ndi-in/CAM", &u), Decision::Standby);
        assert_eq!(decide(Kind::Rx2110 { nmos: None }, false, "2110in/cam9", &u), Decision::Standby);
    }

    #[test]
    fn a_linked_read_or_pinned_source_runs() {
        let u = uses();
        assert_eq!(decide(Kind::Pattern, false, "pattern/bars", &u), Decision::Active(Why::Linked));
        assert_eq!(decide(Kind::Rx2110 { nmos: None }, false, "2110in/cam1", &u), Decision::Active(Why::Input("LiveCut".into())));
        assert_eq!(decide(Kind::Network, false, "ndi-in/GFX", &u), Decision::Active(Why::Read("Multiview".into())));
        assert_eq!(decide(Kind::Ip { listens: false }, true, "stream-in/yt", &u), Decision::Active(Why::Pinned));
        assert_eq!(Why::Read("Multiview".into()).cause(), "lue par Multiview");
    }

    #[test]
    fn sdi_inputs_and_listeners_stay_on_unless_cut() {
        let u = Uses::default();
        assert_eq!(decide(Kind::Sdi, true, "sdi/c0/1", &u), Decision::Active(Why::Sdi));
        assert_eq!(decide(Kind::Ip { listens: true }, true, "stream-in/srt", &u), Decision::Active(Why::Listens));
        // Coupées à la main : même reliées, rien ne les rallume.
        let linked = Uses { linked: ["sdi/c0/1".to_string()].into(), ..Uses::default() };
        assert_eq!(decide(Kind::Sdi, false, "sdi/c0/1", &linked), Decision::Off("coupée"));
        assert_eq!(decide(Kind::Ip { listens: true }, false, "stream-in/srt", &u), Decision::Off("coupée"));
    }

    #[test]
    fn nmos_is_not_contradicted() {
        let u = uses();
        assert_eq!(decide(Kind::Rx2110 { nmos: Some(true) }, true, "2110in/x", &Uses::default()), Decision::Active(Why::Nmos));
        // Débranché par le contrôleur : reste coupé, même pris par une entrée.
        assert!(!decide(Kind::Rx2110 { nmos: Some(false) }, false, "2110in/cam1", &u).active());
        assert!(decide(Kind::Outside, false, "mxl/x", &Uses::default()).active());
    }

    #[test]
    fn destinations() {
        // Sender 2110 : non relié, arrêté ; relié, allumé par NMOS ou épinglé : il envoie.
        assert!(!sender_runs(true, false, false, false));
        assert!(sender_runs(true, true, false, false));
        assert!(sender_runs(true, false, true, false), "NMOS: black");
        assert!(sender_runs(true, false, false, true), "pinned: black");
        assert!(!sender_runs(false, true, true, true), "cut");
        // SDI : noir sur un connecteur qui ne fait que sortir ; un connecteur qui reçoit aussi
        // écoute, sauf épinglé.
        assert!(sdi_black(false, false, false));
        assert!(!sdi_black(false, true, false));
        assert!(sdi_black(false, true, true));
        assert!(!sdi_black(true, false, true));
        // NDI : non reliée, arrêtée sauf épinglée ; réservée à un plugin : il la lance lui-même.
        assert!(!ndi_runs(false, "", "", false));
        assert!(ndi_runs(false, "", "", true));
        assert!(!ndi_runs(false, "", "air", true));
        assert!(ndi_runs(true, "pattern/bars", "", false));
        assert!(!ndi_runs(false, "pattern/bars", "", true), "cut stays cut");
    }
}
