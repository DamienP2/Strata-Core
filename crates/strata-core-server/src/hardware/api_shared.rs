//! Ce que les applis lisent du matériel.
use super::*;

/// Ce que les applis lisent du matériel : réservé à la machine elle-même (les applis, lancées
/// par le Core) et aux administrateurs. Chaque connecteur porte le numéro d'appareil Desktop Video
/// à ouvrir.
pub(super) async fn shared(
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
        let (detected, _, _) = decklink::detect();
        let mxl = mxl_of(&s2);
        let sdi: Vec<Value> = cfg
            .cards
            .iter()
            .map(|c| {
                let d = detected.iter().find(|d| d.id == c.id);
                json!({
                    "id": c.id,
                    "name": c.name,
                    "model": d.map_or(c.model_name.as_str(), |d| d.model_name.as_str()),
                    "present": d.is_some(),
                    "genlock": c.genlock,
                    "genlockOffset": c.genlock_offset,
                    "connectors": c.connectors.iter().enumerate().map(|(i, k)| json!({
                        "number": i + 1,
                        "name": k.name,
                        "function": k.function,
                        "device": d.and_then(|d| d.devices.get(i)),
                        "share": match k.function {
                            Function::Input => s2.captures.share_of(&c.id, i as u32 + 1),
                            Function::Output if mxl.is_none() => Some(strata_share::sdi_out_path(&c.id, i as u32 + 1)),
                            _ => None,
                        },
                        // Avec MXL : le flux à lire (entrée) ou à écrire (sortie).
                        "mxlFlow": match k.function {
                            Function::Input => s2.captures.mxl_flow_of(&c.id, i as u32 + 1),
                            Function::Output if mxl.is_some() => Some(out_flow(&format!("sdi-out/{}/{}", c.id, i + 1)).to_string()),
                            _ => None,
                        },
                        // Le son embarqué d'une entrée (float32 48 kHz, les canaux de la carte).
                        "audioFlow": match k.function {
                            Function::Input if mxl.is_some() => Some(out_flow(&format!("sdi/{}/{}/audio", c.id, i + 1)).to_string()),
                            // Ce que l'appli écrit pour la sortie (float32 48 kHz) : embarqué.
                            Function::Output if mxl.is_some() => Some(out_flow(&format!("sdi-out/{}/{}/audio", c.id, i + 1)).to_string()),
                            _ => None,
                        },
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let ip = |name: &str| net::interface_ip(name).map(|ip: Ipv4Addr| ip.to_string());
        let r = &cfg.network;
        let gpu_set = gpu_tasks::settings();
        json!({
            "sdi": sdi,
            "network": {
                "management": {"interface": r.management, "ip": ip(&r.management)},
                "ndi": {"interface": r.ndi, "ip": ip(&r.ndi)},
                "mediaMode": r.media_mode,
                "media1": {"interface": r.media1, "ip": ip(&r.media1)},
                "media2": {"interface": r.media2, "ip": ip(&r.media2)},
                "ptp": {"interface": r.ptp, "ip": ip(&r.ptp)},
            },
            "ndi": {"configDir": ndi::config_dir(&s2.data_dir), "discovery": cfg.ndi.discovery, "machine": cfg.ndi.machine},
            // Les destinations NDI réservées à un plugin : le flux MXL qu'il peut écrire (image et son).
            "ndiOutputs": if s2.features.on(crate::features::NDI) && mxl.is_some() {
                cfg.ndi_outputs.iter().filter(|o| !o.plugin.is_empty()).map(|o| {
                    let st = s2.ndi_outputs.status_of(&o.id);
                    let own = ndi_out::out_flow(&o.id);
                    json!({
                        "id": o.id,
                        "name": o.name,
                        "app": o.plugin,
                        "mxlFlow": out_flow(&own).to_string(),
                        "audioFlow": out_flow(&crate::streams::audio_of(&own)).to_string(),
                        "connections": st.as_ref().and_then(|x| x.connections),
                    })
                }).collect::<Vec<_>>()
            } else {
                Vec::new()
            },
            // Un flux sortant : où l'appli qui l'envoie publie aussi ses images (pour l'aperçu).
            "flows": cfg.flows.iter().map(|f| {
                let mut v = json!(f);
                if mxl.is_some() {
                    v["mxlFlow"] = json!(out_flow(&format!("2110/{}", f.id)).to_string());
                } else if f.direction == Direction::Output {
                    v["share"] = json!(strata_share::flow_path(&f.id));
                }
                v
            }).collect::<Vec<_>>(),
            "ptp": cfg.ptp,
            // Les GPU : où encoder, décoder ou rendre ; leur rôle (`all`, `encode`, `decode`, `off` :
            // une appli n'y met que ce travail) et leur numéro NVIDIA (`-gpu`, `-hwaccel_device`).
            "gpus": gpu::detect().into_iter().map(|g| json!({"pci": g.pci, "vendor": g.vendor, "name": g.name, "driver": g.driver, "renderNode": g.render_node, "api": g.api, "encode": g.encode, "decode": g.decode, "ready": g.ready, "role": gpu_set.role(&g.pci), "index": g.index})).collect::<Vec<_>>(),
            "gpuMode": gpu_set.mode,
            "clock": {"source": cfg.clock.source, "house": cfg.clock.house, "timezone": s2.config.load().timezone},
            // MXL : le domaine où sont les flux (null : pas de MXL, le partage strata-share).
            "mxl": mxl.as_ref().map(|m| json!({"domain": m.domain(), "version": m.version})),
            // Les flux réseau tenus par le Core : entrées à lire, sorties à écrire.
            "streams": crate::streams::api::shared(&s2),
            // Les fonctions du Core actives (Réglages › Fonctions) : une appli n'offre que celles-là.
            "features": crate::features::DEFS.iter().map(|d| (d.id, s2.features.on(d.id))).collect::<std::collections::BTreeMap<_, _>>(),
        })
    })
    .await?;
    Ok(Json(v))
}
