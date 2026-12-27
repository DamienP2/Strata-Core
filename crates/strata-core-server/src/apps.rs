//! Les applis du serveur et le cockpit.
//!
//! Une appli installée a son dossier `<données>/apps/<id>/` avec sa fiche `strata-app.toml` ;
//! `<données>/apps.json` dit lesquelles sont actives. Le cockpit montre les applis actives,
//! compatibles avec ce Core, une tuile par appli.
use axum::{
    extract::{ConnectInfo, Path as UrlPath, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch, post},
    Json, Router,
};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use strata_core::manifest::AppManifest;

use crate::{
    api::{bad, blocking, require, ApiResult},
    auth::{host, CurrentUser, User},
    config::{hostname, ServerConfig},
    state::Shared,
    supervisor::{answers, Launch, RunState},
};

/// Une appli installée sur ce serveur.
#[derive(Clone, Debug)]
pub struct Installed {
    pub manifest: AppManifest,
    /// Son dossier (`<données>/apps/<id>/`).
    pub dir: PathBuf,
    pub active: bool,
    /// Accepte-t-elle ce Core ?
    pub compatible: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct ActiveFile {
    #[serde(default)]
    active: Vec<String>,
}

/// Combien de temps la liste lue sur le disque sert (le relais la consulte à chaque requête). Elle
/// est relue aussitôt quand le Core la change, ou quand `apps.json` ou le dossier `apps/` changent
/// (commande `app`) ; une fiche modifiée à la main se voit au plus tard après ce délai.
const FRESH: Duration = Duration::from_secs(10);

/// `apps.json` (date, taille, inode : chaque écriture est un nouveau fichier) et le dossier `apps/`.
type Stamp = (Option<(SystemTime, u64, u64)>, Option<SystemTime>);
/// La liste lue, quand, et l'état des fichiers à ce moment.
type Cached = (Instant, Stamp, Arc<Vec<Installed>>);

pub struct Apps {
    dir: PathBuf,
    state: PathBuf,
    cache: Mutex<Option<Cached>>,
}

impl Apps {
    pub fn new(data_dir: &Path) -> Self {
        Apps { dir: data_dir.join("apps"), state: data_dir.join("apps.json"), cache: Mutex::new(None) }
    }

    fn active_ids(&self) -> Vec<String> {
        strata_core::files::read_json::<ActiveFile>(&self.state).unwrap_or_default().active
    }

    /// Les applis installées, par nom ; une fiche illisible est écartée (et dite au journal).
    pub fn list(&self) -> Vec<Installed> {
        self.all().as_ref().clone()
    }

