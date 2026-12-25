//! `/api/hardware` : lire, écrire, allumer et couper.
use super::*;

pub(super) fn snapshot(s: &Shared) -> Value {
    let mut cfg = HardwareConfig::load(&s.data_dir);
    let (cards, version, fake) = decklink::detect();
    fit_to_cards(&mut cfg, &cards);
    let path = DESKTOP_VIDEO.iter().find(|p| Path::new(p).exists());
    let ndi = match ndi::runtime() {
        Ok((path, version)) => json!({"path": path, "version": version}),
        Err(e) => json!({"error": e}),
    };
    json!({
        "config": cfg,
        "revision": revision(&s.data_dir),
        "decklink": {
            "built": strata_decklink::BUILT,
            "driver": path.is_some() || fake,
            "driverPath": path,
            "version": version,
            "fake": fake,
            "cards": cards,
            "diagnosis": decklink::diagnose(),
        },
        "models": decklink::MODELS,
        "nics": media::nics_with_dpdk(&cfg),
        // L'horloge de l'hôte (ptp_kvm, dans une VM) : le PTP peut venir de lui.
        "ptpKvm": ptp_kvm::device(),
        // Les ports média tels que MTL les prend (leur adresse, ou ce qui manque), et pourquoi il
        // ne tourne pas.
        // Le mode sûr de MTL (DPDK) : noté (`safe`), et pris par ce lancement (`safeOpen`).
        "media": {
            "ports": st2110io::port_report(&cfg),
            "problem": s.st2110.problem(),
            "active": s.st2110.active(),
            "safe": mtl_safe::read(&s.data_dir),
            "safeOpen": s.st2110.safe_open(),
        },
        "gpus": gpu::detect(),
        "ndi": ndi,
    })
}

/// Les rôles des cartes réseau (gestion, ports média, PTP, NDI, NMOS) donnés à une interface que le
/// serveur n'a pas (renommée, retirée) : (rôle, interface). `present` : le noyau la voit ;
/// `dpdk` : un port média passé en DPDK, retrouvé par son adresse PCI.
pub fn missing_roles(cfg: &HardwareConfig, present: &dyn Fn(&str) -> bool, dpdk: &dyn Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    let r = &cfg.network;
    let media = |i: &str| r.media_io == MediaIo::Dpdk && (i == r.media1 || i == r.media2);
    [("gestion", &r.management), ("média 1", &r.media1), ("média 2", &r.media2), ("PTP", &r.ptp), ("NDI", &r.ndi), ("NMOS", &cfg.nmos.interface)]
        .into_iter()
        .filter(|(role, i)| !i.trim().is_empty() && !present(i) && !(media(i) && dpdk(i)) && !(*role == "PTP" && i.trim() == ptp_kvm::KVM))
        .map(|(role, i)| (role, i.clone()))
        .collect()
}

/// Les rôles sans carte, dits au journal une fois (à chaque changement).
pub(super) fn tell_missing_roles(cfg: &HardwareConfig) {
    static TOLD: std::sync::Mutex<Vec<(&'static str, String)>> = std::sync::Mutex::new(Vec::new());
    let nics = net::nics();
    let known = media::read_wanted();
    let missing = missing_roles(cfg, &|i| nics.iter().any(|n| n.name == i), &|i| media::pci_of(i, &known).is_some());
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if *told == missing {
        return;
    }
    for (role, iface) in missing.iter().filter(|m| !told.contains(m)) {
        tracing::warn!("réseau : le rôle {role} est donné à {iface}, qui n'existe pas sur ce serveur (carte renommée ?) : choisissez-la dans Système › Réseau");
    }
    *told = missing;
}

/// DPDK : chaque port média a une adresse (une seule : son adresse fixe, Système › Réseau ›
/// Interfaces). Sans adresse fixe, celle que le noyau lui voit encore est gardée dans les réglages
/// (il ne la verra plus) ; aucune : refusé, MTL ne pourrait pas s'ouvrir.
pub(super) fn settle_dpdk_addresses(cfg: &mut HardwareConfig, fixed: &ip::Wanted, kernel: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let r = &mut cfg.network;
    if r.media_io != MediaIo::Dpdk {
        return Ok(());
    }
    for (iface, address) in [(&r.media1, &mut r.media1_address), (&r.media2, &mut r.media2_address)] {
        if iface.is_empty() {
            continue;
        }
        // Son adresse fixe : la seule (celle gardée d'avant n'a plus lieu d'être).
        if st2110io::dpdk_address(iface, "", fixed, None).is_some() {
            address.clear();
            continue;
        }
        if !address.trim().is_empty() && st2110io::media_cidr(address).is_none() {
            return Err(format!("{iface}: not an address with its prefix: {address} (10.0.0.2/24)"));
        }
        match st2110io::dpdk_address(iface, address, fixed, kernel(iface).as_deref()) {
            None => return Err(st2110io::no_address(iface)),
            Some(a) if address.trim().is_empty() => *address = a,
            Some(_) => {}
        }
    }
    Ok(())
}

pub(super) async fn read(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || snapshot(&s2)).await?))
}

