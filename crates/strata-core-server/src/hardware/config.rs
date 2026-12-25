//! Les réglages du matériel (`hardware.json`) : cartes, réseau, flux, horloge ; leur lecture et leur écriture.
use super::*;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HardwareConfig {
    /// Les cartes DeckLink réglées (par leur identité détectée).
    pub cards: Vec<Card>,
    pub network: NetworkRoles,
    pub ndi: NdiSettings,
    pub flows: Vec<Flow>,
    pub ptp: PtpSettings,
    /// L'heure du serveur, la cadence et le timecode maison.
    pub clock: clock::ClockSettings,
    /// NMOS : les flux ST 2110 vus et branchés par un contrôleur (IS-04, IS-05).
    pub nmos: crate::nmos::NmosSettings,
    /// Les destinations NDI : des flux du serveur envoyés en NDI.
    pub ndi_outputs: Vec<ndi_out::NdiOutput>,
    /// Les entrées NDI choisies (`ndi_in.rs`) ; absentes : pas encore reprises d'avant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ndi_inputs: Option<Vec<ndi_in::NdiInput>>,
    /// La convention d'adressage multicast (`convention.rs`) ; absente du fichier : lue avec un
    /// préfixe 0, et ses flux envoyés la suivent (`adopt_convention`).
    #[serde(default = "convention_unset")]
    pub convention: convention::Convention,
}

pub(super) fn convention_unset() -> convention::Convention {
    convention::Convention { prefix: 0, ..Default::default() }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    /// L'identité de la carte détectée (`DetectedCard::id`), stable d'un démarrage à l'autre.
    pub id: String,
    /// Son nom d'usage (« Carte plateau »).
    pub name: String,
    /// Le modèle vu la dernière fois (« DeckLink Quad 2 »).
    pub model_name: String,
    /// Ses connecteurs SDI, dans l'ordre (SDI 1 d'abord).
    pub connectors: Vec<Connector>,
    /// Ses sorties suivent l'entrée de référence.
    pub genlock: bool,
    /// Décalage du genlock, en pixels (ce que la carte attend : `ReferenceInputTimingOffset`).
    /// Selon la carte, quelques centaines de pixels au plus, ou jusqu'à une demi-image.
    pub genlock_offset: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Connector {
    /// À quoi il est relié (« Mélangeur clé 3 »).
    pub name: String,
    pub function: Function,
    /// Une sortie : ce qui part. Vide, le flux `sdi-out/<carte>/<n>` qu'une appli écrit ; sinon un
    /// flux du serveur (`pattern/<id>`, `sdi/<carte>/<n>`, `stream-in/<id>`…).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// La key de cette sortie (le flux `…/key` d'une appli) : envoyée sur le connecteur suivant,
    /// image par image avec elle (fill + key pour un keyer externe).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// Devenu entrée (un signal est arrivé) : depuis quand (ms). Le rôle d'un connecteur est tenu
    /// par le Core (`auto_roles`), pas réglé à la main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_since: Option<i64>,
    /// Une sortie : le plugin à qui elle est réservée (lui seul la lance et l'arrête) ; vide : elle
    /// envoie `source`, choisie dans le Core.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plugin: String,
    /// Une sortie coupée (son interrupteur) : rien n'est envoyé, quoi qu'on y destine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

impl Card {
    /// Son nom d'usage, sinon son modèle.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.model_name
        } else {
            &self.name
        }
    }
}

