//! DeckLink cards as the machine has them (Réglages › Matériel › Cartes SDI): the devices
//! Desktop Video lists, grouped into physical cards, with the layout of their bracket (the
//! per-model table below) and the Desktop Video device behind each SDI connector. Taken from CG
//! (`cg-server/src/decklink.rs`); the profiles (duplex) are left to a later step.
//!
//! `STRATA_FAKE_DECKLINK=quad2,8kpro` (also `duo2`, `minimonitor`) makes up
//! cards instead of asking the driver, to work on the page without them.

use serde::Serialize;

use strata_decklink::DeviceInfo;

/// The connectors of a bracket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Jack {
    /// DIN 1.0/2.3 ("micro-BNC"), gold, ≈7 mm nut.
    Din,
    /// Full-size BNC, chrome, ≈12.7 mm nut.
    Bnc,
}

/// What an SDI connector can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Port {
    In,
    Out,
    Both,
}

/// What a card can key (DeckLink SDK, `IDeckLinkKeyer`): a keyer works on
/// a pair of connectors in full duplex: the external keyer sends the fill
/// on the first and the key on the second; the internal keyer keys over
/// the video coming into the first and sends the result on the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Keying {
    pub internal: bool,
    pub external: bool,
    /// The connector pairs (numbers as printed, the first one first).
    pub pairs: &'static [[u32; 2]],
    /// One Desktop Video profile for the whole card (8K Pro); else each
    /// pair has its own (Duo 2, Quad 2: half or full duplex per pair).
    pub card_profile: bool,
}

const NO_KEYING: Keying = Keying { internal: false, external: false, pairs: &[], card_profile: false };

/// A DeckLink model, seen from the back of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// As `IDeckLink::GetModelName` reports it (compared ignoring case).
    pub name: &'static str,
    /// The model id of the cards declared by hand before detection.
    pub legacy: &'static str,
    pub jack: Jack,
    /// SDI connectors (REF not counted).
    pub connectors: u32,
    /// The connector numbers from the top of the vertical bracket to the
    /// bottom (the REF, when there is one, comes last, next to the
    /// motherboard); empty: not known, in numeric order.
    pub order: &'static [u32],
    /// Has a reference input; None: as the driver says.
    pub reference: Option<bool>,
    /// What each connector can do; empty: inputs and outputs.
    pub ports: &'static [Port],
    pub keying: Keying,
}

/// The models whose bracket is known. To add one or fix an order, edit
/// its entry (connector numbers as printed on the bracket, top to bottom).
pub const MODELS: &[Model] = &[
    // Nine gold DIN connectors, from a photo of the user's machine.
    Model {
        name: "DeckLink Quad 2",
        legacy: "quad2",
        jack: Jack::Din,
        connectors: 8,
        order: &[8, 4, 7, 3, 6, 2, 5, 1],
        reference: Some(true),
        ports: &[],
        // Keying on each pair, HD at most.
        keying: Keying { internal: true, external: true, pairs: &[[1, 2], [3, 4], [5, 6], [7, 8]], card_profile: false },
    },
    // Five chrome BNC (4 × 12G-SDI + REF), from the same photo. Most likely
    // the 8K Pro (forums report its 1-3-2-4 order) but not confirmed: fix
    // the order here when the card says otherwise.
    Model {
        name: "DeckLink 8K Pro",
        legacy: "8kPro",
        jack: Jack::Bnc,
        connectors: 4,
        order: &[4, 2, 3, 1],
        reference: Some(true),
        ports: &[],
        // Four sub-devices in half duplex (each connector an input or an
        // output), or two in full duplex (a pair each: keying).
        keying: Keying { internal: true, external: true, pairs: &[[1, 2], [3, 4]], card_profile: true },
    },
    // The following brackets are not documented in the SDK: connectors in
    // numeric order, the REF only when the driver reports one.
    Model {
        name: "DeckLink Duo 2",
        legacy: "duo2",
        jack: Jack::Din,
        connectors: 4,
        order: &[],
        reference: None,
        ports: &[],
        keying: Keying { internal: true, external: true, pairs: &[[1, 2], [3, 4]], card_profile: false },
    },
    Model {
        name: "DeckLink SDI 4K",
        legacy: "sdi4k",
        jack: Jack::Bnc,
        connectors: 2,
        order: &[],
        reference: None,
        ports: &[Port::In, Port::Out],
        // Over its input, out of its output.
        keying: Keying { internal: true, external: false, pairs: &[[1, 2]], card_profile: false },
    },
    Model {
        name: "DeckLink Mini Monitor",
        legacy: "miniMonitor",
        jack: Jack::Bnc,
        connectors: 1,
        order: &[],
        reference: None,
        ports: &[Port::Out],
        keying: NO_KEYING,
    },
    Model {
        name: "DeckLink Mini Monitor 4K",
        legacy: "miniMonitor",
        jack: Jack::Bnc,
        connectors: 1,
        order: &[],
        reference: None,
        ports: &[Port::Out],
        keying: NO_KEYING,
    },
    Model {
        name: "DeckLink Mini Recorder",
        legacy: "miniRecorder",
        jack: Jack::Bnc,
        connectors: 1,
        order: &[],
        reference: None,
        ports: &[Port::In],
        keying: NO_KEYING,
    },
    Model {
        name: "DeckLink Mini Recorder 4K",
        legacy: "miniRecorder",
        jack: Jack::Bnc,
        connectors: 1,
        order: &[],
        reference: None,
        ports: &[Port::In],
        keying: NO_KEYING,
    },
];

