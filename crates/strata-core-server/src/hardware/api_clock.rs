//! L'horloge : PTP, fluidité.
use super::*;

/// L'horloge : l'état de NTP et de PTP (lu avec leurs outils, quelques secondes au plus), le
/// timecode maison, le bilan, les fichiers que le Core écrit pour le système.
pub(super) async fn clock(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        s2.clock.set_domain(cfg.ptp.domain);
        let st = s2.clock.read();
        let tz = s2.config.load().timezone.clone();
        let (cards, _, _) = decklink::detect();
        let checks = clock::checks(&cfg, &st, &cards, &s2.captures.list(), &s2.playouts.list(), &tz);
        let mut v = serde_json::to_value(&st).unwrap_or_default();
        v["house"] = clock::house_now(&cfg, &tz);
        v["timezone"] = json!(tz);
        v["checks"] = json!(checks);
        v["files"] = json!(clock::files(&cfg));
        v["linuxptp"] = json!(clock::linuxptp_version());
        v
    })
    .await?;
    Ok(Json(v))
}

/// La fluidité : les mesures de chaque fil média en marche (images répétées, sautées, perdues, par
/// cause ; gigue d'ordonnancement ; file et horloge des cartes), le témoin de la machine, et ce
/// qui tient l'heure du serveur. Sur un site où la REF des cartes et le PTP viennent du même
/// générateur, tout doit rester à zéro : `referenceLocked` vrai et `driftPpm` nul sur chaque
/// sortie SDI, `clock.source` « PTP » verrouillé.
pub(super) async fn fluidity_state(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        s2.clock.set_domain(cfg.ptp.domain);
        let st = s2.clock.read();
        let mxl = mxl_of(&s2);
        json!({
            "points": fluidity::rows(&s2),
            "machine": fluidity::machine(),
            // Ce qui tient l'heure du serveur (celle des index MXL) : lu par la page Horloge.
            "clock": {
                "wanted": cfg.clock.source,
                "source": st.ntp.source,
                "synced": st.ntp.synced,
                "offsetMs": st.ntp.offset_ms,
                "ptpLocked": st.ptp.locked,
                "ptpSetsClock": st.ptp.sets_clock,
                "ptpOffsetNs": st.ptp.offset_ns,
                "grandmaster": st.ptp.grandmaster,
            },
            "mxl": mxl.as_ref().map(|m| json!({ "historyMs": m.history_ns() / 1_000_000, "wantedMs": strata_mxl::HISTORY_MS })),
            "thresholds": { "slipsPerTenMinutes": fluidity::SLIPS_ALERT, "driftPpm": fluidity::DRIFT_ALERT_PPM },
        })
    })
    .await?;
    Ok(Json(v))
}

/// Les dernières secondes du PTP (décalage, délai, état), pour le graphique de la page.
pub(super) async fn ptp_history(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(json!({ "samples": s.clock.history() })))
}

/// Les horloges PTP du réseau, écoutées quelques secondes sur la carte du PTP (sinon toutes).
pub(super) async fn ptp_scan(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let cfg = HardwareConfig::load(&s.data_dir);
    let ip = Some(cfg.network.ptp.trim()).filter(|i| !i.is_empty()).and_then(net::interface_ip);
    let scan = blocking(move || ptpscan::scan(ip, 5)).await?;
    Ok(Json(json!(scan)))
}

/// Lit le PTP une fois par seconde tant qu'il est réglé (le graphique de la page Synchro).
pub fn start_ptp_sampler(s: &Shared) {
    let s = s.clone();
    let _ = std::thread::Builder::new().name("ptp-sampler".into()).spawn(move || {
        if let Some(steps) = clock::catch_up(&s.data_dir, &HardwareConfig::load(&s.data_dir)) {
            tracing::info!("réglages de l'horloge mis à jour au démarrage : {steps:?}");
        }
        // La dernière fois que chrony a été relancé pour faire sauter l'heure sur le PTP.
        let mut stepped: Option<std::time::Instant> = None;
        let mut tick = 0u32;
        let (mut healed, mut failed) = (None::<std::time::Instant>, None);
        loop {
            let cfg = HardwareConfig::load(&s.data_dir);
            if healed.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(30)) {
                healed = Some(std::time::Instant::now());
                heal_media_gateways(&cfg, &mut failed);
            }
            mtl_ptp::configure(&cfg);
            ptp_kvm::configure(&cfg);
            // PTP source de l'heure, ou seulement mesuré contre elle : dès qu'une carte a le rôle PTP.
            if !cfg.network.ptp.trim().is_empty() {
                s.clock.sample(cfg.ptp.domain);
                // Toutes les 5 s, l'heure sur le PTP : loin de lui (plus d'une seconde), chrony la
                // ferait glisser de longues secondes (le 2110 coupe toutes les 12 s environ) ;
                // relancé, il la fait sauter. Pas plus d'une fois toutes les deux minutes.
                tick = tick.wrapping_add(1);
                if cfg.clock.source == clock::TimeSource::Ptp
                    && tick.is_multiple_of(5)
                    && stepped.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(120))
                {
                    if let Some(gap) = clock::far_from_ptp(&s.clock.read()) {
                        stepped = Some(std::time::Instant::now());
                        match clock::step_to_ptp() {
                            None => tracing::warn!("horloge du système à {:.0} ms du PTP : chrony relancé pour la recaler d'un coup", gap),
                            Some(e) => tracing::warn!("horloge du système à {:.0} ms du PTP, chrony non relancé : {e}", gap),
                        }
                    }
                }
            } else {
                s.clock.forget_history();
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

/// Remet en place les fichiers de l'heure et relance chrony (et ptp4l).
pub(super) async fn clock_apply(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let steps = blocking(move || clock::apply(&s2.data_dir, &clock::files(&HardwareConfig::load(&s2.data_dir)), true)).await?;
    tracing::info!("réglages de l'horloge appliqués par {}", me.username);
    Ok(Json(json!({ "steps": steps })))
}