impl Connector {
    /// Le flux MXL envoyé par la sortie `n` (1…) de la carte `card` (coupée : un flux que personne
    /// n'écrit, du noir).
    pub fn out_flow(&self, card: &str, n: usize) -> String {
        if self.off {
            format!("sdi-off/{card}/{n}")
        } else if self.source.trim().is_empty() {
            format!("sdi-out/{card}/{n}")
        } else {
            self.source.trim().to_string()
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Function {
    #[default]
    Unused,
    Input,
    Output,
}

/// Quelle carte réseau fait quoi, par son nom (`eno1`, `ens2f0` : les noms restent quand les
/// adresses changent). Vide : aucune en particulier.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkRoles {
    /// Les postes de la régie joignent le cockpit par celle-ci.
    pub management: String,
    /// NDI envoie et cherche ses sources par celle-ci seulement.
    pub ndi: String,
    /// Les deux ports média du ST 2110 et leur usage.
    pub media_mode: MediaMode,
    /// Port média 1 (en 2022-7 : le réseau rouge, principal).
    pub media1: String,
    /// Port média 2 (en 2022-7 : le réseau bleu, de secours).
    pub media2: String,
    /// L'interface où tourne ptp4l (chrony suit son horloge matérielle pour régler celle du
    /// système : voir `clock.rs`).
    pub ptp: String,
    /// Comment le Core reçoit et envoie les flux ST 2110 (MTL) : pas du tout (l'aperçu seulement),
    /// par le noyau, en AF_XDP, ou en DPDK (le port est alors retiré au noyau).
    pub media_io: MediaIo,
    /// En DPDK, l'adresse du port média 1 (« 10.10.1.21/24 ») : le noyau ne le voit plus.
    pub media1_address: String,
    pub media2_address: String,
}

impl NetworkRoles {
    /// Les récepteurs écoutent aussi le réseau B : en 2022-7, avec un second port.
    pub fn receives_b(&self) -> bool {
        self.media_mode == MediaMode::Redundant && !self.media2.is_empty()
    }
}

/// Comment le Core tient les flux ST 2110.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MediaIo {
    /// Les flux ne sont que réglés (et regardés dans l'aperçu) : les applis les reçoivent elles-mêmes.
    #[default]
    Off,
    /// MTL par les sockets du noyau : simple, pour quelques flux HD.
    Kernel,
    /// MTL en AF_XDP : le port reste au noyau, bien plus rapide.
    AfXdp,
    /// MTL en DPDK : le plus rapide (UHD, nombreux flux) ; le port est réservé au ST 2110.
    Dpdk,
}

/// Comment servent les deux ports média.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MediaMode {
    /// SMPTE 2022-7 : chaque flux passe par les deux ports à la fois (rouge et bleu), l'un
    /// secourant l'autre.
    #[default]
    Redundant,
    /// Deux ports indépendants : chaque flux passe par l'un ou l'autre.
    Separate,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NdiSettings {
    /// Le ou les serveurs de découverte NDI (`10.0.0.2`, séparés par des virgules) ; vide : mDNS.
    pub discovery: String,
    /// Le nom de machine des sources (`NOM (source)`) ; vide : celui de l'ordinateur.
    pub machine: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    #[default]
    Input,
    Output,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Essence {
    /// ST 2110-20.
    #[default]
    Video,
    /// ST 2110-30.
    Audio,
    /// ST 2110-40 (données annexes).
    Data,
}

/// Un flux ST 2110 : son adresse multicast (le groupe qu'un récepteur rejoint, ou où un émetteur
/// envoie). En 2022-7, une adresse sur chaque réseau (`red` par le port 1, `blue` par le port 2) ;
/// avec deux ports indépendants, une seule (`red`), par le port choisi (`port`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub direction: Direction,
    #[serde(default)]
    pub essence: Essence,
    pub red: SocketAddrV4,
    #[serde(default)]
    pub blue: Option<SocketAddrV4>,
    /// Le port média (1 ou 2), avec deux ports indépendants.
    #[serde(default = "first_port")]
    pub port: u8,
    /// La vidéo (« 1080i50 », « 2160p50 ») ; vide : le format maison en 1080.
    #[serde(default)]
    pub format: String,
    /// Le type de charge RTP ; 0 : selon l'essence (96 vidéo, 97 son, 100 données).
    #[serde(default)]
    pub payload_type: u8,
    /// Son (ST 2110-30) : les canaux (2 par défaut).
    #[serde(default = "two")]
    pub channels: u16,
    /// Son : 24 (L24, par défaut) ou 16 bits par échantillon.
    #[serde(default = "l24")]
    pub bits: u8,
    /// Son : la durée d'un paquet en µs (1000 par défaut, AES67 ; 125 pour le niveau B/C).
    #[serde(default = "one_ms")]
    pub ptime_us: u32,
    /// Reçu ou envoyé par le Core ; coupé : réglé seulement (aussi par NMOS, `master_enable`).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Reçu : coupé ici, à la main (son interrupteur) ; ses adresses sont gardées.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// Le flux ST 2110 dont cette essence fait partie (sa vidéo, ses audios, ses ANC) ; vide :
    /// un flux à elle seule (les réglages d'avant les flux groupés).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Le nom de l'essence dans son flux (« programme », « ordres »), facultatif.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Reçu : la seule source acceptée par patte (multicast SSM : rouge, bleue) ; None : toutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Ipv4Addr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_blue: Option<Ipv4Addr>,
    /// Envoyé (vidéo) : le cadencement ST 2110-21, « N » (par défaut), « NL » ou « W ».
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pacing: String,
    /// Envoyé : un contrôleur NMOS peut aussi choisir les adresses (sinon, seulement couper ou
    /// rallumer l'émission).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nmos_addresses: bool,
    /// Vidéo : vide, non compressée (ST 2110-20) ; « jpegxs » : JPEG XS (ST 2110-22).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub codec: String,
    /// JPEG XS : bits par pixel (0 : 4, environ 5:1 ; le 4:2:2 10 bits non compressé en fait 20).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub bpp: f32,
    /// Reçu : qui l'a connecté en dernier (« nmos », ou le compte qui l'a réglé ici), et quand
    /// (ms). Tenu par le Core : ce que la page envoie est ignoré.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub set_by: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub set_at: i64,
    /// Reçu : le nom de l'émetteur branché (la ligne `s=` de son SDP, par NMOS ou un SDP importé).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sender: String,
    /// Envoyé : un flux du serveur envoyé à la place de celui d'une appli (comme une sortie SDI :
    /// `pattern/<id>`, `sdi/<carte>/<n>`, `stream-in/<id>`, `2110/<flux reçu>`) ; vide : le flux
    /// `2110/<flux>` qu'une appli écrit. Le même sur toutes les essences du flux.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feed: String,
    /// Envoyé : le plugin à qui le flux est réservé (lui seul le lance et l'arrête) ; vide : il
    /// envoie `feed`, choisi dans le Core. Le même sur toutes les essences du flux.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plugin: String,
    /// Envoyé (ANC) : l'essence existe dans le flux (un flux envoyé en a toujours une) mais n'est
    /// ni envoyée ni annoncée (NMOS) ; l'allumer ne change pas ses adresses.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unused: bool,
    /// Envoyé : son n° dans la convention multicast (F), le même sur ses essences ; 0 : donné par
    /// le Core (le premier libre).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub num: u32,
}

impl Flow {
    /// Le flux (vidéo, son ou ANC) auquel il appartient : son groupe, sinon lui-même.
    pub fn group_key(&self) -> &str {
        if self.group.is_empty() {
            &self.id
        } else {
            &self.group
        }
    }

