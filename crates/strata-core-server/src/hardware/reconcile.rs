//! Les réglages mis en route : captures, sorties, flux ; et le rôle de chaque connecteur SDI d'après ce qui arrive.
use super::*;

/// La sortie `i` de la carte envoie : alimentée (un plugin à qui elle est réservée, une source),
/// ou une appli écrit son flux (`writing`), ou elle porte la key de celle d'avant ; et pas coupée.
/// Un connecteur qui envoie ne peut pas voir de signal : il reste une sortie.
pub fn sending(c: &Card, i: usize, writing: &dyn Fn(&str) -> bool) -> bool {
    let Some(k) = c.connectors.get(i).filter(|k| k.function == Function::Output && !k.off) else { return false };
    let keyed = i > 0 && c.connectors.get(i - 1).is_some_and(|p| p.function == Function::Output && !p.off && !p.key.is_empty());
    keyed || !k.plugin.is_empty() || !k.source.trim().is_empty() || writing(&format!("sdi-out/{}/{}", c.id, i + 1))
}

/// Le connecteur `i` est libre et écoute : une sortie qui n'envoie rien (pas coupée), ou un
/// connecteur sans rôle.
pub fn listening(c: &Card, i: usize, writing: &dyn Fn(&str) -> bool) -> bool {
    c.connectors.get(i).is_some_and(|k| match k.function {
        Function::Unused => true,
        Function::Output => !k.off && !sending(c, i, writing),
        Function::Input => false,
    })
}

/// Sans signal depuis ce temps (et sans plugin qui la lit), une entrée redevient une sortie : une
/// coupure brève ne la fait pas basculer.
pub(super) const QUIET_MS: i64 = 10_000;

/// Ce qu'on sait d'un connecteur pour son rôle : un signal (None : on ne sait pas), des images
/// reçues, un plugin qui le lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub signal: Option<bool>,
    pub pictures: bool,
    pub read: bool,
}

/// Le rôle de chaque connecteur, tenu par le Core :
/// - un connecteur qui reçoit un signal (des images) devient une entrée ;
/// - une entrée sans signal depuis `QUIET_MS`, que plus aucun plugin ne lit, redevient une sortie
///   (disponible pour une destination) ; on ne sait pas (pas de capture, le pilote ne dit rien) :
///   elle reste ;
/// - une sortie qui envoie reste une sortie (elle ne peut pas voir de signal) ;
/// - ce que la carte ne sait pas faire (la sortie d'une paire, un connecteur sans entrée ou sans
///   sortie) est respecté ;
/// - une carte vue pour la première fois est ajoutée (sur une carte simulée, la première moitié
///   de ses connecteurs en entrées : leur mire).
///
/// `quiet` : depuis quand chaque entrée est sans signal (ms). Rend les entrées apparues (leur clé
/// `sdi/<carte>/<n>`) et si quelque chose a changé.
pub fn auto_roles(
    cfg: &mut HardwareConfig,
    detected: &[decklink::DetectedCard],
    simulated: bool,
    heard: &dyn Fn(&str, u32) -> Heard,
    writing: &dyn Fn(&str) -> bool,
    quiet: &mut HashMap<String, i64>,
    now: i64,
) -> (Vec<String>, bool) {
    let mut changed = false;
    let mut appeared = Vec::new();
    for d in detected {
        if !cfg.cards.iter().any(|c| c.id == d.id) {
            let connectors = (0..d.connectors as usize)
                .map(|i| {
                    let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
                    let can_in = port != decklink::Port::Out && !d.paired.get(i).copied().unwrap_or(false);
                    let function = if simulated && can_in && i < d.connectors as usize / 2 {
                        Function::Input
                    } else if port == decklink::Port::In {
                        Function::Unused
                    } else {
                        Function::Output
                    };
                    Connector { function, ..Default::default() }
                })
                .collect();
            cfg.cards.push(Card { id: d.id.clone(), model_name: d.model_name.clone(), connectors, ..Default::default() });
            changed = true;
        }
    }
    for ci in 0..cfg.cards.len() {
        let Some(d) = detected.iter().find(|d| d.id == cfg.cards[ci].id) else { continue };
        for i in 0..cfg.cards[ci].connectors.len() {
            let c = &cfg.cards[ci];
            let n = i as u32 + 1;
            let key = format!("sdi/{}/{n}", c.id);
            let port = d.ports.get(i).copied().unwrap_or(decklink::Port::Both);
            let can_in = port != decklink::Port::Out && !d.paired.get(i).copied().unwrap_or(false);
            let can_out = port != decklink::Port::In;
            let free_fn = if can_out { Function::Output } else { Function::Unused };
            let h = heard(&c.id, n);
            let busy = sending(c, i, writing);
            let listens = listening(c, i, writing);
            let (name, k) = (c.name.clone(), &mut cfg.cards[ci].connectors[i]);
            match k.function {
                Function::Input if !can_in => {
                    k.function = free_fn;
                    k.auto_since = None;
                    quiet.remove(&key);
                    changed = true;
                }
                Function::Input if h.signal == Some(false) && !h.read => {
                    let since = *quiet.entry(key.clone()).or_insert(now);
                    if now - since >= QUIET_MS {
                        k.function = free_fn;
                        k.auto_since = None;
                        quiet.remove(&key);
                        changed = true;
                        tracing::info!("{name} · SDI {n} : plus de signal, devient une sortie");
                    }
                }
                Function::Input => {
                    quiet.remove(&key);
                }
                _ => {
                    quiet.remove(&key);
                    if !busy && listens && can_in && h.signal == Some(true) && h.pictures {
                        k.function = Function::Input;
                        k.auto_since = Some(now);
                        k.plugin.clear();
                        k.source.clear();
                        k.key.clear();
                        appeared.push(key);
                        changed = true;
                        tracing::info!("{name} · SDI {n} : un signal arrive, devient une entrée");
                    } else if k.function != free_fn && !busy {
                        k.function = free_fn;
                        changed = true;
                    }
                }
            }
        }
    }
    (appeared, changed)
}

