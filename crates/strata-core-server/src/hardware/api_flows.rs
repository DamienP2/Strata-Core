//! Les flux ST 2110 : leur état, leur SDP, leur aperçu.
use super::*;

/// Les pattes d'un flux reçu : le réseau rouge par le port média 1 (ou le port choisi), le bleu
/// par le port 2.
pub(super) fn legs(cfg: &HardwareConfig, f: &Flow) -> Vec<st2110::Leg> {
    let ip = |name: &str| net::interface_ip(name).unwrap_or(Ipv4Addr::UNSPECIFIED);
    let r = &cfg.network;
    match (r.media_mode, f.blue) {
        (MediaMode::Redundant, Some(blue)) if r.receives_b() => {
            vec![st2110::Leg { group: f.red, iface: ip(&r.media1), name: "red" }, st2110::Leg { group: blue, iface: ip(&r.media2), name: "blue" }]
        }
        (MediaMode::Redundant, _) => vec![st2110::Leg { group: f.red, iface: ip(&r.media1), name: "red" }],
        (MediaMode::Separate, _) => {
            vec![st2110::Leg { group: f.red, iface: ip(if f.port == 2 { &r.media2 } else { &r.media1 }), name: if f.port == 2 { "port2" } else { "port1" } }]
        }
    }
}

/// La clé de l'aperçu d'un flux : change avec ses adresses, pour qu'un flux modifié soit
/// rejoint à nouveau.
pub(super) fn flow_key(cfg: &HardwareConfig, f: &Flow) -> String {
    let legs: Vec<String> = legs(cfg, f).iter().map(|l| format!("{}@{}", l.group, l.iface)).collect();
    format!("flow/{}/{:?}/{}", f.id, f.direction, legs.join(","))
}

/// Les flux ST 2110 : pour un flux sortant, ce que l'appli y envoie ; pour un flux entrant
/// regardé, la réception de l'aperçu.
/// Un ou plusieurs SDP collés dans la page (ceux d'un autre appareil), ou leurs adresses (http) :
/// chaque essence, son format, ses pattes.
pub(super) async fn read_sdp(CurrentUser(me): CurrentUser, body: String) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let urls: Vec<String> = body.split_whitespace().map(str::to_string).collect();
    let body = if !urls.is_empty() && urls.len() <= 16 && urls.iter().all(|u| u.starts_with("http://") || u.starts_with("https://")) {
        blocking(move || urls.iter().map(|u| fetch_sdp(u)).collect::<Result<Vec<_>, _>>()).await?.map_err(bad)?.join("\n")
    } else {
        body
    };
    // Une essence illisible n'empêche pas de prendre les autres.
    let (mut essences, mut errors) = (Vec::new(), Vec::new());
    for one in crate::nmos::sdp::split(&body) {
        match sdp_essence(&one) {
            Ok(v) => essences.push(v),
            Err(e) => errors.push(e),
        }
    }
    if essences.is_empty() {
        return Err(bad(errors.into_iter().next().unwrap_or_else(|| "the SDP has no media (m=)".into())));
    }
    Ok(Json(json!({ "essences": essences, "errors": errors })))
}

/// Une essence d'un SDP, comme la page la lit.
pub(super) fn sdp_essence(text: &str) -> Result<Value, String> {
    use crate::nmos::sdp::{self, Media};
    let p = sdp::parse(text)?;
    if let Some(e) = sdp::unsupported(text) {
        return Err(e);
    }
    let legs: Vec<Value> = p.legs.iter().map(|l| json!({ "group": l.group.to_string(), "port": l.port, "source": l.source.map(|x| x.to_string()) })).collect();
    let media = match p.media {
        Media::Video(v) => json!({ "essence": "video", "format": sdp::format_name(v) }),
        Media::JpegXs(v, bpp) => json!({ "essence": "video", "format": sdp::format_name(v), "codec": "jpegxs", "bpp": bpp }),
        Media::Audio { channels, bits, ptime_us } => json!({ "essence": "audio", "channels": channels, "bits": bits, "ptimeUs": ptime_us }),
        Media::Data { rate, interlaced } => json!({ "essence": "data", "format": rate.map(|r| sdp::format_name((1920, 1080, r, interlaced))) }),
        Media::Other(m) => return Err(format!("not an ST 2110 flow: {m}")),
    };
    Ok(json!({ "media": media, "legs": legs, "payloadType": p.payload_type, "sender": sdp::session_name(text) }))
}