    /// Les ports média de ses pattes (0 : port 1), dans l'ordre de ses adresses (`red`, puis
    /// `blue`). Envoyé : A + B s'il a deux adresses, sinon son port ; reçu en 2022-7 : rouge et
    /// bleu ; sinon son port.
    pub fn ports(&self, mode: MediaMode) -> Vec<usize> {
        let both = self.blue.is_some() && (mode == MediaMode::Redundant || self.direction == Direction::Output);
        if both {
            vec![0, 1]
        } else if self.port == 2 {
            vec![1]
        } else {
            vec![0]
        }
    }

    /// Sa norme : « 2110-20 » (vidéo), « 2110-22 » (JPEG XS), « 2110-30 » (son), « 2110-40 » (ANC).
    pub fn standard(&self) -> &'static str {
        match self.essence {
            Essence::Video if self.codec == "jpegxs" => "2110-22",
            Essence::Video => "2110-20",
            Essence::Audio => "2110-30",
            Essence::Data => "2110-40",
        }
    }
}

/// Les cartes DeckLink vues maintenant (leur id). Les flux d'une carte qui n'est plus vue sont
/// cachés partout où l'on liste les flux SDI, mais gardés dans les réglages : ils reviennent avec elle.
pub fn seen_cards() -> std::collections::HashSet<String> {
    decklink::detect().0.into_iter().map(|c| c.id).collect()
}

/// Le flux ST 2110 envoyé `group` comme destination d'une appli (`[outputs]`, ses Accès).
pub fn st2110_dest(group: &str) -> String {
    format!("2110:{group}")
}