/// Tient les captures en accord avec les réglages et les cartes présentes (bloquant).
/// Une réconciliation à la fois (le gardien, un enregistrement, NMOS, le mode d'une carte).
pub(super) static RECONCILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Avant d'arrêter les entrées et sorties : une réconciliation en cours finit, aucune ne suit.
pub fn stop_reconciling(s: &crate::state::AppState) {
    s.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    drop(RECONCILE.lock().unwrap_or_else(|e| e.into_inner()));
}

pub fn reconcile_inputs(s: &crate::state::AppState) {
    let _one = RECONCILE.lock().unwrap_or_else(|e| e.into_inner());
    if s.stopping.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let mut cfg = HardwareConfig::load(&s.data_dir);
    // Les flux ST 2110 envoyés prennent le format de leur source (voir `follow_sources`).
    if let Some(mxl) = mxl_of(s) {
        let video = |name: &str| {
            let id = crate::sources::flow_of(name);
            mxl.is_active(id).then(|| mxl.video_of(id)).flatten()
        };
        if !follow_sources(&mut cfg, video).is_empty() {
            // Sur les réglages relus sous le verrou : un enregistrement fait entre-temps n'est pas perdu.
            let _w = write_lock();
            cfg = HardwareConfig::load(&s.data_dir);
            let followed = follow_sources(&mut cfg, video);
            match strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &cfg, false) {
                Ok(()) => {
                    s.revs.bump("hardware");
                    for (flow, before, now) in &followed {
                        tracing::info!(
                            "ST 2110 {flow} : sa source est en {now}, le flux la suit (avant {})",
                            if before.is_empty() { "the default format" } else { before }
                        );
                    }
                }
                // Pas enregistré : les réglages d'avant restent (le flux envoie du noir, et le dit).
                Err(e) => {
                    tracing::warn!("ST 2110 : impossible d'enregistrer le format des flux qui suivent leur source : {e}");
                    cfg = HardwareConfig::load(&s.data_dir);
                }
            }
        }
    }
    let (detected, _, simulated) = decklink::detect();
    let tz = s.config.load().timezone.clone();
    // Les connecteurs libres écoutent (avec MXL : le Core tient les entrées et les sorties).
    let mxl = mxl_of(s);
    let writing = |name: &str| mxl.as_ref().is_some_and(|m| m.is_active(crate::sources::flow_of(name)));
    // Le rôle de chaque connecteur, d'après ce qu'il reçoit et ce qu'il envoie.
    cfg = keep_roles_now(s, &detected, simulated, &writing).unwrap_or(cfg);
    // Une entrée rendue inactive (Sources) n'est pas captée ; un connecteur libre écoute toujours.
    let off = crate::sources::inactive_sdi(&s.data_dir);
    let is_input = |card: &str, n: u32| {
        cfg.cards.iter().find(|c| c.id == card).and_then(|c| c.connectors.get(n as usize - 1)).is_some_and(|k| k.function == Function::Input)
    };
    let listen: Option<&dyn Fn(&str) -> bool> = if mxl.is_some() { Some(&writing) } else { None };
    s.captures.reconcile(
        capture::wanted(&cfg, &detected, simulated, &tz, listen)
            .into_iter()
            .filter(|w| !(is_input(&w.card, w.connector) && off.contains(&format!("sdi/{}/{}", w.card, w.connector))))
            .collect(),
    );
    s.playouts.reconcile(playout::wanted(&cfg, &detected, simulated, &writing));
    // La règle d'activation (`flows::rule`) : chaque flux suit son interrupteur.
    tell_missing_roles(&cfg);
    crate::flows::effective_hw(&mut cfg);
    let mtl = match s.mtl.get() {
        Some(Ok(_)) => Ok(()),
        Some(Err(e)) => Err(e.clone()),
        None => Err("not loaded yet".to_string()),
    };
    // ST 2110 coupé (Réglages › Fonctions) : MTL fermé, aucun flux. JPEG XS coupé : ses flux
    // arrêtés.
    let (st2110, jpegxs) = (s.features.on(crate::features::ST2110), s.features.on(crate::features::JPEGXS));
    // IPMX : les émetteurs sans cadencement réglé passent en W (VSF TR-10-1).
    let ipmx = s.features.on(crate::features::IPMX);
    let st2110_cfg = if st2110 && (jpegxs || cfg.flows.iter().all(|f| f.jpegxs().is_none())) && !ipmx {
        std::borrow::Cow::Borrowed(&cfg)
    } else {
        let mut c = cfg.clone();
        if !st2110 {
            c.network.media_io = MediaIo::Off;
        }
        if !jpegxs {
            for f in c.flows.iter_mut().filter(|f| f.jpegxs().is_some()) {
                f.enabled = false;
            }
        }
        if ipmx {
            for f in c.flows.iter_mut().filter(|f| f.direction == Direction::Output && f.pacing.is_empty()) {
                f.pacing = "W".into();
            }
        }
        std::borrow::Cow::Owned(c)
    };
    let refclk = ipmx.then(|| crate::nmos::refclk(s, &cfg, &cfg.network.media1));
    // MTL n'a pas démarré en DPDK au lancement : le Core redémarre en mode sûr.
    if s.st2110.apply(&st2110_cfg, mtl, mxl_of(s), refclk, &s.data_dir, s.started_at.elapsed()) {
        s.ask_restart();
    }
    // NDI coupé (Réglages › Fonctions) : aucune destination.
    let ndi_wanted = if s.features.on(crate::features::NDI) { ndi_out::wanted(&cfg) } else { Vec::new() };
    s.ndi_outputs.reconcile(ndi_wanted, mxl_of(s));
    crate::patterns::reconcile(s);
    crate::streams::reconcile(s);
}

