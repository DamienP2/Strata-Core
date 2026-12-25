//! Ce que les réglages doivent respecter : normalisés, complétés, refusés.
use super::*;

pub(super) fn is_multicast(a: &SocketAddrV4) -> bool {
    a.ip().is_multicast() && a.port() > 0
}

impl HardwareConfig {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("hardware.json")
    }

    /// Lu une fois par révision du fichier (le gardien, les alertes, NMOS et les pages le
    /// demandent souvent) : ensuite, une copie de ce qui est en mémoire.
    pub fn load(data_dir: &Path) -> Self {
        type Seen = std::collections::HashMap<PathBuf, (String, HardwareConfig)>;
        static CACHE: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
        let path = Self::path(data_dir);
        let rev = revision(data_dir);
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let map = cache.get_or_insert_with(Default::default);
        if let Some((r, cfg)) = map.get(&path) {
            if *r == rev {
                return cfg.clone();
            }
        }
        let mut cfg: HardwareConfig = strata_core::files::read_json(&path).unwrap_or_default();
        // Pas encore de réglages : aucune entrée NDI choisie (`ndi_in::migrate` reprend celles d'avant).
        if !path.exists() {
            cfg.ndi_inputs = Some(Vec::new());
        }
        // Les flux envoyés d'avant (son seul, un son…) : vus complets (vidéo, deux sons, ANC).
        cfg.ensure_ids();
        cfg.normalize_senders();
        cfg.adopt_convention();
        cfg.normalize_receivers();
        convention::fill_numbers(&mut cfg);
        map.insert(path, (rev, cfg.clone()));
        cfg
    }

    /// Un récepteur reçoit dès qu'il a des adresses (branché à la main ou par NMOS), sauf coupé
    /// (`off`, ou par un contrôleur NMOS), et ne rejoint aucun groupe sans elles.
    pub fn normalize_receivers(&mut self) {
        for f in self.flows.iter_mut().filter(|f| f.direction == Direction::Input) {
            if f.unset() || f.off {
                f.enabled = false;
            } else if !f.enabled && f.set_by != "nmos" {
                f.enabled = true;
            }
        }
    }

    /// Allume ou coupe un flux ST 2110, toutes ses essences ; faux : il n'existe pas.
    pub fn switch_flow(&mut self, group: &str, on: bool) -> bool {
        let mut found = false;
        for f in self.flows.iter_mut().filter(|f| f.group_key() == group) {
            found = true;
            if f.direction == Direction::Output {
                f.enabled = on;
                continue;
            }
            f.off = !on;
            // Rallumé ici après une coupure par NMOS : c'est le Core qui l'a réglé en dernier.
            if on && !f.enabled && f.set_by == "nmos" {
                f.set_by.clear();
            }
            f.enabled = on && !f.unset();
        }
        found
    }

    /// Chaque flux envoyé est une vidéo (2110-20 ou -22), deux sons (2110-30) et une ANC (2110-40),
    /// allumée ou non (`unused`). Les réglages d'avant (son seul, un son, plusieurs ANC…) sont
    /// complétés ou réduits, toujours de la même façon (identifiants, adresses de la convention multicast)
    /// : relus deux fois, ils donnent les mêmes flux. Vrai si quelque chose a changé.
    pub fn normalize_senders(&mut self) -> bool {
        let out = |f: &Flow| f.direction == Direction::Output;
        let mut groups: Vec<String> = Vec::new();
        for f in self.flows.iter().filter(|f| out(f)) {
            if !groups.iter().any(|g| g == f.group_key()) {
                groups.push(f.group_key().to_string());
            }
        }
        let mut changed = false;
        // Les essences ajoutées prennent les adresses de la convention (sans elle, des réglages
        // d'avant : les adresses libres suivantes, que `adopt_convention` remplace ensuite).
        let conv = (self.convention.prefix != 0).then(|| self.convention.clone());
        let nums = convention::numbers(self);
        for g in groups {
            let at = self.flows.iter().position(|f| out(f) && f.group_key() == g).unwrap_or(0);
            let members: Vec<Flow> = self.flows.iter().filter(|f| out(f) && f.group_key() == g).cloned().collect();
            let pick = |e: Essence, n: usize| members.iter().filter(|f| f.essence == e).take(n).cloned().collect::<Vec<_>>();
            let (video, audio, data) = (pick(Essence::Video, 1), pick(Essence::Audio, 2), pick(Essence::Data, 1));
            if video.len() == 1 && audio.len() == 2 && data.len() == 1 && members.len() == 4 && members.iter().all(|f| f.group == g) {
                continue;
            }
            changed = true;
            let first = members[0].clone();
            let mut ids: HashSet<String> = self.flows.iter().map(|f| f.id.clone()).collect();
            let mut fresh = |stem: String| {
                let mut id = stem.clone();
                let mut n = 2;
                while ids.contains(&id) {
                    id = format!("{stem}{n}");
                    n += 1;
                }
                ids.insert(id.clone());
                id
            };
            // Les adresses libres suivantes, après la dernière du flux.
            let mut taken: HashSet<Ipv4Addr> = self.flows.iter().flat_map(|f| [Some(*f.red.ip()), f.blue.map(|b| *b.ip())]).flatten().collect();
            let mut red = members.iter().map(|f| *f.red.ip()).max().unwrap_or(Ipv4Addr::new(239, 30, 0, 0));
            let mut blue = members.iter().filter_map(|f| f.blue.map(|b| *b.ip())).max().unwrap_or(Ipv4Addr::new(239, 40, 0, 0));
            let port = first.red.port();
            let n = nums.get(&g).copied().unwrap_or(0);
            let mut next = |essence: Essence, slot: convention::Slot, id: String| {
                let planned = conv.as_ref().and_then(|c| convention::legs(c, slot, convention::part_of(&Flow { essence, ..Flow::default() }), &first, n));
                let (r, b) = match planned {
                    Some(p) => p,
                    None => {
                        red = next_free(red, &taken);
                        taken.insert(red);
                        let b = first.blue.is_some().then(|| {
                            blue = next_free(blue, &taken);
                            taken.insert(blue);
                            SocketAddrV4::new(blue, port)
                        });
                        (SocketAddrV4::new(red, port), b)
                    }
                };
                Flow {
                    id,
                    essence,
                    red: r,
                    blue: b,
                    label: String::new(),
                    format: if essence == Essence::Audio { String::new() } else { first.format.clone() },
                    payload_type: 0,
                    pacing: String::new(),
                    codec: String::new(),
                    bpp: 0.0,
                    unused: false,
                    ..first.clone()
                }
            };
            let mut video = video;
            if video.is_empty() {
                let mut v = next(Essence::Video, convention::Slot::Video, fresh(format!("{g}-video")));
                v.format = String::new();
                video.push(v);
            }
            let mut audio = audio;
            while audio.len() < 2 {
                let stem = if audio.is_empty() { format!("{g}-audio") } else { format!("{g}-audio2") };
                let slot = if audio.is_empty() { convention::Slot::Audio1 } else { convention::Slot::Audio2 };
                let mut a = next(Essence::Audio, slot, fresh(stem));
                if let Some(o) = audio.first() {
                    (a.channels, a.bits, a.ptime_us) = (o.channels, o.bits, o.ptime_us);
                }
                audio.push(a);
            }
            let mut data = data;
            if data.is_empty() {
                let mut d = next(Essence::Data, convention::Slot::Anc, fresh(format!("{g}-anc")));
                d.unused = true;
                data.push(d);
            }
            let mut set: Vec<Flow> = video.into_iter().chain(audio).chain(data).collect();
            for f in &mut set {
                f.group = g.clone();
                if f.essence != Essence::Data {
                    f.unused = false;
                }
            }
            self.flows.retain(|f| !(out(f) && f.group_key() == g));
            let at = at.min(self.flows.len());
            self.flows.splice(at..at, set);
        }
        changed
    }

    /// Des réglages d'avant la convention multicast (lus sans elle) : elle prend ses valeurs par
    /// défaut et les flux envoyés la suivent (rien n'était en production : pas de reprise).
    pub fn adopt_convention(&mut self) {
        if self.convention.prefix != 0 {
            return;
        }
        let c = convention::Convention::default();
        self.convention = c.clone();
        convention::reassign(self, &c, false);
    }

    /// Des identifiants à tous les flux (`flow-1`, `flow-2`…), uniques.
    pub(super) fn ensure_ids(&mut self) {
        let mut taken = HashSet::new();
        for f in &mut self.flows {
            if f.id.trim().is_empty() || !taken.insert(f.id.clone()) {
                let mut n = 1;
                while taken.contains(&format!("flow-{n}")) {
                    n += 1;
                }
                f.id = format!("flow-{n}");
                taken.insert(f.id.clone());
            }
        }
    }

    /// Nettoie et vérifie ; `detected` : les cartes vues, pour ce que chaque connecteur peut faire.
    pub fn check(&mut self, detected: &[decklink::DetectedCard]) -> Result<(), String> {
        self.ensure_ids();
        self.normalize_senders();
        let mut ids = HashSet::new();
        for c in &mut self.cards {
            c.name = c.name.trim().to_string();
            if c.id.trim().is_empty() || !ids.insert(c.id.clone()) {
                return Err("each card is set once".into());
            }
            // Une demi-image du plus grand format calé sur une REF (1080 à 50 Hz : 2640 × 1125 / 2).
            if c.genlock_offset.abs() > 1_485_000 {
                return Err(format!("{}: the genlock offset is out of range", c.name));
            }
            if let Some(d) = detected.iter().find(|d| d.id == c.id) {
                if c.connectors.len() > d.connectors as usize {
                    return Err(format!("{} has {} connectors", d.model_name, d.connectors));
                }
                for (i, k) in c.connectors.iter().enumerate() {
                    let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
                    let ok = match k.function {
                        Function::Input => port != decklink::Port::Out,
                        Function::Output => port != decklink::Port::In,
                        Function::Unused => true,
                    };
                    if !ok {
                        return Err(format!(
                            "SDI {} of {} cannot be an {}",
                            i + 1,
                            d.model_name,
                            if k.function == Function::Input { "input" } else { "output" }
                        ));
                    }
                }
            }
            for k in &mut c.connectors {
                k.name = k.name.trim().to_string();
            }
        }
        let r = &self.network;
        // Des noms d'interface Linux : ils partent dans les fichiers de chrony et de ptp4l (root).
        for (role, name) in
            [("management", &r.management), ("NDI", &r.ndi), ("media 1", &r.media1), ("media 2", &r.media2), ("PTP", &r.ptp), ("NMOS", &self.nmos.interface)]
        {
            if name.len() > 15 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
                return Err(format!("the {role} interface is not an interface name: {name}"));
            }
        }
        if !r.media1.is_empty() && r.media1 == r.media2 {
            return Err("the two media ports need two different interfaces".into());
        }
        let redundant = r.media_mode == MediaMode::Redundant;
        let net_b = r.receives_b();
        let discovery = self.ndi.discovery.trim().to_string();
        if !discovery.chars().all(|c| c.is_ascii_alphanumeric() || ".-:, ".contains(c)) {
            return Err("the NDI discovery servers are addresses separated by commas".into());
        }
        self.ndi.discovery = discovery;
        self.ndi.machine = self.ndi.machine.trim().to_string();
        ndi_out::check(&mut self.ndi_outputs)?;
        if let Some(l) = &mut self.ndi_inputs {
            ndi_in::check(l)?;
        }
        let mut used = HashSet::new();
        for f in &mut self.flows {
            f.name = f.name.trim().to_string();
            f.label = f.label.trim().to_string();
            if f.name.is_empty() {
                return Err("each flow needs a name".into());
            }
            if !f.group.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) || f.group.len() > 64 {
                return Err(format!("{}: bad flow group", f.name));
            }
            if !["", "N", "NL", "W"].contains(&f.pacing.as_str()) {
                return Err(format!("{}: the pacing is N, NL or W", f.name));
            }
            if !["", "jpegxs"].contains(&f.codec.as_str()) {
                return Err(format!("{}: the codec is jpegxs, or none (uncompressed)", f.name));
            }
            if f.essence != Essence::Video {
                f.codec.clear();
            }
            f.bpp = if f.codec.is_empty() {
                0.0
            } else if f.bpp > 0.0 {
                f.bpp.clamp(0.5, 16.0)
            } else {
                0.0
            };
            if f.direction == Direction::Output {
                f.source = None;
                f.source_blue = None;
            } else {
                f.pacing.clear();
                f.nmos_addresses = false;
            }
            // Reçu sans adresse : en attente d'une connexion, donc ni reçu ni vérifié.
            // Son adresse sur le réseau B peut être préparée avant.
            if f.direction == Direction::Input && f.unset() {
                f.enabled = false;
                if f.blue.is_some_and(|b| b.ip().is_unspecified()) {
                    f.blue = None;
                }
                if f.blue.is_some_and(|b| !is_multicast(&b)) {
                    return Err(format!("{}: the blue address must be multicast (224.0.0.0 to 239.255.255.255) with a port", f.name));
                }
                continue;
            }
            if f.direction == Direction::Output {
                // Un flux envoyé choisit ses réseaux : A (rouge, port 1), B (bleu, port 2 : son
                // adresse dans `red`), ou A + B (2022-7, les deux adresses).
                if f.blue.is_some() {
                    f.port = 1;
                } else if !(1..=2).contains(&f.port) {
                    return Err(format!("{}: the media port is 1 or 2", f.name));
                }
            } else if redundant {
                // Un récepteur peut n'écouter que le rouge (branché par NMOS sur un émetteur sans 2022-7).
                f.port = 1;
            } else {
                // Une adresse écoutée, par le port choisi ; celle du réseau B (`blue`) attend le 2022-7.
                if !(1..=2).contains(&f.port) {
                    return Err(format!("{}: the media port is 1 or 2", f.name));
                }
            }
            for (leg, a) in [("red", Some(f.red)), ("blue", f.blue)] {
                let Some(a) = a else { continue };
                if !is_multicast(&a) {
                    return Err(format!("{}: the {leg} address must be multicast (224.0.0.0 to 239.255.255.255) with a port", f.name));
                }
                // Une adresse sert une fois par sens (un flux envoyé peut être reçu en retour). Un
                // récepteur éteint (débranché par NMOS) garde la sienne sans la réserver.
                // Une adresse préparée pour un réseau B absent non plus.
                let held = (f.enabled && (leg == "red" || net_b)) || f.direction == Direction::Output;
                if held && !used.insert((f.direction, a)) {
                    return Err(format!("{a} is used by two flows"));
                }
            }
        }
        for (v, what) in [(self.ptp.log_announce, "announce"), (self.ptp.log_sync, "sync"), (self.ptp.log_delay_req, "delay request")] {
            if !(-7..=4).contains(&v) {
                return Err(format!("the PTP {what} interval is out of range"));
            }
        }
        if self.ptp.minor_version > 1 {
            return Err("the PTP version is 2.0 or 2.1".into());
        }
        if !(2..=10).contains(&self.ptp.announce_timeout) {
            return Err("the PTP announce timeout is 2 to 10 announces".into());
        }
        if self.ptp.domain > 127 {
            return Err("the PTP domain goes from 0 to 127".into());
        }
        if self.ptp.tai_offset > 100 {
            return Err("the TAI offset is in seconds (37 since 2017)".into());
        }
        self.clock.check()?;
        Ok(())
    }
}