impl HardwareConfig {
    /// Les flux MXL que lit chaque essence d'un flux envoyé : par id, le nom du flux MXL. Celui
    /// de l'appli (`2110/<id>`), ou, le flux réglé sur un flux du serveur, son image, ses sons
    /// (dans l'ordre : le premier son de la source sur le premier son envoyé…) et, pour une mire,
    /// son timecode ; sinon l'ANC reste celui de l'appli.
    pub fn send_flows(&self) -> std::collections::HashMap<String, String> {
        let mut m = std::collections::HashMap::new();
        for f in self.flows.iter().filter(|f| f.direction == Direction::Output) {
            m.insert(f.id.clone(), format!("2110/{}", f.id));
        }
        let mut groups: Vec<&str> = self.flows.iter().filter(|f| f.direction == Direction::Output).map(Flow::group_key).collect();
        groups.dedup();
        for g in groups {
            let members: Vec<&Flow> = self.flows.iter().filter(|f| f.direction == Direction::Output && f.group_key() == g).collect();
            let Some(feed) = members.iter().map(|f| f.feed.trim()).find(|x| !x.is_empty()) else { continue };
            let sounds = self.feed_sounds(feed);
            let mut k = 0;
            for f in members {
                match f.essence {
                    Essence::Video => {
                        m.insert(f.id.clone(), feed.to_string());
                    }
                    Essence::Audio => {
                        // Plus de sons envoyés que la source n'en a : du silence.
                        m.insert(f.id.clone(), sounds.get(k).cloned().unwrap_or_else(|| format!("{feed}/no-sound/{k}")));
                        k += 1;
                    }
                    // Une mire donne son timecode.
                    Essence::Data if feed.starts_with("pattern/") => {
                        m.insert(f.id.clone(), crate::patterns::data_of(feed));
                    }
                    Essence::Data => {}
                }
            }
        }
        m
    }

    /// Les flux son MXL d'un flux du serveur, dans l'ordre : ceux de son groupe pour un flux ST 2110
    /// reçu (`2110/<vidéo>` : ses sons `2110/<son>`), sinon `<flux>/audio`.
    pub(crate) fn feed_sounds(&self, feed: &str) -> Vec<String> {
        if let Some(id) = feed.strip_prefix("2110/") {
            if let Some(v) = self.flows.iter().find(|f| f.id == id && f.direction == Direction::Input) {
                return self
                    .flows
                    .iter()
                    .filter(|f| f.direction == Direction::Input && f.essence == Essence::Audio && f.group_key() == v.group_key())
                    .map(|f| format!("2110/{}", f.id))
                    .collect();
            }
        }
        // Un flux d'appli (`uuid:<image>`) : ses sons, à part (`uuid:<son>`).
        if let Some(v) = crate::sources::app_sounds(feed) {
            return v;
        }
        vec![crate::streams::audio_of(feed)]
    }

    /// Les sons de chaque flux ST 2110 reçu, par le flux MXL de chacune de ses essences
    /// (`2110/<essence>` → `2110/<son>`… : ce qu'une sortie lit à la place de `<flux>/audio`).
    pub(crate) fn received_sounds(&self) -> std::collections::HashMap<String, Vec<String>> {
        self.flows.iter().filter(|f| f.direction == Direction::Input).map(|f| (format!("2110/{}", f.id), self.feed_sounds(&format!("2110/{}", f.id)))).collect()
    }
}

impl Default for Flow {
    fn default() -> Flow {
        Flow {
            id: String::new(),
            name: String::new(),
            direction: Direction::default(),
            essence: Essence::default(),
            red: SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0),
            blue: None,
            port: 1,
            format: String::new(),
            payload_type: 0,
            channels: 2,
            bits: 24,
            ptime_us: 1000,
            enabled: true,
            group: String::new(),
            label: String::new(),
            source: None,
            source_blue: None,
            pacing: String::new(),
            nmos_addresses: false,
            codec: String::new(),
            bpp: 0.0,
            set_by: String::new(),
            off: false,
            set_at: 0,
            sender: String::new(),
            feed: String::new(),
            plugin: String::new(),
            unused: false,
            num: 0,
        }
    }
}

pub(super) fn is_zero(v: &i64) -> bool {
    *v == 0
}

pub(super) fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

pub(super) fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

pub(super) fn yes() -> bool {
    true
}

pub(super) fn two() -> u16 {
    2
}

pub(super) fn l24() -> u8 {
    24
}

pub(super) fn one_ms() -> u32 {
    1000
}