    /// Les mêmes, sans copie.
    pub fn all(&self) -> Arc<Vec<Installed>> {
        use std::os::unix::fs::MetadataExt;
        let state = std::fs::metadata(&self.state).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), m.ino()));
        let stamp = (state, std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok());
        if let Some((at, was, list)) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if at.elapsed() < FRESH && *was == stamp {
                return list.clone();
            }
        }
        // Lue hors du verrou : les autres requêtes relayées n'attendent pas la lecture des fiches.
        let list = Arc::new(self.read());
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), stamp, list.clone()));
        list
    }

    /// Le dossier des applis installées.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn forget(&self) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn read(&self) -> Vec<Installed> {
        let core = Version::parse(strata_core::VERSION).expect("the Core's version");
        let active = self.active_ids();
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return out };
        for e in entries.flatten() {
            // `.staging-…`, `.old-…` : une installation en cours ou une version qu'on efface.
            if !e.path().is_dir() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match AppManifest::read(&e.path()) {
                Ok(m) => {
                    let compatible = m.accepts(&core);
                    out.push(Installed { active: active.contains(&m.id), compatible, manifest: m, dir: e.path() });
                }
                Err(err) => tracing::warn!("{err}"),
            }
        }
        // Dans l'ordre des noms montrés : sans « Strata » devant.
        out.sort_by_key(|a| {
            let n = a.manifest.name.to_lowercase();
            n.strip_prefix("strata ").map(|x| x.trim().to_string()).unwrap_or(n)
        });
        out
    }

    pub fn get(&self, id: &str) -> Option<Installed> {
        self.all().iter().find(|a| a.manifest.id == id).cloned()
    }

    /// Active ou désactive une appli installée. Une appli qui n'accepte pas ce Core ne s'active pas.
    pub fn set_active(&self, id: &str, on: bool) -> Result<Installed, String> {
        // Une modification à la fois : lire, vérifier, écrire apps.json sans en perdre une.
        static EDIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
        self.forget();
        let app = self.get(id).ok_or_else(|| format!("no such app: {id}"))?;
        if on && !app.compatible {
            return Err(format!(
                "{} {} needs the Core {} (this one is {})",
                app.manifest.name,
                app.manifest.version,
                app.manifest.requires.core,
                strata_core::VERSION
            ));
        }
        if on {
            let port = app.manifest.port;
            if let Some(other) = self.all().iter().find(|a| a.active && a.manifest.id != id && a.manifest.port == port) {
                return Err(format!("{} uses port {port} too: deactivate it first", other.manifest.name));
            }
        }
        let mut ids = self.active_ids();
        ids.retain(|x| x != id);
        if on {
            ids.push(id.to_string());
        }
        ids.sort();
        strata_core::files::write_json(&self.state, &ActiveFile { active: ids }, false).map_err(|e| format!("cannot save the apps: {e}"))?;
        self.forget();
        Ok(Installed { active: on, ..app })
    }
}

/// Comment le Core lance une appli : sa commande `[run]`, dans son dossier, avec les variables
/// `STRATA_*` (docs/APPLIS.md). Aucune sans `[run]` : elle est lancée à part.
pub fn launch_of(a: &Installed, data_dir: &Path, cfg: &ServerConfig, core_port: u16) -> Option<Launch> {
    let run = a.manifest.run.as_ref()?;
    let m = &a.manifest;
    let program = if Path::new(&run.command).is_absolute() { PathBuf::from(&run.command) } else { a.dir.join(&run.command) };
    let data = data_dir.join("app-data").join(&m.id);
    if let Err(e) = std::fs::create_dir_all(&data) {
        tracing::warn!("impossible de créer {} : {e}", data.display());
    }
    let env = [
        ("STRATA_APP_ID", m.id.clone()),
        ("STRATA_APP_VERSION", m.version.to_string()),
        ("STRATA_APP_PORT", m.port.to_string()),
        ("STRATA_APP_BIND", format!("127.0.0.1:{}", m.port)),
        ("STRATA_APP_URL", cfg.app_url(&m.id)),
        ("STRATA_APP_DATA", data.display().to_string()),
        ("STRATA_CORE_URL", format!("http://127.0.0.1:{core_port}")),
        ("STRATA_CORE_VERSION", strata_core::VERSION.to_string()),
        ("STRATA_SERVER_NAME", cfg.name.clone()),
        // Les réglages réseau de NDI, les mêmes pour toutes les applis (Matériel › NDI).
        ("NDI_CONFIG_DIR", crate::hardware::ndi::config_dir(data_dir).display().to_string()),
    ];
    let mut env: Vec<(String, String)> = env.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    // Ses dossiers, à la place de ses réglages (créés par `prepare`, au lancement seulement).
    env.extend(crate::appconf::storage_env(data_dir, m));
    // MXL : le même domaine et la même bibliothèque que le Core (celle de son archive, à côté de
    // son programme), pour que l'appli lise et écrive les mêmes flux.
    env.push(("STRATA_MXL_DOMAIN".into(), strata_mxl::domain().display().to_string()));
    let lib = std::env::var_os("STRATA_MXL_LIB")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("../lib/libmxl.so.1"))).filter(|p| p.exists()));
    if let Some(lib) = lib {
        env.push(("STRATA_MXL_LIB".into(), lib.display().to_string()));
    }
    // L'accélération GPU installée par le Core (Matériel › GPU) : ONNX Runtime et les bibliothèques
    // CUDA, pour toutes les applis.
    env.extend(crate::hardware::gpu_libs::env(data_dir));
    // Le dossier des modèles d'IA téléchargés par le Core (Système › IA).
    env.extend(crate::ai::launch_env(data_dir));
    // Une appli à sorties tient l'antenne : pas reléguée sous le Core, et la priorité temps réel
    // permise à ses fils de cadence (docs/APPLIS.md, « La priorité des applis »).
    let realtime = m.outputs.is_some();
    if realtime {
        env.push(("STRATA_RT_PRIORITY".into(), crate::supervisor::APP_RT_PRIORITY.to_string()));
    }
    Some(Launch { program, args: run.args.clone(), cwd: a.dir.clone(), env, port: m.port, realtime })
}