/// The table entry of a model name.
pub fn model(name: &str) -> Option<&'static Model> {
    let name = name.trim();
    MODELS.iter().find(|m| m.name.eq_ignore_ascii_case(name))
}

/// A physical card: the devices Desktop Video lists for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedCard {
    /// What identifies the card across reboots (hex of its device group
    /// id, else of its persistent id; `dev-N` when the driver gives none).
    pub id: String,
    pub model_name: String,
    /// The model id of hand-declared cards (`other` when not in the table).
    pub legacy_model: String,
    /// SDI connectors (REF not counted).
    pub connectors: u32,
    /// The Desktop Video device of each connector (index = connector − 1).
    pub devices: Vec<u32>,
    /// What each connector can do.
    pub ports: Vec<Port>,
    pub has_reference: bool,
    pub reference_locked: Option<bool>,
    /// `blackBurst` or `triLevel`, when a signal is there.
    pub reference_kind: Option<&'static str>,
    /// Its format ("625i50", "1080i50").
    pub reference_format: Option<String>,
    /// `pcie`, `usb`, `thunderbolt`.
    pub interface: Option<&'static str>,
    /// Where the card sits (hex).
    pub topological_id: Option<String>,
    /// Of its first sub-device (hex).
    pub persistent_id: Option<String>,
    /// The active profile and those it can switch to (fourcc).
    pub profile: Option<String>,
    pub profiles: Vec<String>,
    /// The active profile of the device of each connector.
    #[serde(skip)]
    pub connector_profiles: Vec<Option<String>>,
    /// The driver says the card has an internal / external keyer.
    pub internal_keyer: bool,
    pub external_keyer: bool,
    /// Each connector that is the second half of a full-duplex pair in the active profile: the
    /// output of the pair (loop-through, or fill/key), never an input.
    pub paired: Vec<bool>,
    /// Some connectors work in full-duplex pairs.
    pub full_duplex: bool,
    /// A signal on each connector's input, from the card's status: known even when the connector
    /// is not captured (an input switched off in Sources, a free connector). None: the driver does
    /// not say.
    pub signals: Vec<Option<bool>>,
    /// Its format ("1080i50"), when there is one.
    pub signal_formats: Vec<Option<String>>,
}

fn fourcc(v: u32) -> String {
    String::from_utf8_lossy(&v.to_be_bytes()).into_owned()
}

fn from_fourcc(s: &str) -> Option<u32> {
    let b: [u8; 4] = s.as_bytes().try_into().ok()?;
    Some(u32::from_be_bytes(b))
}

/// La référence vue par les sorties en marche, par carte (et quand) : une sortie ouverte lit
/// l'état de la référence tel que la carte le suit.
static LIVE_REF: std::sync::Mutex<Option<std::collections::HashMap<String, (std::time::Instant, bool)>>> = std::sync::Mutex::new(None);

/// Ce qu'une sortie en marche lit de la référence de sa carte.
pub fn note_reference(card: &str, locked: bool) {
    let mut m = LIVE_REF.lock().unwrap_or_else(|e| e.into_inner());
    m.get_or_insert_with(Default::default).insert(card.to_string(), (std::time::Instant::now(), locked));
}

/// La grille des images d'une sortie calée sur la REF, sur l'horloge matérielle de la carte :
/// le début d'une image (µs) et leur durée, et quand on l'a lue.
type Grids = std::collections::HashMap<String, (i64, i64, std::time::Instant)>;
static GRID: std::sync::Mutex<Option<Grids>> = std::sync::Mutex::new(None);

