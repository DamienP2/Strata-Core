//! La règle d'activation, sans rien autour (testable) : **l'interrupteur décide, et lui seul**.
//!
//! Chaque entrée et chaque sortie a le sien. Allumée, elle tourne en permanence, reliée ou non ;
//! coupée, rien ne tourne. Lire ou regarder un flux ne l'allume ni ne le coupe ; relier ou délier une
//! sortie dans le Routage manœuvre son interrupteur (`graph::switch_after`), jamais celui d'une source.
//!
//! | Flux | Allumé | Coupé |
//! |---|---|---|
//! | Entrée (2110, SDI, IP, NDI, AES67), mire | reçue ou fabriquée en permanence | rien |
//! | Receiver 2110 sans adresse | attend ses adresses | rien |
//! | Sortie 2110, IP, NDI sans source | envoie du noir | rien |
//! | Sortie réservée à un plugin, sans rien à envoyer | attend le plugin | rien |
//! | Sortie SDI sans source | envoie du noir ; un connecteur qui reçoit aussi écoute | rien |
//!
//! Un contrôleur NMOS manœuvre le même interrupteur (`master_enable`).
use std::collections::{HashMap, HashSet};

/// Ce qu'est une source, pour la règle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Une entrée SDI.
    Sdi,
    /// Un receiver ST 2110 ; `nmos` : réglé en dernier par un contrôleur NMOS.
    Rx2110 { nmos: bool },
    /// Un receiver ST 2110 sans adresse : rien à recevoir.
    Unset,
    /// Une entrée réseau ; `listens` : le Core attend qu'on la lui envoie (SRT listener, RTMP
    /// poussé, UDP / RTP unicast).
    Ip { listens: bool },
    /// Une source NDI ou AES67 du réseau.
    Network,
    /// Une mire du Core.
    Pattern,
    /// Écrite par un plugin, ou le flux d'une destination : le Core ne la démarre ni ne l'arrête.
    Outside,
}

/// Une source active : qui s'en sert, ou qui l'a allumée (la cause courte montrée).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Son interrupteur ; personne ne s'en sert.
    On,
    /// Elle va vers une destination.
    Linked,
    /// L'entrée d'un plugin l'a prise.
    Input(String),
    /// Un plugin la lit (Multiview, Probe…), sans entrée déclarée.
    Read(String),
    /// Allumée par le contrôleur NMOS.
    Nmos,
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
            Why::On => String::new(),
            Why::Linked => "reliée".into(),
            Why::Input(p) => format!("entrée de {p}"),
            Why::Read(p) => format!("lue par {p}"),
            Why::Nmos => "NMOS".into(),
            Why::Listens => "en écoute".into(),
            Why::Sdi => "entrée SDI".into(),
            Why::Outside => "plugin".into(),
        }
    }
}

/// Coupée par son interrupteur.
pub const CUT: &str = "coupée";
/// Coupée par le contrôleur NMOS.
pub const NMOS_CUT: &str = "débranchée par NMOS";

/// Ce que la règle décide pour une source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Active(Why),
    /// Coupée, ou rien à recevoir.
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

/// La règle pour une source. `on` : son interrupteur ; `uses` ne sert qu'à dire qui s'en sert.
pub fn decide(kind: Kind, on: bool, key: &str, uses: &Uses) -> Decision {
    let used = || {
        if uses.linked.contains(key) {
            Why::Linked
        } else if let Some(p) = uses.inputs.get(key) {
            Why::Input(p.clone())
        } else {
            uses.readers.get(key).map_or(Why::On, |p| Why::Read(p.clone()))
        }
    };
    match kind {
        Kind::Outside => Decision::Active(Why::Outside),
        Kind::Unset => Decision::Off("sans adresse"),
        Kind::Rx2110 { nmos: true } if !on => Decision::Off(NMOS_CUT),
        _ if !on => Decision::Off(CUT),
        Kind::Sdi => Decision::Active(Why::Sdi),
        Kind::Ip { listens: true } => Decision::Active(Why::Listens),
        Kind::Rx2110 { nmos: true } => Decision::Active(Why::Nmos),
        _ => Decision::Active(used()),
    }
}