/// Les dossiers d'une appli, faits juste avant de la lancer. Un partage réseau figé ne retient pas
/// le Core : au bout de 10 s, elle est lancée quand même.
pub async fn prepare(s: &Shared, a: &Installed) {
    let (data_dir, m, id) = (s.data_dir.clone(), a.manifest.clone(), a.manifest.id.clone());
    let job = tokio::task::spawn_blocking(move || crate::appconf::make_folders(&data_dir, &m));
    if tokio::time::timeout(Duration::from_secs(10), job).await.is_err() {
        tracing::warn!("{id} : ses dossiers ne répondent pas");
    }
}

/// Met les applis lancées en accord avec les applis actives : lance celles qui doivent tourner,
/// arrête les autres. Appelé à chaque changement et régulièrement (une activation faite à côté).
pub async fn reconcile(s: &Shared) {
    let cfg = s.config.load();
    let want: Vec<(Installed, Launch)> = s
        .apps
        .list()
        .iter()
        .filter(|a| a.active && a.compatible)
        .filter_map(|a| launch_of(a, &s.data_dir, &cfg, s.core_port()).map(|l| (a.clone(), l)))
        .collect();
    for id in s.supervisor.running() {
        if !want.iter().any(|(w, _)| w.manifest.id == id) {
            s.supervisor.stop(&id).await;
        }
    }
    for (a, l) in want {
        let id = &a.manifest.id;
        // Déjà en marche : rien à faire, et rien touché sur les disques (relu toutes les 5 s).
        if s.supervisor.runs(id, &l) {
            continue;
        }
        prepare(s, &a).await;
        s.supervisor.start(id, l).await;
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/cockpit", get(cockpit))
        .route("/api/people/{id}/cockpit", get(cockpit_for))
        .route("/api/apps", get(list))
        .route("/api/apps/{id}", patch(update))
        .route("/api/apps/{id}/restart", post(restart))
        .route("/api/apps/{id}/log", get(log))
}

/// Le service d'une appli, tel que la Bibliothèque, la Vue d'ensemble et le Routage le montrent.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    /// Désactivée.
    #[default]
    Inactive,
    /// Son port répond.
    Running,
    /// Lancée par le Core, son port ne répond pas encore.
    Starting,
    /// Arrêtée d'elle-même : le Core la relance.
    Restarting,
    /// Active, son port ne répond pas (lancée à part et arrêtée, ou bloquée).
    Silent,
}

/// Le service d'une appli : active ou non, son port répond-il, lancée par le Core (`managed`) et
/// où en est son lancement.
pub fn service(active: bool, answers: bool, managed: bool, state: RunState) -> Service {
    match (active, answers, managed, state) {
        (false, ..) => Service::Inactive,
        (true, true, ..) => Service::Running,
        (true, false, true, RunState::Starting) => Service::Starting,
        (true, false, true, RunState::Crashed) => Service::Restarting,
        _ => Service::Silent,
    }
}