/// Un SDP lu à son adresse (le fichier de transport d'un émetteur NMOS, souvent) : 3 s, 64 Ko au
/// plus.
pub(super) fn fetch_sdp(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
        .timeout_global(Some(std::time::Duration::from_secs(3)))
        .build()
        .into();
    let res = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let bytes = res.into_body().with_config().limit(64 * 1024).read_to_vec().map_err(|e| format!("{url}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{url}: not an SDP"))
}

/// Le SDP d'un flux envoyé (à copier ou télécharger pour un appareil sans NMOS).
pub(super) async fn flow_sdp(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    let s2 = s.clone();
    let text = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        crate::nmos::is05::sender_sdp(&s2, &cfg, &id)
    })
    .await?
    .ok_or((StatusCode::NOT_FOUND, "no such sent flow".to_string()))?;
    Ok(([(header::CONTENT_TYPE, "application/sdp")], text).into_response())
}

pub(super) async fn flows(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        // Ce que lit chaque flux envoyé : le flux de l'appli, ou le flux du serveur réglé.
        let sent = cfg.send_flows();
        let read = |f: &Flow| crate::sources::flow_of(sent.get(&f.id).map_or(&format!("2110/{}", f.id), |x| x));
        // Les applis qui lisent chaque flux reçu (sa source `2110in/<flux>`).
        let readers = crate::sources::quota::readers();
        let list: Vec<Value> = cfg
            .flows
            .iter()
            .map(|f| {
                let mut v = match f.direction {
                    // Tenu par le Core (MTL) : ce qui arrive ou part vraiment.
                    _ if s2.st2110.active() => json!({ "io": s2.st2110.status_of(&f.id) }),
                    Direction::Output => match mxl_of(&s2) {
                        Some(m) => published_mxl(&m, read(f)),
                        None => published(&strata_share::flow_path(&f.id), &s2),
                    },
                    Direction::Input => json!({ "reception": s2.previews.flow_status(&flow_key(&cfg, f)) }),
                };
                // Un flux envoyé : l'appli qui écrit son flux MXL, même quand MTL l'envoie.
                if f.direction == Direction::Output && s2.st2110.active() {
                    if let Some(m) = mxl_of(&s2) {
                        if let Value::Object(extra) = published_mxl(&m, read(f)) {
                            for (k, x) in extra {
                                v[k] = x;
                            }
                        }
                    }
                }
                v["id"] = json!(f.id);
                if f.direction == Direction::Input {
                    v["usedBy"] = json!(readers.get(&format!("2110in/{}", f.group_key())).cloned().unwrap_or_default());
                }
                // Réservé par les accès d'une appli : elle seule le pilote.
                if f.direction == Direction::Output {
                    v["heldBy"] = json!(crate::appconf::holders(&s2, &st2110_dest(f.group_key())));
                }
                v
            })
            .collect();
        // Ce qu'un flux envoyé peut envoyer au lieu du flux d'une appli : les flux du serveur. La
        // révision : la page relit les réglages quand NMOS (ou un autre) les a changés.
        let mut sources = crate::streams::api::sources(&s2, &crate::streams::StreamsConfig::load(&s2.data_dir));
        // Un son seul peut aussi envoyer un son seul reçu (ses sons, dans l'ordre).
        sources.extend(audio_only_inputs(&cfg).map(|f| json!({ "flow": format!("2110/{}", f.id), "label": f.name, "kind": "audio" })));
        json!({ "flows": list, "sources": sources, "revision": revision(&s2.data_dir), "io": { "active": s2.st2110.active(), "problem": s2.st2110.problem(), "capacity": s2.st2110.capacity(&cfg) } })
    })
    .await?;
    Ok(Json(v))
}