impl Flow {
    /// Le flux dont elle fait partie.
    pub fn group_id(&self) -> &str {
        if self.group.is_empty() {
            &self.id
        } else {
            &self.group
        }
    }

    /// Reçu sans adresse : en attente d'une connexion (NMOS ou ici).
    pub fn unset(&self) -> bool {
        self.red.ip().is_unspecified()
    }

    /// Son nom pour les autres appareils (NMOS, SAP) : le flux, puis l'essence.
    pub fn display_name(&self, nth_audio: usize) -> String {
        let what = match self.essence {
            Essence::Video => return self.name.clone(),
            Essence::Audio if nth_audio > 1 => format!("Audio {nth_audio}"),
            Essence::Audio => "Audio".to_string(),
            Essence::Data => "ANC".to_string(),
        };
        if self.label.is_empty() {
            format!("{} · {what}", self.name)
        } else {
            format!("{} · {what} ({})", self.name, self.label)
        }
    }

    /// Reçu, vidéo non compressée, sans format réglé : le Core le cherche dans les paquets (un
    /// flux branché par NMOS ou par un SDP a le format de son SDP ; le JPEG XS ne se lit pas dans
    /// les paquets).
    pub fn detects(&self) -> bool {
        self.direction == Direction::Input && self.essence == Essence::Video && self.codec.is_empty() && self.format.trim().is_empty()
    }

    /// JPEG XS (ST 2110-22) : ses bits par pixel ; None : non compressé.
    pub fn jpegxs(&self) -> Option<f32> {
        (self.essence == Essence::Video && self.codec == "jpegxs").then_some(if self.bpp > 0.0 { self.bpp } else { 4.0 })
    }

    /// Le cadencement réglé ; vide : N, et W en IPMX (VSF TR-10-1, émetteur large).
    pub fn pacing_or(&self, ipmx: bool) -> &str {
        match self.pacing.as_str() {
            "" if ipmx => "W",
            "" => "N",
            p => p,
        }
    }

    /// Le cadencement dans le SDP (`TP=`).
    pub fn tp(&self, ipmx: bool) -> &'static str {
        match self.pacing_or(ipmx) {
            "NL" => "2110TPNL",
            "W" => "2110TPW",
            _ => "2110TPN",
        }
    }

    /// Le cadencement pour MTL.
    pub fn mtl_pacing(&self) -> strata_mtl::Pacing {
        match self.pacing.as_str() {
            "NL" => strata_mtl::Pacing::NarrowLinear,
            "W" => strata_mtl::Pacing::Wide,
            _ => strata_mtl::Pacing::Narrow,
        }
    }

    /// Le type de charge RTP envoyé. 96 sur un flux de son ou de données vient de l'ancien
    /// défaut (vidéo) : pris comme « selon l'essence ».
    pub fn pt(&self) -> u8 {
        match (self.essence, self.payload_type) {
            (Essence::Video, 0) => 96,
            (Essence::Audio, 0 | 96) => 97,
            (Essence::Data, 0 | 96) => 100,
            (_, p) => p,
        }
    }
}

/// Une seule écriture de `hardware.json` à la fois (la page Matériel, NMOS, le mode des cartes).
pub(super) static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Prend le droit d'écrire `hardware.json` (le relire, le changer, l'écrire).
pub fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// La révision de `hardware.json` : change à chaque écriture. La page Matériel la renvoie en
/// enregistrant, pour ne pas écraser ce qu'un autre (NMOS, un autre admin) a écrit entre-temps.
pub fn revision(data_dir: &Path) -> String {
    match std::fs::metadata(HardwareConfig::path(data_dir)) {
        Ok(m) => {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).unwrap_or_default();
            format!("{}.{}-{}", t.as_secs(), t.subsec_nanos(), m.len())
        }
        Err(_) => "0".into(),
    }
}

impl HardwareConfig {
    /// Son rang parmi les audios de son flux (1 pour le premier).
    pub fn nth_audio(&self, f: &Flow) -> usize {
        self.flows
            .iter()
            .filter(|o| o.group_id() == f.group_id() && o.direction == f.direction && o.essence == Essence::Audio)
            .position(|o| o.id == f.id)
            .map_or(1, |i| i + 1)
    }