/// Le service d'une appli maintenant (son port est essayé).
pub async fn service_of(s: &Shared, a: &Installed) -> Service {
    let up = a.active && answers(a.manifest.port).await;
    service(a.active, up, a.manifest.run.is_some(), s.supervisor.status(&a.manifest.id).state)
}

/// Une appli telle que les réglages la montrent, avec son service : lancé par le Core
/// (`managed`, son état) ou à part, si son port répond, et ce qu'on en montre (`service`).
pub async fn app_json(s: &Shared, a: &Installed, cfg: &ServerConfig, at: Option<&str>) -> Value {
    let m = &a.manifest;
    let status = s.supervisor.status(&m.id);
    let state = status.state;
    let up = a.active && answers(m.port).await;
    let mut run = serde_json::to_value(status).unwrap_or_default();
    run["managed"] = json!(m.run.is_some());
    run["answers"] = json!(up);
    run["service"] = json!(service(a.active, up, m.run.is_some(), state));
    json!({
        "id": m.id,
        "name": m.name,
        "version": m.version.to_string(),
        "icon": m.icon,
        "port": m.port,
        "requires": m.requires.core.to_string(),
        "compatible": a.compatible,
        "active": a.active,
        "url": cfg.app_url_at(&m.id, m.port, at),
        "public": m.relay.public,
        "stations": m.stations,
        "prep": m.prep,
        "studios": m.studios.is_some(),
        "run": run,
        // D'où elle vient (sans sa clé, jamais envoyée au navigateur).
        "source": s.installer.source(&m.id).map(|x| json!({"repo": x.repo, "key": !x.key.is_empty()})),
    })
}

fn not_found(e: String) -> (StatusCode, String) {
    if e.starts_with("no such app") {
        (StatusCode::NOT_FOUND, e)
    } else {
        bad(e)
    }
}

/// La Bibliothèque : les applis installées sur ce serveur (administrateurs).
async fn list(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let cfg = s.config.load();
    // Toutes à la fois : chacune peut mettre un moment à répondre.
    let list = s.apps.all();
    let apps = futures_util::future::join_all(list.iter().map(|a| app_json(&s, a, &cfg, host(&headers)))).await;
    Ok(Json(json!({ "core": strata_core::VERSION, "apps": apps, "jobs": s.installer.jobs() })))
}

#[derive(Deserialize)]
struct Patch {
    active: Option<bool>,
}

/// Active ou désactive une appli (administrateurs).
async fn update(
    State(s): State<Shared>,
    CurrentUser(me): CurrentUser,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Patch>,
) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let Some(on) = b.active else { return Err(bad("nothing to change")) };
    if on && s.apps.get(&id).is_some_and(|a| a.manifest.port == s.core_port()) {
        return Err(bad(format!("port {} is the Core's own", s.core_port())));
    }
    let s2 = s.clone();
    let app = blocking(move || s2.apps.set_active(&id, on)).await?.map_err(not_found)?;
    tracing::info!("{} {} par {}", app.manifest.id, if on { "activé" } else { "désactivé" }, me.username);
    reconcile(&s).await;
    Ok(Json(app_json(&s, &app, &s.config.load(), host(&headers)).await))
}

/// Relance une appli lancée par le Core (administrateurs).
async fn restart(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let app = s.apps.get(&id).ok_or_else(|| not_found(format!("no such app: {id}")))?;
    if !app.active {
        return Err(bad(format!("{} is not active", app.manifest.name)));
    }
    let cfg = s.config.load();
    let launch = launch_of(&app, &s.data_dir, &cfg, s.core_port()).ok_or_else(|| bad(format!("{} is started apart from the Core", app.manifest.name)))?;
    tracing::info!("{} relancé par {}", app.manifest.id, me.username);
    prepare(&s, &app).await;
    s.supervisor.restart(&id, launch).await;
    s.revs.app_restarted(&id);
    Ok(Json(app_json(&s, &app, &cfg, host(&headers)).await))
}

