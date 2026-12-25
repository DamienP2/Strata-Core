//! NDI : les sources du réseau, les sorties.
use super::*;

/// Les sources NDI vues sur le réseau.
pub(super) async fn ndi_sources(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    if !s.features.on(crate::features::NDI) {
        return Ok(Json(json!({ "sources": [] })));
    }
    // La liste tenue à jour en fond (fil `ndi-find`) ; vide (au démarrage, ou rien vu), on
    // cherche ici, ce qui dit aussi pourquoi quand la bibliothèque NDI manque.
    let known = crate::sources::ondemand::ndi_names();
    let list = if known.is_empty() { blocking(|| ndi::sources(3000)).await?.map_err(bad)? } else { known };
    Ok(Json(json!({ "sources": list })))
}

/// L'aperçu d'une source NDI (reçue pendant qu'on la regarde).
pub(super) async fn ndi_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(source): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    if !s.features.on(crate::features::NDI) {
        return Err((StatusCode::NOT_FOUND, "NDI is off (Settings › Features)".into()));
    }
    preview::answer(q.on(), move || s.previews.jpeg(&format!("ndi/{source}"), || preview::Feed::Ndi(None, source.clone()))).await
}

/// Les destinations NDI : réglages, état, et les flux du serveur qu'elles peuvent envoyer.
pub(super) async fn ndi_outputs(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        let on = s2.features.on(crate::features::NDI);
        let outputs: Vec<Value> = cfg
            .ndi_outputs
            .iter()
            .map(|o| {
                let mut v = json!(o);
                v["flow"] = json!(o.flow());
                v["status"] = json!(s2.ndi_outputs.status_of(&o.id));
                v["heldBy"] = json!(crate::appconf::holders(&s2, &format!("ndi:{}", o.id)));
                if !o.plugin.is_empty() {
                    v["mxlFlow"] = json!(out_flow(&ndi_out::out_flow(&o.id)).to_string());
                    v["audioFlow"] = json!(out_flow(&crate::streams::audio_of(&ndi_out::out_flow(&o.id))).to_string());
                }
                v
            })
            .collect();
        // Les flux du serveur, et ceux qu'un plugin écrit pour une autre destination NDI.
        let mut sources = crate::streams::api::sources(&s2, &crate::streams::StreamsConfig::load(&s2.data_dir));
        for o in cfg.ndi_outputs.iter().filter(|o| !o.plugin.is_empty()) {
            sources.push(json!({"flow": ndi_out::out_flow(&o.id), "label": o.name, "kind": "ndi", "output": o.id}));
        }
        json!({
            "outputs": outputs,
            "sources": sources,
            "on": on,
            "mxl": mxl_of(&s2).is_some(),
            // Sans bibliothèque (ou une qui n'envoie pas) : rien ne part, la page le dit.
            "sendError": ndi::can_send().err(),
        })
    })
    .await?;
    Ok(Json(v))
}

/// L'aperçu de ce qui part en NDI (le flux MXL envoyé).
pub(super) async fn ndi_output_preview(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    UrlPath(id): UrlPath<String>,
    axum::extract::Query(q): axum::extract::Query<preview::LiveQuery>,
) -> ApiResult<axum::response::Response> {
    require(me.admin)?;
    preview::answer(q.on(), move || {
        let cfg = HardwareConfig::load(&s.data_dir);
        let o = cfg.ndi_outputs.iter().find(|o| o.id == id).ok_or("no such NDI destination")?;
        let mxl = mxl_of(&s).ok_or("no MXL")?;
        let flow = o.flow();
        s.previews.jpeg(&format!("ndi-out/{id}"), || preview::Feed::Mxl { mxl, id: strata_mxl::flow_id(&flow), reader: None, last: None })
    })
    .await
}
