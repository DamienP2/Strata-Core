//! La liaison entre Strata Core (intranet) et Strata Gate (DMZ), commune aux deux programmes.
//!
//! - **Une seule connexion QUIC**, ouverte par le Core vers le port UDP 7443 de Gate : rien n'est à
//!   ouvrir de la DMZ vers l'intranet. Le premier flux porte les messages (JSON, une longueur devant) ;
//!   chaque connexion TCP relayée a son flux ; chaque paquet UDP relayé est un datagramme, jamais
//!   retransmis (une perte ne retarde pas les suivants : c'est au SRT ou au WebRTC de décider).
//! - **Appairage** : chacun a un certificat à lui. La première fois, le code affiché par Gate prouve
//!   l'un à l'autre qu'il n'y a personne au milieu (`proof`) ; ensuite chacun ne reconnaît que
//!   l'empreinte gardée.
//! - **Qui décide** : le Core dit ce qu'il veut ouvrir (`Want`), Gate l'ouvre et transporte. Gate ne
//!   nomme jamais une adresse de l'intranet : il donne l'identifiant de ce que le Core a demandé.
//!
//! Ce dossier est copié tel quel dans Strata-Core (`crates/strata-gate-link`).
//! Le flux de messages est ouvert par le Core ; les flux suivants commencent par un `Open`.
pub mod flows;
pub mod msg;
pub mod tls;

pub use msg::*;

/// La version de la liaison : les deux côtés doivent avoir la même.
pub const VERSION: u32 = 1;
/// Le port UDP de Gate où le Core se relie.
pub const PORT: u16 = 7443;