/// Les dernières lignes du journal d'une appli lancée par le Core (administrateurs).
async fn log(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    s.apps.get(&id).ok_or_else(|| not_found(format!("no such app: {id}")))?;
    Ok(Json(json!({ "lines": s.supervisor.log(&id) })))
}

/// Ce que montre le cockpit (`CockpitData` de @strata/ui) : les applis actives de ce serveur et,
/// sur un maître, celles de ses membres (brief § 4 bis) ; une tuile par appli, une instance par
/// serveur où elle tourne.
///
/// Les droits sont gérés dans chaque appli : le Core leur demande « cette personne a-t-elle accès ? »
/// (leur point `access`), ici et sur les membres ; une appli qui ne sait pas le dire est montrée.
async fn cockpit(State(s): State<Shared>, CurrentUser(me): CurrentUser, headers: HeaderMap) -> Json<Value> {
    Json(cockpit_of(&s, &me, host(&headers)).await)
}

#[derive(Deserialize)]
struct SeenAt {
    #[serde(default)]
    host: String,
}

/// Le cockpit d'une personne, pour l'appli qui sert d'accueil (depuis la machine seulement) ; `host` :
/// l'adresse par laquelle elle voit le Core (les applis sont données à la même).
async fn cockpit_for(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    Query(q): Query<SeenAt>,
) -> ApiResult<Json<Value>> {
    if !crate::guard::this_machine(peer, &headers) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let user = s.auth.users().into_iter().find(|u| u.id == id && !u.disabled).ok_or_else(|| not_found("no such user".into()))?;
    let mut said = cockpit_of(&s, &user, (!q.host.is_empty()).then_some(q.host.as_str())).await;
    // Les logos que la page du Core dessine elle-même : l'appli ne les a pas.
    for a in said["apps"].as_array_mut().into_iter().flatten() {
        if let Some(l) = a["icon"].as_str().and_then(logo) {
            a["icon"] = json!(l);
        }
    }
    Ok(Json(said))
}

/// Le logo du Core pour un nom d'icône (les mêmes que `web/src/icons.ts`), en adresse `data:`.
fn logo(icon: &str) -> Option<String> {
    macro_rules! svg {
        ($f:literal) => {
            include_bytes!(concat!("../../../web/src/logos/", $f, ".svg"))
        };
    }
    let svg: &[u8] = match icon {
        "scissors" => svg!("livecut"),
        "layers" => svg!("graphics"),
        "layout-grid" => svg!("multiview"),
        "network" => svg!("network"),
        "film" => svg!("media"),
        "phone" => svg!("call"),
        "newspaper" => svg!("newsroom"),
        "activity" => svg!("probe"),
        "radio" => svg!("restream"),
        "recplay" => svg!("recplay"),
        "audio-lines" => svg!("sound"),
        "headset" => svg!("intercom"),
        _ => return None,
    };
    use base64::Engine;
    Some(format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg)))
}

/// La page sans connexion de l'appli qui sert d'accueil, pour qui arrive par `host` : son adresse, si
/// elle en montre une.
pub async fn public_home(s: &Shared, host: Option<&str>) -> Option<String> {
    let app = s.apps.list().into_iter().find(|a| a.active && a.compatible && a.manifest.home.is_some())?;
    let (port, path) = (app.manifest.port, app.manifest.home.clone()?);
    let said = blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(1000))).build().into();
        let mut r = agent.get(&format!("http://127.0.0.1:{port}{path}")).call().ok()?;
        serde_json::from_str::<Value>(&r.body_mut().read_to_string().ok()?).ok()
    })
    .await
    .ok()??;
    let page = said["public"].as_str().filter(|p| app.manifest.relay.is_public(p))?;
    let url = s.config.load().app_url_at(&app.manifest.id, port, host);
    Some(format!("{}{page}", url.trim_end_matches('/')))
}

