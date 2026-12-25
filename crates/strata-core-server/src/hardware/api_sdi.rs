//! Les cartes SDI : entrées, sorties, profils, référence.
use super::*;

/// Les entrées captées : signal, format, images par seconde, applis qui les lisent.
pub(super) async fn inputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    // Les connecteurs libres à l'écoute ne sont pas des entrées.
    let cfg = HardwareConfig::load(&s.data_dir);
    let is_input = |card: &str, n: u32| {
        cfg.cards.iter().find(|c| c.id == card).and_then(|c| c.connectors.get(n as usize - 1)).is_some_and(|k| k.function == Function::Input)
    };
    // Une carte qui n'est plus vue : ses entrées sont cachées (gardées dans les réglages).
    let seen = seen_cards();
    let mut list: Vec<_> = s.captures.list().into_iter().filter(|i| seen.contains(&i.card) && (i.simulated || is_input(&i.card, i.connector))).collect();
    // Les entrées coupées (Sources) : montrées, pour les rallumer.
    let off = crate::sources::inactive_sdi(&s.data_dir);
    for c in cfg.cards.iter().filter(|c| seen.contains(&c.id)) {
        for (i, k) in c.connectors.iter().enumerate() {
            let n = i as u32 + 1;
            if k.function == Function::Input && off.contains(&format!("sdi/{}/{n}", c.id)) && !list.iter().any(|x| x.card == c.id && x.connector == n) {
                list.push(capture::Status { card: c.id.clone(), connector: n, state: capture::CaptureState::Off, ..Default::default() });
            }
        }
    }
    list.sort_by(|a, b| (&a.card, a.connector).cmp(&(&b.card, b.connector)));
    for r in list.iter_mut().flat_map(|i| i.readers.iter_mut()) {
        r.name = s.apps.get(&r.app).map(|a| a.manifest.name);
    }
    Ok(Json(json!({ "inputs": list })))
}

/// Ce qu'une appli écrit dans un flux MXL de sortie : actif ou non, son format.
pub(super) fn published_mxl(mxl: &strata_mxl::Mxl, id: strata_mxl::Uuid) -> Value {
    if !mxl.is_active(id) {
        return json!({"sending": false, "mxlFlow": id.to_string()});
    }
    // La description du flux suffit (pas de lecteur ouvert à chaque requête).
    let format = mxl.video_of(id).map(|v| {
        let rate = v.rate.0 as f64 / v.rate.1.max(1) as f64 * if v.interlaced { 2.0 } else { 1.0 };
        let rate = (rate * 100.0).round() / 100.0;
        format!("{}{}{}", v.height, if v.interlaced { 'i' } else { 'p' }, if rate.fract() == 0.0 { format!("{rate:.0}") } else { format!("{rate}") })
    });
    json!({"sending": true, "mxlFlow": id.to_string(), "format": format, "appName": mxl.flow_label(id)})
}

/// L'image la plus récente d'une entrée, en petit (JPEG), une par seconde pour tous.
pub(super) async fn preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((card, n)): UrlPath<(String, u32)>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    let key = format!("in/{card}/{n}");
    preview::answer(q.on(), move || {
        let feed = match (s.captures.mxl_flow_of(&card, n).and_then(|f| f.parse().ok()), mxl_of(&s)) {
            (Some(id), Some(mxl)) => Some(preview::Feed::Mxl { mxl, id, reader: None, last: None }),
            _ => s.captures.share_of(&card, n).map(preview::Feed::share),
        };
        let feed = feed.ok_or("this input is not captured")?;
        s.previews.jpeg(&key, || feed)
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct ProfileBody {
    pub(super) card: String,
    pub(super) profile: String,
}

/// Change le mode des connecteurs d'une carte (half duplex : chacun à part ; full duplex : par
/// paires, une entrée et sa sortie). Les captures de la carte s'arrêtent le temps du changement.
pub(super) async fn decklink_profile(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<ProfileBody>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let what = format!("{} passée en {}", b.card, b.profile);
    let v = blocking(move || {
        let (cards, _, simulated) = decklink::detect();
        let card = cards.iter().find(|c| c.id == b.card).ok_or("no such card")?;
        // Le gardien ne rouvre rien pendant le changement de mode.
        let one = RECONCILE.lock().unwrap_or_else(|e| e.into_inner());
        s2.captures.stop_all();
        s2.playouts.stop_all();
        let r = decklink::set_card_profile(card, &b.profile, simulated);
        drop(one);
        let (cards, _, _) = decklink::detect();
        {
            let _w = write_lock();
            let mut cfg = HardwareConfig::load(&s2.data_dir);
            if fit_to_cards(&mut cfg, &cards) {
                strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false)
                    .map_err(|e| format!("cannot save the hardware settings: {e}"))?;
            }
        }
        reconcile_inputs(&s2);
        r?;
        Ok::<_, String>(snapshot(&s2))
    })
    .await?
    .map_err(bad)?;
    tracing::info!("carte DeckLink {what} par {}", me.username);
    Ok(Json(v))
}

/// Ce qu'une appli publie dans un partage de sortie : qui, quel format, quel timecode.
pub(super) fn published(path: &Path, s: &crate::state::AppState) -> Value {
    let Ok(r) = strata_share::Reader::observe(path) else {
        return json!({"sending": false, "share": path});
    };
    if r.gone() {
        return json!({"sending": false, "share": path});
    }
    let pid = r.writer_pid();
    // L'appli : STRATA_APP_ID dans l'environnement du processus (lancé par le Core).
    let app = std::fs::read(format!("/proc/{pid}/environ"))
        .ok()
        .and_then(|env| env.split(|&b| b == 0).find_map(|kv| kv.strip_prefix(b"STRATA_APP_ID=").map(|v| String::from_utf8_lossy(v).into_owned())));
    let name = app.as_deref().and_then(|a| s.apps.get(a)).map(|a| a.manifest.name);
    let f = r.info();
    json!({
        "sending": true,
        "share": path,
        "app": app,
        "appName": name,
        "format": f.map(|f| capture::format_name(&f.info)),
        "timecode": f.and_then(|f| f.info.timecode).map(|t| capture::tc_text(&t)),
    })
}

/// La référence d'une carte : présente, son format, calée depuis quand, ses pertes de calage
/// sur 24 h, et la gigue mesurée de ses sorties (µs, une valeur par seconde).
pub(super) async fn card_reference(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(card): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let (cards, _, simulated) = decklink::detect();
        let d = cards.iter().find(|c| c.id == card).ok_or((StatusCode::NOT_FOUND, "no such card".to_string()))?;
        let genlock = HardwareConfig::load(&s2.data_dir).cards.iter().find(|c| c.id == card).is_some_and(|c| c.genlock);
        let (since, losses) = decklink::reference_history(&card);
        Ok::<_, (StatusCode, String)>(json!({
            "hasReference": d.has_reference,
            "locked": d.reference_locked,
            "kind": d.reference_kind,
            "format": d.reference_format,
            "since": since,
            "losses": losses,
            "genlock": genlock,
            "simulated": simulated,
        }))
    })
    .await??;
    Ok(Json(v))
}

