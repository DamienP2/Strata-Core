//! Les ports réseau : leurs adresses, leur place, leur débit.
use super::*;

/// Les adresses IP réglées par Strata, et un changement qui attend d'être confirmé.
pub(super) async fn ip_state(CurrentUser(me): CurrentUser) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let v = blocking(|| {
        let w = ip::read_wanted();
        let o = ip::read_outcome();
        json!({
            "interfaces": w.interfaces,
            "pendingUntil": ip::pending(),
            "reverted": o.as_ref().is_some_and(|o| o.reverted),
            "error": ip::last_error().or_else(|| o.and_then(|o| o.error)),
            "defaultRoute": ip::default_route_iface(),
        })
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IpBody {
    /// system (rendue à Ubuntu), dhcp, static.
    pub(super) mode: String,
    #[serde(default)]
    pub(super) addresses: Vec<String>,
    pub(super) gateway: Option<String>,
    #[serde(default)]
    pub(super) dns: Vec<String>,
    pub(super) mtu: Option<u32>,
}

/// Un changement d'adresses à la fois, de la lecture de la demande jusqu'à son application (même
/// différée) : deux interfaces changées coup sur coup ne s'effacent pas l'une l'autre.
pub(super) static IP_ONE: std::sync::LazyLock<std::sync::Arc<tokio::sync::Mutex<()>>> = std::sync::LazyLock::new(Default::default);

/// Les ports média qui ne sont pas aussi celui de la gestion.
pub(super) fn media_only(r: &NetworkRoles) -> Vec<&str> {
    [r.media1.as_str(), r.media2.as_str()].into_iter().filter(|m| !m.is_empty() && *m != r.management).collect()
}

/// Retire la passerelle qu'un port média aurait gardée (réglée avant, ou avant d'être port média).
/// `failed` : la demande déjà refusée, qu'on ne relance pas.
pub(super) fn heal_media_gateways(cfg: &HardwareConfig, failed: &mut Option<ip::Wanted>) {
    let media = media_only(&cfg.network);
    if media.is_empty() {
        return;
    }
    let Ok(_one) = IP_ONE.try_lock() else { return };
    let mut w = ip::read_wanted();
    let gone = ip::without_media_gateways(&mut w, &media);
    // Le serveur se joint par une autre interface, qui garde sa route : pas de retour arrière.
    w.guard = false;
    if gone.is_empty() || failed.as_ref() == Some(&w) || ip::pending().is_some() {
        return;
    }
    match ip::apply(&w) {
        Ok(_) => tracing::warn!("passerelle retirée du port média {} : le serveur répond par son port d'administration", gone.join(", ")),
        Err(e) => {
            tracing::warn!("passerelle du port média {} : {e}", gone.join(", "));
            *failed = Some(w);
        }
    }
}

/// Règle une interface. Quand c'est celle par laquelle on joint le serveur, le changement est
/// appliqué une demi-seconde après la réponse, et défait au bout de 2 min sans confirmation.
pub(super) async fn ip_set(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    headers: HeaderMap,
    UrlPath(name): UrlPath<String>,
    Json(b): Json<IpBody>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let one = IP_ONE.clone().lock_owned().await;
    let mut w = ip::read_wanted();
    w.interfaces.retain(|i| i.name != name);
    let clean = |v: Vec<String>| v.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
    let gateway = b.gateway.map(|g| g.trim().to_string()).filter(|g| !g.is_empty());
    let new_ip = match b.mode.as_str() {
        "system" => None,
        "dhcp" | "static" => {
            let mode = if b.mode == "dhcp" { ip::Mode::Dhcp } else { ip::Mode::Static };
            let addresses = if mode == ip::Mode::Static { clean(b.addresses) } else { Vec::new() };
            let first = addresses.first().and_then(|a| ip::parse_cidr(a)).map(|(a, _)| a);
            w.interfaces.push(ip::IfaceIp { name: name.clone(), mode, addresses, gateway, dns: clean(b.dns), mtu: b.mtu });
            first
        }
        _ => return Err(bad("mode is system, dhcp or static")),
    };
    ip::check(&w).map_err(bad)?;
    let cfg = HardwareConfig::load(&s.data_dir);
    // Un port média en DPDK n'est plus vu du noyau, mais il est bien là.
    let mut present: Vec<String> = net::nics().into_iter().map(|n| n.name).collect();
    present.extend([cfg.network.media1.clone(), cfg.network.media2.clone()]);
    if let Some((ip, other)) = ip::taken_by(&w, &name, &present) {
        return Err(bad(format!("{ip} is on both {other} and {name}: each port needs its own address")));
    }
    ip::without_media_gateways(&mut w, &media_only(&cfg.network));
    // Joint-on le serveur par cette interface ? (route par défaut, port de gestion, ou l'adresse
    // tapée dans le navigateur)
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).map(|h| h.rsplit_once(':').map_or(h, |(a, _)| a).to_string()).unwrap_or_default();
    let host_ip: Option<std::net::Ipv4Addr> = host.parse().ok();
    let nic_ips: Vec<std::net::Ipv4Addr> =
        net::nics().into_iter().filter(|n| n.name == name).flat_map(|n| n.ipv4).filter_map(|a| a.split('/').next().and_then(|x| x.parse().ok())).collect();
    let via_host = host_ip.is_some_and(|h| nic_ips.contains(&h));
    w.guard = via_host || ip::default_route_iface().as_deref() == Some(name.as_str()) || cfg.network.management == name;
    let moved_to = if via_host { new_ip.filter(|n| Some(*n) != host_ip).map(|n| n.to_string()) } else { None };
    tracing::info!("réglages IP de {name} changés par {} ({})", me.username, b.mode);
    if w.guard {
        // Répondre d'abord : la page qui l'a demandé peut perdre la liaison.
        tokio::spawn(async move {
            let _one = one;
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let r = tokio::task::spawn_blocking(move || ip::apply(&w)).await;
            if let Ok(Err(e)) = r {
                tracing::warn!("réglages IP : {e}");
            }
        });
        return Ok(Json(json!({ "guard": true, "movedTo": moved_to, "seconds": ip::REVERT_SECS })));
    }
    blocking(move || ip::apply(&w)).await?.map_err(bad)?;
    Ok(Json(json!({ "guard": false })))
}

pub(super) async fn ip_confirm(CurrentUser(me): CurrentUser) -> ApiResult<StatusCode> {
    require(me.admin)?;
    blocking(ip::confirm).await?.map_err(bad)?;
    tracing::info!("réglages IP gardés par {}", me.username);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn ip_revert(CurrentUser(me): CurrentUser) -> ApiResult<StatusCode> {
    require(me.admin)?;
    blocking(ip::revert_now).await?.map_err(bad)?;
    tracing::info!("réglages IP annulés par {}", me.username);
    Ok(StatusCode::NO_CONTENT)
}

/// Les ports média : débit mesuré et prévu, place restante par format.
pub(super) async fn ports(State(s): State<Shared>, CurrentUser(me): CurrentUser) -> ApiResult<Json<capacity::Capacity>> {
    require(me.admin)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || capacity::evaluate(&s2)).await?))
}

/// Le débit de chaque interface que voit le noyau (bits/s), relevé ici.
pub(super) async fn traffic_now(CurrentUser(me): CurrentUser) -> ApiResult<Json<std::collections::BTreeMap<String, traffic::Rate>>> {
    require(me.admin)?;
    Ok(Json(blocking(traffic::now).await?))
}