/// L'adresse multicast libre suivante après `ip` (dernier octet + 1, puis l'avant-dernier).
pub(super) fn next_free(ip: Ipv4Addr, taken: &HashSet<Ipv4Addr>) -> Ipv4Addr {
    let mut p = ip.octets();
    for _ in 0..4096 {
        p[3] = p[3].wrapping_add(1);
        if p[3] == 0 || p[3] == 255 {
            p[3] = 1;
            p[2] = p[2].wrapping_add(1);
        }
        let a = Ipv4Addr::from(p);
        if !taken.contains(&a) {
            return a;
        }
    }
    ip
}

/// Les endroits où Desktop Video installe sa bibliothèque.
pub(super) const DESKTOP_VIDEO: &[&str] = &[
    "/usr/lib/libDeckLinkAPI.so",
    "/usr/lib64/libDeckLinkAPI.so",
    "/usr/lib/x86_64-linux-gnu/libDeckLinkAPI.so",
    "/usr/lib/aarch64-linux-gnu/libDeckLinkAPI.so",
];

/// Un connecteur en entrée que la carte ne sait plus capter (passée en full duplex : la sortie
/// d'une paire) redevient une sortie ; une sortie qui ne sait plus envoyer, sans rôle. Vrai si
/// quelque chose a changé.
pub(super) fn fit_to_cards(cfg: &mut HardwareConfig, cards: &[decklink::DetectedCard]) -> bool {
    let mut changed = false;
    for c in &mut cfg.cards {
        let Some(d) = cards.iter().find(|d| d.id == c.id) else { continue };
        for (i, k) in c.connectors.iter_mut().enumerate() {
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            if k.function == Function::Input && port == decklink::Port::Out {
                k.function = Function::Output;
                k.auto_since = None;
                changed = true;
            } else if k.function == Function::Output && port == decklink::Port::In {
                k.function = Function::Unused;
                changed = true;
            }
        }
    }
    changed
}