/// Une sortie SDI sans source envoie du noir (calé sur le genlock), sauf coupée, ou un connecteur
/// qui peut aussi recevoir : il écoute (un signal qui arrive en fait une entrée).
pub fn sdi_black(off: bool, can_receive: bool) -> bool {
    !off && !can_receive
}

/// Une sortie IP ou NDI part-elle ? Allumée ; réservée à un plugin sans rien à envoyer, elle attend
/// qu'il la lance (Restream : « Go live »). Sans source ni plugin, elle envoie du noir.
pub fn output_runs(enabled: bool, source: &str, plugin: &str) -> bool {
    enabled && (!source.trim().is_empty() || plugin.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 6] = [Kind::Sdi, Kind::Rx2110 { nmos: false }, Kind::Rx2110 { nmos: true }, Kind::Ip { listens: false }, Kind::Network, Kind::Pattern];

    #[test]
    fn the_switch_alone_decides() {
        let used = Uses {
            linked: ["k".to_string()].into(),
            inputs: [("k".to_string(), "LiveCut".to_string())].into(),
            readers: [("k".to_string(), "Multiview".to_string())].into(),
        };
        for k in KINDS.into_iter().chain([Kind::Ip { listens: true }]) {
            for u in [&Uses::default(), &used] {
                assert!(decide(k, true, "k", u).active(), "{k:?}: on, used or not");
                assert!(!decide(k, false, "k", u).active(), "{k:?}: cut, used or not");
            }
        }
        assert_eq!(decide(Kind::Unset, true, "k", &used), Decision::Off("sans adresse"));
        assert!(decide(Kind::Outside, false, "k", &Uses::default()).active(), "written by a plugin");
    }

    #[test]
    fn the_cause_says_who_uses_it() {
        let mut u = Uses { readers: [("k".to_string(), "Multiview".to_string())].into(), ..Uses::default() };
        assert_eq!(decide(Kind::Pattern, true, "other", &u), Decision::Active(Why::On));
        assert_eq!(decide(Kind::Pattern, true, "k", &u), Decision::Active(Why::Read("Multiview".into())));
        u.inputs.insert("k".into(), "LiveCut".into());
        assert_eq!(decide(Kind::Pattern, true, "k", &u), Decision::Active(Why::Input("LiveCut".into())));
        u.linked.insert("k".into());
        assert_eq!(decide(Kind::Pattern, true, "k", &u), Decision::Active(Why::Linked));
        assert_eq!(decide(Kind::Rx2110 { nmos: true }, true, "k", &u), Decision::Active(Why::Nmos));
        assert_eq!(decide(Kind::Rx2110 { nmos: true }, false, "k", &u), Decision::Off(NMOS_CUT));
        assert_eq!(decide(Kind::Rx2110 { nmos: false }, false, "k", &u), Decision::Off(CUT));
        assert_eq!(Why::Read("Multiview".into()).cause(), "lue par Multiview");
    }

    #[test]
    fn outputs() {
        // SDI : noir sur un connecteur qui ne fait que sortir ; un connecteur qui reçoit aussi écoute.
        assert!(sdi_black(false, false));
        assert!(!sdi_black(false, true));
        assert!(!sdi_black(true, false));
        // IP, NDI : allumée, elle part (du noir sans source) ; réservée à un plugin, il la lance.
        assert!(output_runs(true, "", ""), "black");
        assert!(output_runs(true, "pattern/bars", ""));
        assert!(output_runs(true, "air/A", "air"));
        assert!(!output_runs(true, "", "air"), "waits for its plugin");
        assert!(!output_runs(false, "pattern/bars", ""), "cut");
    }
}