/// Une sortie de la carte, calée sur la REF, lit sa grille : (maintenant, temps dans l'image,
/// durée d'une image), en µs sur l'horloge matérielle de la carte.
pub fn note_grid(card: &str, (now, in_frame, per): (i64, i64, i64)) {
    let mut m = GRID.lock().unwrap_or_else(|e| e.into_inner());
    m.get_or_insert_with(Default::default).insert(card.to_string(), (now - in_frame, per, std::time::Instant::now()));
}

/// La grille de la REF sur la carte (début d'une image, durée), lue il y a moins de 3 s.
pub fn ref_grid(card: &str) -> Option<(i64, i64)> {
    let m = GRID.lock().unwrap_or_else(|e| e.into_inner());
    m.as_ref()?.get(card).filter(|(_, _, at)| at.elapsed() < std::time::Duration::from_secs(3)).map(|(s, p, _)| (*s, *p))
}

/// La référence lue par une sortie de la carte il y a moins de 5 s.
fn live_reference(card: &str) -> Option<bool> {
    let m = LIVE_REF.lock().unwrap_or_else(|e| e.into_inner());
    m.as_ref()?.get(card).filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(5)).map(|(_, l)| *l)
}

fn hex(v: i64) -> String {
    format!("{:X}", v as u64)
}

/// The reference signal of a `BMDDisplayMode`: black burst (SD) or
/// tri-level (HD), and its format.
fn reference_of(mode: u32) -> (&'static str, String) {
    let name = match &mode.to_be_bytes() {
        b"ntsc" | b"nt23" | b"ntsp" => "525i59.94",
        b"pal " | b"palp" => "625i50",
        b"Hi50" => "1080i50",
        b"Hi59" => "1080i59.94",
        b"Hi60" => "1080i60",
        b"Hp23" => "1080p23.98",
        b"Hp24" => "1080p24",
        b"Hp25" => "1080p25",
        b"Hp29" => "1080p29.97",
        b"Hp30" => "1080p30",
        b"Hp50" => "1080p50",
        b"Hp59" => "1080p59.94",
        b"Hp60" => "1080p60",
        b"hp50" => "720p50",
        b"hp59" => "720p59.94",
        b"hp60" => "720p60",
        _ => "",
    };
    let sd = name.starts_with("525") || name.starts_with("625");
    let name = if name.is_empty() { fourcc(mode).trim().to_string() } else { name.to_string() };
    (if sd { "blackBurst" } else { "triLevel" }, name)
}

/// The connector a device starts at (1 = SDI 1). Desktop Video names the
/// sub-devices of a card after it ("DeckLink Quad (5)") and lists them in
/// its own order (1, 5, 2, 6… on a Quad 2): the number in the name wins,
/// else the sub-device index + 1.
fn connector_of(d: &DeviceInfo, connectors: u32) -> Option<u32> {
    let named = d.display_name.trim_end().strip_suffix(')').and_then(|s| s.rsplit_once('(')).and_then(|(_, n)| n.trim().parse::<u32>().ok());
    let sub = d.sub_device_index.and_then(|i| u32::try_from(i).ok()).map(|i| i + 1);
    named.filter(|n| (1..=connectors).contains(n)).or(sub.filter(|n| (1..=connectors).contains(n)))
}