/// Les sorties SDI réglées sur les cartes présentes, et ce que les applis y envoient.
/// Les connecteurs SDI qui envoient vraiment quelque chose (une sortie libre ne compte pas).
pub fn sdi_sending(s: &crate::state::AppState, cfg: &HardwareConfig) -> u32 {
    let mxl = mxl_of(s);
    let mut n = 0;
    for c in &cfg.cards {
        for (i, k) in c.connectors.iter().enumerate().filter(|(_, k)| k.function == Function::Output) {
            let v = match &mxl {
                Some(m) => published_mxl(m, crate::sources::flow_of(&k.out_flow(&c.id, i + 1))),
                None => published(&strata_share::sdi_out_path(&c.id, i as u32 + 1), s),
            };
            if v["sending"] == json!(true) {
                n += 1;
            }
        }
    }
    n
}

pub(super) async fn outputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        let (detected, _, _) = decklink::detect();
        let mut out = Vec::new();
        for c in &cfg.cards {
            let Some(d) = detected.iter().find(|d| d.id == c.id) else { continue };
            for (i, k) in c.connectors.iter().enumerate() {
                if k.function != Function::Output || d.ports.get(i) == Some(&decklink::Port::In) {
                    continue;
                }
                let mut v = match mxl_of(&s2) {
                    Some(m) => published_mxl(&m, crate::sources::flow_of(&k.out_flow(&c.id, i + 1))),
                    None => published(&strata_share::sdi_out_path(&c.id, i as u32 + 1), &s2),
                };
                v["card"] = json!(c.id);
                v["connector"] = json!(i + 1);
                v["source"] = json!(k.source);
                // Réservée par les accès d'une appli : elle seule la pilote.
                v["heldBy"] = json!(crate::appconf::holders(&s2, &format!("sdi:{}/{}", c.id, i + 1)));
                // Avec MXL, le Core tient la sortie : ce qui part sur le câble.
                v["playout"] = json!(s2.playouts.status_of(&c.id, i as u32 + 1));
                out.push(v);
            }
        }
        // Ce qu'une sortie peut envoyer au lieu du flux d'une appli : les flux du serveur.
        let sources = crate::streams::api::sources(&s2, &crate::streams::StreamsConfig::load(&s2.data_dir));
        json!({ "outputs": out, "sources": sources })
    })
    .await?;
    Ok(Json(v))
}

pub(super) async fn output_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath((card, n)): UrlPath<(String, u32)>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    let flow = HardwareConfig::load(&s.data_dir)
        .cards
        .iter()
        .find(|c| c.id == card)
        .and_then(|c| c.connectors.get((n as usize).saturating_sub(1)))
        .map_or_else(|| format!("sdi-out/{card}/{n}"), |k| k.out_flow(&card, n as usize));
    let key = format!("out/{card}/{n}/{flow}");
    preview::answer(q.on(), move || {
        s.previews.jpeg(&key, || match mxl_of(&s) {
            Some(mxl) => preview::Feed::Mxl { mxl, id: crate::sources::flow_of(&flow), reader: None, last: None },
            None => preview::Feed::share(strata_share::sdi_out_path(&card, n)),
        })
    })
    .await
}