/// Les flux reçus sans image (son seul) : le premier son de chacun.
pub(super) fn audio_only_inputs(cfg: &HardwareConfig) -> impl Iterator<Item = &Flow> {
    let input = |f: &&Flow| f.direction == Direction::Input && !f.unset();
    cfg.flows
        .iter()
        .enumerate()
        .filter(move |(i, f)| {
            input(f)
                && f.essence == Essence::Audio
                && !cfg.flows.iter().any(|x| input(&x) && x.group_key() == f.group_key() && x.essence == Essence::Video)
                && !cfg.flows[..*i].iter().any(|x| input(&x) && x.group_key() == f.group_key() && x.essence == Essence::Audio)
        })
        .map(|(_, f)| f)
}

/// Les crêtes du son des flux audio tenus par le Core (dBFS par canal, par flux), relues souvent.
pub(super) async fn flow_levels(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    Ok(Json(json!({ "levels": s.st2110.levels() })))
}

/// L'aperçu d'un flux vidéo : publié par l'appli qui l'envoie, ou reçu pendant qu'on le regarde.
pub(super) async fn flow_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    preview::answer(q.on(), move || flow_jpeg(&s, &id)).await
}

/// Le Core tient (ou va tenir) les flux ST 2110 par MTL : MTL ouvert, ou voulu par les réglages,
/// chargé, et encore ouvrable dans ce processus.
pub(super) fn by_core(s: &Shared) -> bool {
    s.st2110.active() || (s.st2110.wanted() && matches!(s.mtl.get(), Some(Ok(_))) && s.st2110.may_open())
}

/// L'aperçu d'un flux ST 2110 vidéo (bloquant).
pub(super) fn flow_jpeg(s: &Shared, id: &str) -> Result<std::sync::Arc<Vec<u8>>, String> {
    let cfg = HardwareConfig::load(&s.data_dir);
    let f = cfg.flows.iter().find(|f| f.id == id).ok_or("no such flow")?;
    if f.essence != Essence::Video {
        return Err("only video flows have a picture".to_string());
    }
    let key = flow_key(&cfg, f);
    // Ce qu'il lit : son flux MXL (reçu, ou écrit par l'appli), ou le flux du serveur envoyé.
    let read = crate::sources::flow_of(cfg.send_flows().get(&f.id).map_or(&format!("2110/{}", f.id), |x| x));
    // Coupé : rien n'est reçu, même regardé.
    if f.direction == Direction::Input && !f.enabled {
        return Err("this flow is off".to_string());
    }
    // Le Core tient le flux (MTL) : ce flux MXL.
    if let (true, Some(mxl)) = (by_core(s), mxl_of(s)) {
        let key = format!("{key}/mxl/{read}");
        return s.previews.jpeg(&key, || preview::Feed::Mxl { mxl, id: read, reader: None, last: None });
    }
    match f.direction {
        Direction::Output => s.previews.jpeg(&key, || match mxl_of(s) {
            Some(mxl) => preview::Feed::Mxl { mxl, id: read, reader: None, last: None },
            None => preview::Feed::share(strata_share::flow_path(&f.id)),
        }),
        Direction::Input => {
            let legs = legs(&cfg, f);
            s.previews.jpeg(&key, || preview::Feed::Flow(st2110::Receiver::start(legs)))
        }
    }
}

/// Quitte le mode sûr de MTL : pris au prochain redémarrage du Core.
pub(super) async fn leave_safe(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<StatusCode> {
    require(me.admin)?;
    if mtl_safe::clear(&s.data_dir) {
        tracing::info!("MTL : mode sûr retiré par {} (pris au prochain redémarrage du Core)", me.username);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// NMOS : marche-t-il, où, et ce qui est branché.
pub(super) async fn nmos_status(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || s2.nmos.status(&s2)).await?))
}