/// Devices grouped into cards: by device group id (shared by the
/// sub-devices of a card), else by persistent id, else one card each.
pub fn group(devices: &[DeviceInfo]) -> Vec<DetectedCard> {
    let key = |d: &DeviceInfo| d.group_id.or(d.persistent_id).map(hex).unwrap_or_else(|| format!("dev-{}", d.index));
    let mut keys: Vec<String> = Vec::new();
    for d in devices {
        let k = key(d);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys.into_iter()
        .map(|k| {
            let mut devs: Vec<&DeviceInfo> = devices.iter().filter(|d| key(d) == k).collect();
            devs.sort_by_key(|d| (d.sub_device_index.unwrap_or(i64::MAX), d.index));
            card(k, &devs)
        })
        .collect()
}

fn card(id: String, devs: &[&DeviceInfo]) -> DetectedCard {
    let first = devs[0];
    let m = model(&first.model_name);
    let count = devs.len() as u32;
    let subs = first.sub_devices.and_then(|n| u32::try_from(n).ok());
    let connectors = m.map(|m| m.connectors).unwrap_or_else(|| subs.unwrap_or(count).max(count).max(1));
    // The device of each connector; a single device drives them all.
    let mut slots: Vec<Option<u32>> = vec![None; connectors as usize];
    if count == 1 {
        slots.fill(Some(first.index));
    } else {
        let mut left = Vec::new();
        for d in devs {
            match connector_of(d, connectors) {
                Some(n) if slots[n as usize - 1].is_none() => slots[n as usize - 1] = Some(d.index),
                _ => left.push(d.index),
            }
        }
        for s in slots.iter_mut().filter(|s| s.is_none()) {
            if left.is_empty() {
                break;
            }
            *s = Some(left.remove(0));
        }
    }
    // Connectors no device drives in the active profile (a full-duplex
    // pair): the card's first device.
    let devices: Vec<u32> = slots.into_iter().map(|s| s.unwrap_or(first.index)).collect();
    let connector_profiles = devices.iter().map(|i| devs.iter().find(|d| d.index == *i).and_then(|d| d.profile).map(fourcc)).collect();
    // What each connector can do, from its own device in the active profile (a full-duplex pair:
    // one input, its partner only an output).
    let caps_of = |i: usize| devs.iter().find(|d| d.index == devices[i]).map_or(first.caps, |d| d.caps);
    let ports: Vec<Port> = (0..connectors as usize)
        .map(|i| {
            let c = caps_of(i);
            match m.and_then(|m| m.ports.get(i)) {
                Some(p) => *p,
                None if c.inactive => Port::Out,
                None if !c.input && c.output => Port::Out,
                None if c.input && !c.output => Port::In,
                None => Port::Both,
            }
        })
        .collect();
    let paired: Vec<bool> = (0..connectors as usize).map(|i| caps_of(i).inactive).collect();
    let full_duplex = devs.iter().any(|d| d.caps.full_duplex || d.caps.inactive);
    let has_reference = m.and_then(|m| m.reference).unwrap_or_else(|| devs.iter().any(|d| d.has_reference_input));
    // La référence : vue par une sortie en marche (le plus sûr), sinon par un des appareils de la
    // carte (un seul calé suffit : sur une carte à plusieurs appareils, les autres peuvent dire
    // non), ou un format de référence reconnu (le signal est là).
    let seen_mode = devs.iter().filter_map(|d| d.reference_mode).find(|m| !reference_of(*m).1.is_empty());
    let from_devices =
        if devs.iter().any(|d| d.reference_locked == Some(true)) || seen_mode.is_some() { Some(true) } else { devs.iter().find_map(|d| d.reference_locked) };
    let reference_locked = live_reference(&id).or(from_devices);
    let reference = seen_mode.filter(|_| reference_locked == Some(true)).map(reference_of);
    // Le signal de chaque connecteur, lu sur l'état de son appareil : seulement un connecteur qui a
    // le sien (le second d'une paire n'est jamais une entrée).
    let own = |i: usize| devs.iter().find(|d| d.index == devices[i]).filter(|_| !paired[i] && ports[i] != Port::Out);
    let signals: Vec<Option<bool>> = (0..connectors as usize).map(|i| own(i).and_then(|d| d.input_locked)).collect();
    let signal_formats = (0..connectors as usize)
        .map(|i| own(i).filter(|d| d.input_locked == Some(true)).and_then(|d| d.input_mode).map(|m| reference_of(m).1).filter(|f| !f.is_empty()))
        .collect();
    DetectedCard {
        id,
        model_name: if first.model_name.is_empty() { first.display_name.clone() } else { first.model_name.clone() },
        legacy_model: m.map_or("other", |m| m.legacy).to_string(),
        connectors,
        devices,
        ports,
        has_reference,
        reference_locked: reference_locked.filter(|_| has_reference),
        reference_kind: reference.as_ref().map(|r| r.0),
        reference_format: reference.map(|r| r.1),
        interface: first.interface.map(|i| match &i.to_be_bytes() {
            b"usb " => "usb",
            b"thun" => "thunderbolt",
            _ => "pcie",
        }),
        topological_id: first.topological_id.map(hex),
        persistent_id: first.persistent_id.map(hex),
        profile: first.profile.map(fourcc),
        profiles: first.profiles.iter().map(|p| fourcc(*p)).collect(),
        connector_profiles,
        internal_keyer: devs.iter().any(|d| d.caps.internal_keyer),
        external_keyer: devs.iter().any(|d| d.caps.external_keyer),
        paired,
        full_duplex,
        signals,
        signal_formats,
    }
}

/// The models asked for in `STRATA_FAKE_DECKLINK`, if set.
fn fake_models() -> Option<Vec<String>> {
    let v = std::env::var("STRATA_FAKE_DECKLINK").ok()?;
    let v: Vec<String> = v.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
    (!v.is_empty()).then_some(v)
}

/// A made-up card: model, display name, Desktop Video order of its
/// connectors, group id, reference (locked, signal), profiles.
type Fake = (&'static str, &'static str, &'static [u32], i64, Option<(bool, &'static [u8; 4])>, &'static [&'static str]);