/// Met les entrées et les flux en accord avec les réglages, sans attendre : pour qui répond avant
/// (une route NMOS). Les demandes faites pendant qu'une attend encore n'en font qu'une, qui lit les
/// réglages en partant (donc les dernières).
pub fn reconcile_soon(s: &crate::state::Shared) {
    static PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if PENDING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let s = s.clone();
    let spawned = std::thread::Builder::new().name("reconcile".into()).spawn(move || {
        PENDING.store(false, std::sync::atomic::Ordering::SeqCst);
        reconcile_inputs(&s);
    });
    if spawned.is_err() {
        PENDING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Depuis quand chaque entrée est sans signal (ms), d'un tour du gardien à l'autre.
pub(super) static QUIET: std::sync::Mutex<Option<HashMap<String, i64>>> = std::sync::Mutex::new(None);

/// Met le rôle des connecteurs à jour (`auto_roles`) d'après les captures et l'état des cartes ;
/// enregistré s'il change. Une entrée apparue est active : un « coupée » d'avant est oublié.
/// Rend les réglages relus (None : rien n'a changé).
pub(super) fn keep_roles_now(
    s: &crate::state::AppState,
    detected: &[decklink::DetectedCard],
    simulated: bool,
    writing: &dyn Fn(&str) -> bool,
) -> Option<HardwareConfig> {
    let listened = s.captures.list();
    // Ses lecteurs : par la mémoire partagée, et par MXL (les plugins).
    let readers = crate::sources::quota::readers();
    let heard = |card: &str, n: u32| match listened.iter().find(|x| x.card == card && x.connector == n && !x.simulated && x.state != capture::CaptureState::Off)
    {
        Some(x) => Heard {
            signal: x.signal,
            pictures: x.signal == Some(true) && x.frames > 0,
            read: !x.readers.is_empty() || readers.contains_key(&format!("sdi/{card}/{n}")),
        },
        // Pas captée : ce que dit l'état de la carte.
        None => {
            let signal = detected.iter().find(|d| d.id == card).and_then(|d| d.signals.get(n as usize - 1).copied().flatten());
            Heard { signal, pictures: signal == Some(true), read: false }
        }
    };
    let _w = write_lock();
    let mut cfg = HardwareConfig::load(&s.data_dir);
    let mut quiet = QUIET.lock().unwrap_or_else(|e| e.into_inner());
    let (appeared, changed) = auto_roles(&mut cfg, detected, simulated, &heard, writing, quiet.get_or_insert_with(HashMap::new), crate::logs::now_ms());
    drop(quiet);
    if !changed {
        return None;
    }
    if let Err(e) = strata_core::files::write_json(&HardwareConfig::path(&s.data_dir), &cfg, false) {
        tracing::warn!("hardware.json : {e}");
        return None;
    }
    for key in &appeared {
        if let Err(e) = crate::sources::meta::update(&s.data_dir, key, |m| {
            if m.enabled == Some(false) {
                m.enabled = None;
            }
        }) {
            tracing::warn!("{key} : {e}");
        }
    }
    s.revs.bump("hardware");
    if !appeared.is_empty() {
        s.revs.bump("sources");
    }
    Some(cfg)
}