async fn cockpit_of(s: &Shared, me: &User, host: Option<&str>) -> Value {
    let cfg = s.config.load();
    let me_id = s.cluster.id.clone();
    let who = crate::access::Who::of(s, me);
    let local: Vec<Installed> = s.apps.list().into_iter().filter(|a| a.active && a.compatible).collect();
    let (local, permitted) = tokio::join!(crate::access::filter(&s.data_dir, local, &who), crate::cluster::members_access(s, &who));
    let mut apps: Vec<Value> = local.iter().map(|a| json!({"id": a.manifest.id, "name": a.manifest.name, "icon": a.manifest.icon})).collect();
    let mut instances = Vec::new();
    // L'appli qui sert d'accueil, si elle répond.
    let mut home = None;
    for a in &local {
        let up = answers(a.manifest.port).await;
        let url = cfg.app_url_at(&a.manifest.id, a.manifest.port, host);
        if up && a.manifest.home.is_some() && home.is_none() {
            home = Some(url.clone());
        }
        instances.push(json!({"app": a.manifest.id, "server": me_id, "url": url, "up": up}));
    }
    let mut servers = vec![
        json!({"id": me_id, "name": cfg.name, "host": hostname(), "up": true, "alerts": s.alerts.active().len(), "master": true, "url": cfg.core_url_at(host)}),
    ];
    // Les membres : leurs applis, d'après leur dernier battement.
    for (m, beat) in s.cluster.live_members() {
        let machine = m.url.split("://").nth(1).unwrap_or(&m.url).split(['/', ':']).next().unwrap_or_default().to_string();
        servers.push(json!({"id": m.id, "name": beat.as_ref().map_or(m.name.clone(), |b| b.name.clone()), "host": machine, "up": beat.is_some(), "alerts": beat.as_ref().map_or(0, |b| b.problems), "master": false, "url": m.url}));
        let allowed = permitted.get(&m.id).cloned().flatten();
        for a in beat.map(|b| b.apps).unwrap_or_default() {
            if allowed.as_ref().is_some_and(|ok| !ok.contains(&a.id)) {
                continue;
            }
            if !apps.iter().any(|x| x["id"] == a.id.as_str()) {
                apps.push(json!({"id": a.id, "name": a.name, "icon": a.icon}));
            }
            instances.push(json!({"app": a.id, "server": m.id, "url": a.url, "up": a.up}));
        }
    }
    json!({
        "admin": me.admin,
        "apps": apps,
        "servers": servers,
        "instances": instances,
        "home": home,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn install(data_dir: &Path, id: &str, name: &str, core: &str) {
        let dir = data_dir.join("apps").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("strata-app.toml"),
            format!("id = \"{id}\"\nname = \"{name}\"\nversion = \"1.0.0\"\nicon = \"scissors\"\nport = 8101\n\n[requires]\ncore = \"{core}\"\n"),
        )
        .unwrap();
    }

    #[test]
    fn installed_and_active() {
        let dir = std::env::temp_dir().join(format!("strata-apps-{}", strata_core::new_id()));
        install(&dir, "livecut", "LiveCut", ">=0.1, <1");
        install(&dir, "graphics", "Graphics", ">=9");
        std::fs::create_dir_all(dir.join("apps/broken")).unwrap();
        let apps = Apps::new(&dir);
        let list = apps.list();
        assert_eq!(list.iter().map(|a| a.manifest.id.as_str()).collect::<Vec<_>>(), ["graphics", "livecut"], "sorted, broken one left out");
        assert!(list.iter().all(|a| !a.active));
        assert!(apps.set_active("livecut", true).unwrap().active);
        install(&dir, "twin", "Twin", ">=0.1");
        assert!(apps.set_active("twin", true).unwrap_err().contains("LiveCut uses port 8101"), "one port, one app");
        assert!(apps.set_active("graphics", true).unwrap_err().contains("needs the Core"));
        assert!(apps.set_active("ghost", true).is_err());
        assert!(apps.get("livecut").unwrap().active);
        apps.set_active("livecut", false).unwrap();
        assert!(!apps.get("livecut").unwrap().active);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