/// The profile chosen for each made-up card (by group id), as Desktop Video would keep it.
static FAKE_PROFILES: std::sync::Mutex<Vec<(i64, u32)>> = std::sync::Mutex::new(Vec::new());

/// Made-up devices, as a driver would list them. In a full-duplex profile, the second half of
/// the sub-devices is inactive (the outputs of the pairs).
pub(crate) fn fake_devices(models: &[String]) -> Vec<DeviceInfo> {
    let mut out = Vec::new();
    let caps = strata_decklink::Caps { output: true, input: true, internal_keyer: true, external_keyer: true, format_detection: true, ..Default::default() };
    for (slot, m) in models.iter().enumerate() {
        // Desktop Video order of the sub-devices (connector numbers).
        let (model, short, order, group, reference, profiles): Fake = match m.as_str() {
            "quad2" => ("DeckLink Quad 2", "DeckLink Quad", &[1, 5, 2, 6, 3, 7, 4, 8], 0x7B10_A04E, Some((true, b"pal ")), &["1dfd", "2dhd"]),
            "8kpro" => ("DeckLink 8K Pro", "DeckLink 8K Pro", &[1, 3, 2, 4], 0x6A3F_291C, Some((false, b"\0\0\0\0")), &["1dfd", "1dhd", "2dfd", "4dhd"]),
            "duo2" => ("DeckLink Duo 2", "DeckLink Duo", &[1, 2, 3, 4], 0x3C21_0B7A, None, &["1dfd", "2dhd"]),
            "minimonitor" => ("DeckLink Mini Monitor 4K", "DeckLink Mini Monitor 4K", &[1], 0x51E0_77D2, None, &[]),
            _ => continue,
        };
        let n = order.len();
        let active = FAKE_PROFILES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(g, _)| *g == group)
            .map(|(_, p)| *p)
            .or_else(|| profiles.last().and_then(|p| from_fourcc(p)));
        // Sub-devices that work: all in half duplex ; 1 or 2 in « 1dfd » / « 2dfd ».
        // Duo 2, Quad 2 : un profil par paire (« 1dfd » : la paire en full duplex) ; 8K Pro : un
        // profil pour la carte.
        let per_pair = !model.contains("8K");
        let working = match active.map(fourcc).as_deref() {
            Some("1dfd") if per_pair => n / 2,
            Some("1dfd" | "1dhd") => 1,
            Some("2dfd") => 2,
            _ => n,
        };
        for c in order {
            let sub = *c as usize - 1;
            let duplex = active.map(fourcc).is_some_and(|p| p.ends_with("fd"));
            let dev_caps = if sub >= working {
                strata_decklink::Caps { input: false, output: false, inactive: true, ..caps }
            } else {
                strata_decklink::Caps { full_duplex: duplex, ..caps }
            };
            let mode = reference.map(|r| u32::from_be_bytes(*r.1)).filter(|m| *m != 0);
            out.push(DeviceInfo {
                index: out.len() as u32,
                display_name: if n > 1 { format!("{short} ({c})") } else { short.to_string() },
                model_name: model.into(),
                persistent_id: Some(group * 16 + i64::from(*c)),
                group_id: Some(group),
                topological_id: Some(((slot as i64 + 2) << 16) + i64::from(*c) - 1),
                sub_device_index: Some(i64::from(*c) - 1),
                sub_devices: Some(n as i64),
                has_reference_input: reference.is_some(),
                reference_locked: reference.map(|r| r.0),
                reference_mode: mode,
                input_locked: None,
                input_mode: None,
                interface: from_fourcc("pci "),
                profile: active,
                profiles: profiles.iter().filter_map(|p| from_fourcc(p)).collect(),
                caps: if model.contains("Monitor") { strata_decklink::Caps { input: false, format_detection: false, ..caps } } else { dev_caps },
            });
        }
    }
    out
}