    /// Son nom pour les autres appareils, et son étiquette de groupe NMOS (BCP-002-01 :
    /// « flux:essence »), pour que les contrôleurs montrent ses essences ensemble.
    pub fn nmos_names(&self, f: &Flow) -> (String, String) {
        let n = self.nth_audio(f);
        let what = match f.essence {
            Essence::Video => "Video".to_string(),
            Essence::Audio => format!("Audio {n}"),
            Essence::Data => "ANC".to_string(),
        };
        (f.display_name(n), format!("{}:{what}", f.name))
    }

    /// La vidéo d'un flux : son format (vide : le format par défaut, voir `idle_video`).
    pub fn video_of(&self, f: &Flow) -> Option<(u32, u32, (u32, u32), bool)> {
        if f.format.trim().is_empty() {
            let v = self.idle_video();
            Some((v.width, v.height, v.rate, v.interlaced))
        } else {
            parse_format(&f.format)
        }
    }

    /// La cadence interne, quand elle compte : sans synchro externe, c'est-à-dire ni PTP (l'heure
    /// suit les serveurs NTP) ni référence suivie par une carte SDI (genlock). None : la synchro
    /// est externe, chaque flux suit sa propre cadence.
    pub fn internal_rate(&self) -> Option<strata_core::timecode::TcRate> {
        let external = self.clock.source == clock::TimeSource::Ptp || self.cards.iter().any(|c| c.genlock);
        (!external).then_some(self.clock.house.rate)
    }

    /// Le format du noir tenu tant que rien n'arrive (une sortie qu'aucune appli n'alimente
    /// encore, une source dont le format n'est pas encore connu), et d'un flux sans format :
    /// en 1080 à la cadence interne sans synchro externe (entrelacé à 25 et 29,97), 1080i50
    /// sinon. Dès qu'un flux arrive, c'est son format qui compte.
    pub fn idle_video(&self) -> strata_mxl::Video {
        let (n, d) = self.internal_rate().map_or((25, 1), |r| r.ratio());
        let interlaced = matches!((n, d), (25, 1) | (30000, 1001));
        strata_mxl::Video { width: 1920, height: 1080, rate: (n as u32, d as u32), interlaced }
    }

    /// Les adresses des deux ports média (en DPDK, leur adresse fixe : le noyau ne les voit plus).
    pub fn media_ips(&self) -> [Option<Ipv4Addr>; 2] {
        let r = &self.network;
        let one = |iface: &str, address: &str| -> Option<Ipv4Addr> {
            if r.media_io == MediaIo::Dpdk {
                if iface.is_empty() {
                    return None;
                }
                st2110io::dpdk_address_now(iface, address).and_then(|a| st2110io::media_cidr(&a)).map(|x| x.0)
            } else if iface.is_empty() {
                None
            } else {
                net::interface_ip(iface)
            }
        };
        [one(&r.media1, &r.media1_address), one(&r.media2, &r.media2_address)]
    }
}

/// Le nom du format ST 2110 d'une vidéo du serveur, si un flux envoyé peut la suivre : une taille
/// de diffusion (celles de `parse_format`) à une cadence que MTL sait envoyer.
pub fn followable(v: &strata_mxl::Video) -> Option<String> {
    let f = (v.width, v.height, v.rate, v.interlaced);
    let name = crate::nmos::sdp::format_name(f);
    (parse_format(&name) == Some(f) && strata_mtl::has_rate(&strata_mtl::Video { width: v.width, height: v.height, rate: v.rate, interlaced: v.interlaced }))
        .then_some(name)
}

/// Les flux ST 2110 envoyés suivent le format de ce qu'ils envoient (la source du Core réglée, ou
/// ce qu'une appli écrit) : celui dont la source est à un autre format le prend dans les réglages,
/// avec les données annexes de son flux (elles vont à la cadence de l'image). Le flux se rouvre
/// alors à ce format, son SDP et NMOS suivent. Sans source (rien d'écrit), le dernier format
/// reste. Rend les flux changés : (nom, format d'avant, format pris).
pub fn follow_sources(cfg: &mut HardwareConfig, video_of_source: impl Fn(&str) -> Option<strata_mxl::Video>) -> Vec<(String, String, String)> {
    let sent = cfg.send_flows();
    let mut changes = Vec::new();
    for f in cfg.flows.iter().filter(|f| f.enabled && f.direction == Direction::Output && f.essence == Essence::Video) {
        let Some(v) = sent.get(&f.id).and_then(|name| video_of_source(name)) else { continue };
        if cfg.video_of(f) == Some((v.width, v.height, v.rate, v.interlaced)) {
            continue;
        }
        if let Some(name) = followable(&v) {
            changes.push((f.group_key().to_string(), f.name.clone(), f.format.clone(), name));
        }
    }
    for (group, _, _, name) in &changes {
        for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.group_key() == group && f.essence != Essence::Audio) {
            f.format = name.clone();
        }
    }
    changes.into_iter().map(|(_, flow, before, now)| (flow, before, now)).collect()
}

