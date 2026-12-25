//! La convention d'adressage multicast.
use super::*;

/// La convention multicast et les flux envoyés du Core (leurs adresses, celles saisies à la main) :
/// pour la page et pour les plugins de la machine (Network), sans session (docs/APPLIS.md).
pub(super) async fn convention_get(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server and its administrators".into()));
    }
    let s2 = s.clone();
    let v = blocking(move || {
        let cfg = HardwareConfig::load(&s2.data_dir);
        json!({
            "convention": cfg.convention,
            "pattern": cfg.convention.pattern(),
            "secondBytes": cfg.convention.second_bytes(),
            "senders": convention::senders(&cfg),
            "revision": revision(&s2.data_dir),
            // Le plugin qui la tient (son id) ; absent : le Core garde la sienne.
            "from": convention::provider(&s2).map(|p| p.0),
        })
    })
    .await?;
    Ok(Json(v))
}

/// Le plugin qui tient la convention (Network) l'a changée : relue chez lui aussitôt. Depuis la
/// machine seulement (ou un administrateur).
pub(super) async fn convention_changed(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server and its administrators".into()));
    }
    convention::sync(&s).await;
    let s2 = s.clone();
    let v = blocking(move || json!({ "convention": HardwareConfig::load(&s2.data_dir).convention, "revision": revision(&s2.data_dir) })).await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConventionBody {
    pub(super) convention: convention::Convention,
    /// Garder les adresses saisies à la main (oui par défaut).
    #[serde(default = "yes")]
    pub(super) keep_manual: bool,
    /// Compter seulement ce qui changerait, sans rien écrire.
    #[serde(default)]
    pub(super) dry: bool,
}

/// Change la convention : les adresses des flux envoyés qui la suivaient prennent celles de la
/// nouvelle (celles saisies à la main restent si `keepManual`), enregistré et appliqué aussitôt.
/// `dry` : ce qui changerait, par flux (`moved`, et `manual` : les adresses à la main).
pub(super) async fn convention_put(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    axum::extract::Query(q): axum::extract::Query<WriteQuery>,
    Json(b): Json<ConventionBody>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    // Tenue par un plugin (Network) : elle se change chez lui.
    if let Some((_, name, _, _)) = convention::provider(&s) {
        return Err((StatusCode::CONFLICT, format!("the multicast convention is set in {name}")));
    }
    let issues = b.convention.issues();
    if !issues.is_empty() {
        return Err(bad(issues.join(", ")));
    }
    let s2 = s.clone();
    let (dry, keep) = (b.dry, b.keep_manual);
    let moved = blocking(move || {
        let _w = write_lock();
        if q.rev.as_deref().is_some_and(|r| r != revision(&s2.data_dir)) {
            return Err((StatusCode::CONFLICT, "the hardware settings changed meanwhile (NMOS or another administrator)".to_string()));
        }
        let mut cfg = HardwareConfig::load(&s2.data_dir);
        let moved = convention::reassign(&mut cfg, &b.convention, b.keep_manual);
        if !dry {
            let (cards, _, _) = decklink::detect();
            cfg.check(&cards).map_err(bad)?;
            strata_core::files::write_json(&HardwareConfig::path(&s2.data_dir), &cfg, false)
                .map_err(|e| bad(format!("cannot save the hardware settings: {e}")))?;
        }
        Ok::<_, (StatusCode, String)>(moved)
    })
    .await??;
    if !dry {
        let s3 = s.clone();
        blocking(move || reconcile_inputs(&s3)).await?;
        crate::nmos::apply(&s).await;
        tracing::info!("convention multicast changée par {}", me.username);
    }
    let total: usize = moved.iter().map(|m| m.moved + if keep { 0 } else { m.manual }).sum();
    Ok(Json(json!({ "moved": total, "emitters": moved })))
}