/// What the driver lists (or the fake cards), and the Desktop Video
/// version. A missing runtime is an empty list, not an error.
/// What the driver sees, kept 2 s (the keeper, the alerts and the pages ask for it often; each
/// look enumerates the devices twice through the driver).
pub fn detect() -> (Vec<DetectedCard>, Option<String>, bool) {
    let mut cache = DETECTED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, seen)) = cache.as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(2) {
            return seen.clone();
        }
    }
    let seen = detect_now();
    *cache = Some((std::time::Instant::now(), seen.clone()));
    for c in seen.0.iter().filter(|c| c.has_reference) {
        if let Some(l) = c.reference_locked {
            note_reference_state(&c.id, l);
        }
    }
    seen
}

/// L'histoire de la référence d'une carte : calée depuis quand, ses pertes de calage.
#[derive(Default)]
struct RefHistory {
    locked: Option<bool>,
    /// Depuis quand elle est dans cet état (ms).
    since: i64,
    /// Les pertes de calage (ms), les 24 dernières heures.
    losses: std::collections::VecDeque<i64>,
}

static REF_HISTORY: std::sync::Mutex<Option<std::collections::HashMap<String, RefHistory>>> = std::sync::Mutex::new(None);

fn note_reference_state(card: &str, locked: bool) {
    let now = crate::logs::now_ms();
    let mut m = REF_HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    let h = m.get_or_insert_with(Default::default).entry(card.to_string()).or_default();
    if h.locked != Some(locked) {
        if h.locked == Some(true) && !locked {
            h.losses.push_back(now);
        }
        h.locked = Some(locked);
        h.since = now;
    }
    while h.losses.front().is_some_and(|t| now - t > 24 * 3600 * 1000) {
        h.losses.pop_front();
    }
}

/// Depuis quand la référence de la carte est dans son état (ms) et ses pertes sur 24 h.
pub fn reference_history(card: &str) -> (Option<i64>, usize) {
    let m = REF_HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    m.as_ref().and_then(|m| m.get(card)).map_or((None, 0), |h| (Some(h.since), h.losses.len()))
}

type Detected = (Vec<DetectedCard>, Option<String>, bool);
static DETECTED: std::sync::Mutex<Option<(std::time::Instant, Detected)>> = std::sync::Mutex::new(None);

/// Forgets what was seen (a card switched to another profile).
pub fn forget() {
    *DETECTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *DIAGNOSIS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn detect_now() -> (Vec<DetectedCard>, Option<String>, bool) {
    if let Some(models) = fake_models() {
        return (group(&fake_devices(&models)), Some("14.2".into()), true);
    }
    let devices = strata_decklink::device_infos();
    LOADED.store(devices.is_ok(), std::sync::atomic::Ordering::Relaxed);
    let devices = devices.unwrap_or_default();
    let version = if devices.is_empty() { None } else { strata_decklink::runtime_version() };
    (group(&devices), version, false)
}

/// La bibliothèque Desktop Video a répondu à la dernière recherche des cartes. Elle n'est chargée
/// qu'une fois par processus : installée après le démarrage du Core, elle ne répond qu'après son
/// redémarrage.
static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ce qui empêche des cartes de se montrer : vues sur le bus PCI, par le module du pilote, et
/// l'état de leur firmware.
#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    /// Les cartes Blackmagic sur le bus PCI (fabricant 0xbdbd).
    pub pci: usize,
    /// Les périphériques du module `blackmagic_io` (`/dev/blackmagic/io*`).
    pub nodes: usize,
    /// La bibliothèque Desktop Video répond dans ce processus.
    pub loaded: bool,
    /// Ce que dit `BlackmagicFirmwareUpdater status`.
    pub firmware: Vec<Firmware>,
}

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Firmware {
    pub index: u32,
    pub device: String,
    pub model: String,
    pub version: String,
    /// `OK`, `PLEASE_UPDATE`…
    pub status: String,
}

impl Firmware {
    pub fn outdated(&self) -> bool {
        self.status != "OK"
    }
}