#[derive(Deserialize)]
pub(super) struct WriteQuery {
    /// La révision lue par la page ; absente : écrase sans vérifier.
    pub(super) rev: Option<String>,
}

/// Le rôle des connecteurs est tenu par le Core (`auto_roles`) : ce que la page envoie est
/// ignoré, il reste tel qu'enregistré.
pub(super) fn keep_roles(cfg: &mut HardwareConfig, before: &HardwareConfig) {
    for c in cfg.cards.iter_mut() {
        let Some(was) = before.cards.iter().find(|b| b.id == c.id) else { continue };
        for (i, k) in c.connectors.iter_mut().enumerate() {
            if let Some(o) = was.connectors.get(i) {
                k.function = o.function;
                k.auto_since = o.auto_since;
            }
        }
    }
}

/// Qui a connecté chaque flux reçu en dernier : le compte qui en change les adresses ici ; sinon
/// ce qui était noté (NMOS, ou un réglage d'avant). Ce que la page envoie n'est pas cru.
pub(super) fn note_who_set(cfg: &mut HardwareConfig, before: &HardwareConfig, user: &str) {
    // Une adresse préparée pour un réseau B absent ne branche rien.
    let net_b = cfg.network.receives_b();
    for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Input) {
        let old = before.flows.iter().find(|o| o.id == f.id && o.direction == Direction::Input);
        let same = old.is_some_and(|o| (o.red, o.source) == (f.red, f.source) && (!net_b || (o.blue, o.source_blue) == (f.blue, f.source_blue)));
        match old {
            // Mêmes adresses : connecté ou non comme avant (NMOS a pu le débrancher).
            Some(o) if same => {
                f.set_by = o.set_by.clone();
                f.set_at = o.set_at;
                f.enabled = o.enabled;
                f.off = o.off;
            }
            _ if f.unset() => {
                f.set_by.clear();
                f.set_at = 0;
                f.sender.clear();
            }
            // Adresses données ici : branché à la main, donc reçu (sauf coupé).
            _ => {
                f.off = old.is_some_and(|o| o.off);
                f.enabled = !f.off;
                f.set_by = user.to_string();
                f.set_at = crate::logs::now_ms();
                // Adresses changées à la main (pas d'un SDP importé) : l'émetteur n'est plus connu.
                if old.is_some_and(|o| o.sender == f.sender) {
                    f.sender.clear();
                }
            }
        }
    }
}

/// Ce qui alimente une destination (son plugin, sa source) ne change que par
/// `/api/destinations/feed` ou son plugin, et une sortie SDI ne se coupe que par son interrupteur :
/// gardés tels qu'enregistrés. Une sortie réservée garde aussi son état (le plugin la lance et
/// l'arrête). Une nouvelle destination n'envoie rien.
pub(super) fn keep_feeds(cfg: &mut HardwareConfig, before: &HardwareConfig) {
    for o in &mut cfg.ndi_outputs {
        o.app = None;
        match before.ndi_outputs.iter().find(|b| b.id == o.id) {
            Some(was) => {
                o.plugin = was.plugin.clone();
                o.source = was.source.clone();
                o.key = was.key.clone();
                if !was.plugin.is_empty() {
                    o.enabled = was.enabled;
                }
            }
            None => {
                o.plugin.clear();
                o.source.clear();
                o.key.clear();
            }
        }
    }
    for c in &mut cfg.cards {
        let old = before.cards.iter().find(|b| b.id == c.id);
        for (i, k) in c.connectors.iter_mut().enumerate() {
            match old.and_then(|b| b.connectors.get(i)).filter(|b| b.function == Function::Output && k.function == Function::Output) {
                Some(was) => {
                    k.plugin = was.plugin.clone();
                    k.source = was.source.clone();
                    k.key = was.key.clone();
                    k.off = was.off;
                }
                None => {
                    k.plugin.clear();
                    k.source.clear();
                    k.key.clear();
                    k.off = false;
                }
            }
        }
    }
    for f in cfg.flows.iter_mut().filter(|f| f.direction == Direction::Output) {
        let was = before.flows.iter().find(|b| b.direction == Direction::Output && b.group_key() == f.group_key());
        f.plugin = was.map(|b| b.plugin.clone()).unwrap_or_default();
        f.feed = was.map(|b| b.feed.clone()).unwrap_or_default();
    }
}