/// Une vidéo d'après son nom : « 1080i50 », « 720p59.94 », « 2160p25 ».
pub fn parse_format(s: &str) -> Option<(u32, u32, (u32, u32), bool)> {
    let s = s.trim().to_ascii_lowercase();
    let (h, rest, interlaced) = if let Some((h, r)) = s.split_once('i') {
        (h, r, true)
    } else {
        let (h, r) = s.split_once('p')?;
        (h, r, false)
    };
    let height: u32 = h.parse().ok()?;
    let width = match height {
        480 => 720,
        576 => 720,
        720 => 1280,
        1080 => 1920,
        2160 => 3840,
        4320 => 7680,
        _ => return None,
    };
    // En entrelacé, le nom donne les trames par seconde (1080i50 : 25 images).
    let field_rate: f64 = rest.parse().ok()?;
    let frame_rate = if interlaced { field_rate / 2.0 } else { field_rate };
    let rate = if (frame_rate - frame_rate.round()).abs() < 0.001 { (frame_rate.round() as u32, 1) } else { ((frame_rate.ceil() as u32) * 1000, 1001) };
    Some((width, height, rate, interlaced))
}

pub(super) fn first_port() -> u8 {
    1
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PtpSettings {
    /// Domaine PTP (SMPTE ST 2059-2 : 127 par défaut).
    pub domain: u8,
    /// TAI − UTC en secondes (37 depuis 2017) : l'horloge du système est en UTC, PTP et RTP en TAI.
    pub tai_offset: u32,
    /// Le transport des messages : UDP/IPv4 (ST 2059-2, AES67), ou Ethernet (L2).
    pub transport: PtpTransport,
    /// La mesure du délai : bout à bout (E2E, avec un grandmaster ou des switchs « boundary »),
    /// ou pair à pair (P2P, des switchs « transparent » P2P).
    pub delay: PtpDelay,
    /// Les intervalles, en log2 de secondes (-3 : 8 par seconde ; 0 : une ; 1 : toutes les 2 s).
    /// Ceux des annonces doivent être ceux du grandmaster : ptp4l en déduit le délai au-delà
    /// duquel un maître est perdu, et le temps qu'il faut pour en retenir un.
    pub log_announce: i8,
    pub log_sync: i8,
    pub log_delay_req: i8,
    /// Annonces manquées avant de tenir le maître pour perdu.
    pub announce_timeout: u8,
    /// L'horodatage : par la carte réseau (précis, sa propre horloge), par le système (une carte
    /// sans horloge, une VM : le PTP est alors mesuré, pas suivi), ou selon la carte.
    pub timestamping: PtpStamping,
    /// La version des messages : 0 pour PTP 2.0 (IEEE 1588-2008, celle de ST 2059-2 et AES67),
    /// 1 pour 2.1 (IEEE 1588-2019). linuxptp 4 envoie du 2.1 par défaut, que des grandmasters et
    /// des switchs plus anciens ignorent (ses demandes de délai restent sans réponse).
    pub minor_version: u8,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PtpTransport {
    #[default]
    Udpv4,
    L2,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PtpDelay {
    #[default]
    E2e,
    P2p,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PtpStamping {
    #[default]
    Auto,
    Hardware,
    Software,
}

impl Default for PtpSettings {
    fn default() -> Self {
        // SMPTE ST 2059-2.
        PtpSettings {
            domain: 127,
            tai_offset: 37,
            transport: PtpTransport::Udpv4,
            delay: PtpDelay::E2e,
            log_announce: -2,
            log_sync: -3,
            log_delay_req: -3,
            announce_timeout: 3,
            timestamping: PtpStamping::Auto,
            minor_version: 0,
        }
    }
}