/// Une ligne de `BlackmagicFirmwareUpdater status` :
/// `0:\t/dev/blackmagic/io0 [DeckLink 8K Pro]\t0x65\tPLEASE_UPDATE`.
pub fn parse_firmware_line(line: &str) -> Option<Firmware> {
    let (index, rest) = line.trim().split_once(':')?;
    let index = index.trim().parse().ok()?;
    let (device, rest) = rest.trim().split_once(char::is_whitespace)?;
    let (model, rest) = match rest.trim().strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((m, r)) => (m.trim().to_string(), r),
        None => (String::new(), rest),
    };
    let mut words = rest.split_whitespace();
    let version = words.next()?.to_string();
    let status = words.last()?.to_string();
    Some(Firmware { index, device: device.to_string(), model, version, status })
}

fn count_pci() -> usize {
    std::fs::read_dir("/sys/bus/pci/devices")
        .map(|d| d.flatten().filter(|e| std::fs::read_to_string(e.path().join("vendor")).is_ok_and(|v| v.trim() == "0xbdbd")).count())
        .unwrap_or(0)
}

fn count_nodes() -> usize {
    std::fs::read_dir("/dev/blackmagic").map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("io")).count()).unwrap_or(0)
}

fn firmware_status() -> Vec<Firmware> {
    // L'outil interroge chaque carte ; un pilote bloqué ne doit pas figer le Core.
    let Ok(out) = crate::cmd::run("BlackmagicFirmwareUpdater", &["status"], std::time::Duration::from_secs(10)) else {
        return Vec::new();
    };
    out.stdout.lines().filter_map(parse_firmware_line).collect()
}

static DIAGNOSIS: std::sync::Mutex<Option<(std::time::Instant, Diagnosis)>> = std::sync::Mutex::new(None);

/// Le diagnostic, gardé 30 s (l'outil du firmware interroge chaque carte).
pub fn diagnose() -> Diagnosis {
    if fake_models().is_some() {
        return Diagnosis { loaded: true, ..Default::default() };
    }
    if let Some((at, d)) = DIAGNOSIS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(30) {
            return Diagnosis { loaded: LOADED.load(std::sync::atomic::Ordering::Relaxed), ..d.clone() };
        }
    }
    // Hors du verrou : l'outil du firmware peut prendre des secondes.
    let nodes = count_nodes();
    let d = Diagnosis {
        pci: count_pci(),
        nodes,
        loaded: LOADED.load(std::sync::atomic::Ordering::Relaxed),
        firmware: if nodes > 0 { firmware_status() } else { Vec::new() },
    };
    *DIAGNOSIS.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), d.clone()));
    d
}

/// Switches a card to a profile (`2dhd` : every connector on its own ; `1dfd` : full-duplex pairs,
/// an input and its output ; on an 8K Pro, `4dhd`, `2dfd`…), on each of its pairs. The captures
/// on that card must be stopped first.
pub fn set_card_profile(card: &DetectedCard, profile: &str, simulated: bool) -> Result<(), String> {
    let r = set_card_profile_now(card, profile, simulated);
    forget();
    r
}