pub(super) async fn write(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    axum::extract::Query(q): axum::extract::Query<WriteQuery>,
    Json(mut cfg): Json<HardwareConfig>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let who = me.username.clone();
    let saved = blocking(move || {
        let (cards, _, _) = decklink::detect();
        cfg.check(&cards).map_err(bad)?;
        settle_dpdk_addresses(&mut cfg, &ip::read_wanted(), &|iface| net::nics().into_iter().find(|n| n.name == iface).and_then(|n| n.ipv4.first().cloned()))
            .map_err(bad)?;
        let before = {
            let _w = write_lock();
            if q.rev.as_deref().is_some_and(|r| r != revision(&s2.data_dir)) {
                return Err((StatusCode::CONFLICT, "the hardware settings changed meanwhile (NMOS or another administrator)".to_string()));
            }
            let before = HardwareConfig::load(&s2.data_dir);
            note_who_set(&mut cfg, &before, &who);
            keep_roles(&mut cfg, &before);
            keep_feeds(&mut cfg, &before);
            // La convention multicast ne change que par sa route (`convention_put`).
            cfg.convention = before.convention.clone();
            // Qui ne connaît pas les entrées NDI choisies ne les efface pas.
            cfg.ndi_inputs = cfg.ndi_inputs.take().or_else(|| before.ndi_inputs.clone()).or(Some(Vec::new()));
            convention::fill_numbers(&mut cfg);
            // La répartition appliquée (Réglages › Tests) : pas au-delà de la réserve d'un élément.
            crate::loadtest::plan::check_core(&s2, Some(&cfg), None, &[])?;
            strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false)
                .map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
            before
        };
        reconcile_inputs(&s2);
        let ndi_changed = ndi::write_settings(&s2.data_dir, &cfg.ndi, &cfg.network.ndi);
        // L'heure : remise en place quand ce qui la règle change.
        let files = clock::files(&cfg);
        let applied = (files != clock::files(&before)).then(|| clock::apply(&s2.data_dir, &files, false));
        Ok::<_, (StatusCode, String)>((snapshot(&s2), ndi_changed, applied))
    })
    .await??;
    crate::nmos::apply(&s).await;
    tracing::info!("réglages du matériel changés par {}", me.username);
    let (mut v, ndi_changed, applied) = saved;
    // NDI se lit au lancement : les applis en marche qui lisent les sources le reprendront en
    // redémarrant (le bandeau le dit jusque-là).
    if ndi_changed {
        let running = s.supervisor.running();
        s.revs.need_app_restart(s.apps.list().into_iter().filter(|a| a.manifest.scopes.sources && running.contains(&a.manifest.id)).map(|a| a.manifest.id));
    }
    v["ndiChanged"] = json!(ndi_changed);
    v["clockApplied"] = json!(applied);
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SwitchBody {
    /// `flow` (un flux ST 2110 et ses essences : `id` est son groupe), `ndi` (une destination NDI),
    /// `sdi` (une sortie SDI : `<carte>/<n>`), `sap` (l'annonce AES67), `nmos`.
    pub(super) kind: String,
    #[serde(default)]
    pub(super) id: String,
    pub(super) on: bool,
}

/// Un interrupteur du matériel, appliqué aussitôt (sans passer par l'enregistrement de la page) :
/// seul ce réglage change dans `hardware.json`, le reste reste tel quel.
pub(super) async fn switch(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<SwitchBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let (kind, id, on) = (b.kind.clone(), b.id.clone(), b.on);
    blocking(move || {
        let _w = write_lock();
        let mut cfg = HardwareConfig::load(&s2.data_dir);
        match kind.as_str() {
            "flow" => {
                if !cfg.switch_flow(&id, on) {
                    return Err((StatusCode::NOT_FOUND, "no such flow".to_string()));
                }
            }
            // Même réservée à un plugin (et qu'il s'en sert) : une coupure doit toujours passer.
            "ndi" => {
                let o = cfg.ndi_outputs.iter_mut().find(|o| o.id == id).ok_or_else(|| (StatusCode::NOT_FOUND, "no such NDI destination".to_string()))?;
                o.enabled = on;
            }
            // Une sortie SDI (`<carte>/<n>`) : coupée, rien n'est envoyé.
            "sdi" => {
                let (card, n) = id.rsplit_once('/').ok_or_else(|| bad("no such SDI output"))?;
                let n: usize = n.parse().map_err(|_| bad("no such SDI output"))?;
                let k = cfg
                    .cards
                    .iter_mut()
                    .find(|c| c.id == card)
                    .and_then(|c| c.connectors.get_mut(n.saturating_sub(1)))
                    .filter(|k| k.function == Function::Output)
                    .ok_or_else(|| (StatusCode::NOT_FOUND, "no such SDI output".to_string()))?;
                k.off = !on;
            }
            "nmos" => cfg.nmos.enabled = on,
            _ => return Err(bad("unknown switch")),
        }
        if on {
            crate::loadtest::plan::check_core(&s2, Some(&cfg), None, &[])?;
        }
        strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false).map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
        Ok(())
    })
    .await??;
    let s2 = s.clone();
    blocking(move || {
        reconcile_inputs(&s2);
        sap::apply(&s2);
    })
    .await?;
    crate::nmos::apply(&s).await;
    tracing::info!("matériel {} {} {} par {}", b.kind, b.id, if b.on { "allumé" } else { "coupé" }, me.username);
    Ok(Json(json!({ "on": b.on })))
}