fn set_card_profile_now(card: &DetectedCard, profile: &str, simulated: bool) -> Result<(), String> {
    let target = from_fourcc(profile).ok_or("not a DeckLink profile")?;
    if !card.profiles.iter().any(|p| p == profile) {
        return Err(format!("{} has no such mode", card.model_name));
    }
    if simulated {
        let group = i64::from_str_radix(&card.id, 16).map_err(|e| e.to_string())?;
        let mut f = FAKE_PROFILES.lock().unwrap_or_else(|e| e.into_inner());
        f.retain(|(g, _)| *g != group);
        f.push((group, target));
        return Ok(());
    }
    let mut ids: Vec<u32> = card.devices.clone();
    ids.dedup();
    // Activer un profil change toute une paire : les appareils déjà dans ce profil sont sautés.
    for id in ids {
        let infos = strata_decklink::device_infos()?;
        let Some(d) = infos.iter().find(|d| d.index == id) else { continue };
        if d.profile == Some(target) || !d.profiles.contains(&target) {
            continue;
        }
        strata_decklink::set_profile(id, target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn firmware_status_lines() {
        let f = parse_firmware_line("0:\t/dev/blackmagic/io0 [DeckLink 8K Pro]\t0x65\tPLEASE_UPDATE").unwrap();
        assert_eq!((f.index, f.device.as_str(), f.model.as_str(), f.version.as_str()), (0, "/dev/blackmagic/io0", "DeckLink 8K Pro", "0x65"));
        assert!(f.outdated());
        let f = parse_firmware_line("3: /dev/blackmagic/io3 [DeckLink Duo 2] 0x0b OK").unwrap();
        assert_eq!((f.index, f.model.as_str()), (3, "DeckLink Duo 2"));
        assert!(!f.outdated());
        assert_eq!(parse_firmware_line("No Blackmagic Design devices were found."), None);
        assert_eq!(parse_firmware_line("1:\t/dev/blackmagic/io1 [DeckLink 8K Pro]\t0x65"), None);
    }

    #[test]
    fn a_full_duplex_pair_has_one_input_and_its_output() {
        let mut devs = fake_devices(&["quad2".into()]);
        // Le pilote : les quatre derniers connecteurs sont les sorties des paires.
        for d in &mut devs {
            let c = connector_of(d, 8).unwrap();
            if c > 4 {
                d.caps = strata_decklink::Caps { input: false, output: false, inactive: true, ..d.caps };
            } else {
                d.caps.full_duplex = true;
            }
        }
        let card = &group(&devs)[0];
        assert_eq!(card.ports[..4], [Port::Both; 4]);
        assert_eq!(card.ports[4..], [Port::Out; 4]);
        assert_eq!(card.paired, vec![false, false, false, false, true, true, true, true]);
        assert!(card.full_duplex);
    }
    use super::*;

    #[test]
    fn quad2_sub_devices_map_to_their_connectors() {
        let cards = group(&fake_devices(&["quad2".into(), "8kpro".into()]));
        assert_eq!(cards.len(), 2);
        let q = &cards[0];
        assert_eq!(q.model_name, "DeckLink Quad 2");
        assert_eq!(q.legacy_model, "quad2");
        assert_eq!(q.connectors, 8);
        // Listed 1, 5, 2, 6, 3, 7, 4, 8: SDI 5 is the second device.
        assert_eq!(q.devices, vec![0, 2, 4, 6, 1, 3, 5, 7]);
        assert!(q.has_reference);
        assert_eq!(q.reference_kind, Some("blackBurst"));
        assert_eq!(q.reference_format.as_deref(), Some("625i50"));
        let p = &cards[1];
        assert_eq!(p.devices, vec![8, 10, 9, 11]);
        assert_eq!(p.reference_locked, Some(false));
        assert_eq!(p.profile.as_deref(), Some("4dhd"));
        assert_ne!(p.id, q.id);
    }

    #[test]
    fn unknown_cards_fall_back_to_what_the_driver_says() {
        let d = DeviceInfo {
            index: 3,
            display_name: "DeckLink Something".into(),
            model_name: "DeckLink Something".into(),
            caps: strata_decklink::Caps { output: true, ..Default::default() },
            ..Default::default()
        };
        let c = &group(&[d])[0];
        assert_eq!(c.id, "dev-3");
        assert_eq!(c.legacy_model, "other");
        assert_eq!((c.connectors, c.devices.clone()), (1, vec![3]));
        assert_eq!(c.ports, vec![Port::Out]);
        assert!(!c.has_reference);
    }

    #[test]
    fn a_signal_is_read_on_a_connector_nobody_captures() {
        // The card's status says a signal is locked on the input, and its format: known on the
        // connector even while no capture runs there (an input switched off in Sources).
        let d = DeviceInfo {
            index: 0,
            display_name: "DeckLink Something".into(),
            model_name: "DeckLink Something".into(),
            caps: strata_decklink::Caps { input: true, output: true, ..Default::default() },
            input_locked: Some(true),
            input_mode: Some(u32::from_be_bytes(*b"Hi50")),
            ..Default::default()
        };
        let c = &group(std::slice::from_ref(&d))[0];
        assert_eq!(c.signals, vec![Some(true)]);
        assert_eq!(c.signal_formats, vec![Some("1080i50".to_string())]);
        let quiet = DeviceInfo { input_locked: Some(false), input_mode: None, ..d.clone() };
        assert_eq!(group(&[quiet])[0].signals, vec![Some(false)]);
        let mute = DeviceInfo { input_locked: None, input_mode: None, ..d };
        let c = &group(&[mute])[0];
        assert_eq!((c.signals.clone(), c.signal_formats.clone()), (vec![None], vec![None]));
    }

    #[test]
    fn the_layout_table_is_consistent() {
        for m in MODELS {
            if !m.order.is_empty() {
                let mut o = m.order.to_vec();
                o.sort();
                assert_eq!(o, (1..=m.connectors).collect::<Vec<_>>(), "{}", m.name);
            }
            assert!(m.ports.is_empty() || m.ports.len() == m.connectors as usize);
        }
        assert_eq!(model("decklink quad 2").map(|m| m.legacy), Some("quad2"));
    }
}
