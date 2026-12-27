//! Ce que le Core règle pour chaque appli (Réglages › une appli) : qui la voit, ses droits par
//! groupe, la place et la limite de ses espaces de stockage, les serveurs de stockage vers lesquels
//! elle peut envoyer et ceux où elle peut lire (onglet Fichiers). Gardé dans `<données>/app-config.json`. Les destinations
//! qu'elle alimente ne sont plus ici : chacune porte le plugin qui la réserve (`dests`).
//!
//! L'appli déclare ce qui existe (`[[storage]]`, `[sends]`, `[[rights]]`, `[scopes]` dans sa fiche) ;
//! le Core en garde les réglages et les lui transmet : ses dossiers au lancement
//! (`STRATA_STORAGE_<ID>`), le tout par `GET /api/apps/{id}/runtime`, et les droits de la personne
//! connectée sur chaque requête relayée (`X-Strata-Rights`, `X-Strata-Sources`).
use axum::{
    extract::{ConnectInfo, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
    routing, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use strata_core::manifest::{AppManifest, RightDecl};

use crate::{
    api::{bad, blocking, require, ApiResult},
    apps::Installed,
    auth::{CurrentUser, MaybeUser, User},
    guard,
    state::Shared,
};

/// Un Go des limites : 1024³ octets, comme les tailles montrées partout.
const GB: f64 = 1_073_741_824.0;

/// La place et la limite d'un espace de stockage.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Space {
    /// "" : le disque des données du Core ; "/srv/media" : un volume de ce serveur ;
    /// "server:<id>" : le dossier d'un serveur de stockage sur ce serveur (un dossier du serveur, ou
    /// un partage SMB ou un export NFS monté par le Core).
    pub place: String,
    /// Go ; 0 : pas de limite.
    pub limit_gb: f64,
}

/// Les réglages d'une appli gardés par le Core.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConf {
    /// Les groupes qui voient l'appli ; vide : tout le monde (sauf `restricted`).
    pub visible: Vec<String>,
    /// L'accès est limité à `visible`, même vide : aucun groupe coché, seuls les administrateurs la
    /// voient. (Sans cela une liste vide voudrait dire tout le monde, et décocher le dernier groupe
    /// rouvrirait l'appli à tous.)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restricted: bool,
    /// Les groupes qui ne la voient pas alors qu'elle est ouverte à tous (`visible` vide, sans
    /// `restricted`) : un groupe créé après coup n'a accès à rien tant qu'on ne le lui donne pas
    /// (`close_to_new_group`). Les comptes sans groupe et les autres groupes la voient toujours.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub denied: Vec<String>,
    /// Les droits donnés, par groupe ; un groupe absent a les droits `default` de la fiche.
    pub rights: BTreeMap<String, Vec<String>>,
    /// Les droits séparés d'un droit plus large (`was` de la fiche) déjà repris dans `rights`
    /// (`settled`) : après, seul ce qui est réglé compte.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<String>,
    /// Ancien : les sources permises par groupe. Ignoré, vidé au démarrage (`migrate_sources`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, Vec<String>>,
    /// Par espace déclaré.
    pub storage: BTreeMap<String, Space>,
    /// Les serveurs de stockage permis pour les envois (l'écriture).
    pub sends: Vec<String>,
    /// Les serveurs de stockage permis pour la lecture (`[reads]` de sa fiche). Absent (réglages
    /// d'avant les deux listes) : les mêmes que `sends` (`reads()`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reads: Option<Vec<String>>,
    /// Ancien : les destinations du Core qui lui étaient réservées (onglet Accès). La réservation est
    /// maintenant portée par chaque destination ; reportée au démarrage (`dests::migrate`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
}

impl AppConf {
    /// Les serveurs permis pour la lecture : sa liste, sinon (avant les deux listes) celle des envois.
    pub fn reads(&self) -> &[String] {
        self.reads.as_deref().unwrap_or(&self.sends)
    }
}

fn path_of(data_dir: &Path) -> PathBuf {
    data_dir.join("app-config.json")
}

/// Le fichier lu (date, taille, inode : chaque écriture est un nouveau fichier) et son contenu.
/// (`false` : le fichier est là mais illisible).
type Cache = Option<(Option<(SystemTime, u64, u64)>, Arc<BTreeMap<String, AppConf>>, bool)>;
static CACHE: Mutex<Cache> = Mutex::new(None);

/// Tous les réglages (relus quand le fichier change ; le relais les consulte à chaque requête).
pub fn all(data_dir: &Path) -> BTreeMap<String, AppConf> {
    (*shared(data_dir)).clone()
}

/// Les mêmes, sans copie.
pub fn shared(data_dir: &Path) -> Arc<BTreeMap<String, AppConf>> {
    read(data_dir).0
}

/// Et s'ils sont lisibles.
fn read(data_dir: &Path) -> (Arc<BTreeMap<String, AppConf>>, bool) {
    use std::os::unix::fs::MetadataExt;
    let path = path_of(data_dir);
    let stamp = std::fs::metadata(&path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), m.ino()));
    if let Some((was, map, ok)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *was == stamp {
            return (map.clone(), *ok);
        }
    }
    // Lu hors du verrou, gardé sous le tampon d'avant (réécrit entre-temps : relu).
    let found: Option<BTreeMap<String, AppConf>> = strata_core::files::read_json(&path);
    let ok = found.is_some() || stamp.is_none();
    let map = Arc::new(found.unwrap_or_default());
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((stamp, map.clone(), ok));
    (map, ok)
}

/// Les réglages d'une appli. Le fichier illisible : personne ne la voit (sauf les administrateurs),
/// plutôt que tout le monde.
pub fn get(data_dir: &Path, app: &str) -> AppConf {
    let (map, ok) = read(data_dir);
    map.get(app).cloned().unwrap_or_else(|| AppConf { restricted: !ok, ..AppConf::default() })
}

/// Une sortie matérielle (NDI, SDI, ST 2110).
pub fn is_hw(id: &str) -> bool {
    id.starts_with("ndi:") || id.starts_with("sdi:") || id.starts_with("2110:")
}

/// Le plugin à qui cette destination du Core est réservée (`ndi:<id>`, `sdi:<carte>/<n>`,
/// `2110:<flux>` ou l'id d'un flux réseau), comme les vues l'ont toujours donné : `[{id, name}]`.
pub fn holders(s: &crate::state::AppState, id: &str) -> Vec<Value> {
    crate::dests::plugin_of(s, id).map(|p| json!({ "id": p, "name": s.apps.get(&p).map_or(p.clone(), |a| a.manifest.name) })).into_iter().collect()
}

/// Ancien : les destinations réservées dans les réglages du plugin, reportées sur les destinations
/// (`dests::migrate`) puis retirées d'ici.
pub fn clear_outputs(data_dir: &Path, app: &str) -> Result<(), String> {
    edit(data_dir, app, |c| c.outputs.clear())
}

fn save(data_dir: &Path, app: &str, conf: &AppConf) -> Result<(), String> {
    edit(data_dir, app, |c| *c = conf.clone())
}

/// Change les réglages d'une appli : lus et écrits sous un même verrou (deux changements à la fois
/// s'ajoutent, aucun ne se perd). Rien de changé : rien d'écrit.
fn edit(data_dir: &Path, app: &str, f: impl FnOnce(&mut AppConf)) -> Result<(), String> {
    static EDIT: Mutex<()> = Mutex::new(());
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let (map, ok) = read(data_dir);
    if !ok {
        // Écrire par-dessus perdrait les accès de toutes les autres.
        return Err("the apps' settings cannot be read (app-config.json): restore a backup".into());
    }
    let mut map = (*map).clone();
    let old = map.get(app).cloned();
    let mut c = old.clone().unwrap_or_default();
    f(&mut c);
    if old.unwrap_or_default() == c {
        return Ok(());
    }
    map.insert(app.to_string(), c);
    strata_core::files::write_json(&path_of(data_dir), &map, false).map_err(|e| format!("cannot save the apps' settings: {e}"))?;
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(())
}

// ---------- Droits ----------

/// Le droit d'accès d'une rubrique : `<x>.access` (ou `access`), ou nommé « Accès ».
pub fn is_access(r: &RightDecl) -> bool {
    r.id == "access" || r.id.ends_with(".access") || matches!(r.name.trim().to_lowercase().as_str(), "accès" | "access")
}

/// Les rubriques de l'appli (le `group` de ses droits), dans l'ordre de la fiche.
fn rubrics(m: &AppManifest) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for r in &m.rights {
        if !out.contains(&r.group.as_str()) {
            out.push(&r.group);
        }
    }
    out
}

/// L'accès à l'appli entière, dans une appli à plusieurs rubriques : un droit d'accès sans rubrique.
/// Il n'est pas réglé, il suit l'accès du groupe à l'appli.
fn is_app_access(r: &RightDecl) -> bool {
    r.group.is_empty() && is_access(r)
}

/// Un droit repris d'un plus large, tel que `taken` le garde (avec ses origines : le même id repris
/// d'un autre droit plus tard l'est à nouveau).
fn taken_key(r: &RightDecl) -> String {
    format!("{}<{}", r.id, r.was.join("+"))
}

/// Les réglages avec les droits séparés d'un plus large (`was`) donnés aux groupes qui l'avaient.
/// Calculé à chaque lecture tant que les réglages ne sont pas enregistrés ; ensuite `taken` retient
/// ce qui est repris, et un droit retiré depuis ne revient pas.
pub fn settled(m: &AppManifest, conf: &AppConf, groups: &[String]) -> AppConf {
    let mut c = conf.clone();
    let fresh: Vec<&RightDecl> = m.rights.iter().filter(|r| !r.was.is_empty() && !conf.taken.contains(&taken_key(r))).collect();
    if !fresh.is_empty() {
        let defaults: Vec<String> = m.rights.iter().filter(|r| r.default).map(|r| r.id.clone()).collect();
        for g in groups {
            let had = conf.rights.get(g).unwrap_or(&defaults);
            let sees = visible_to(conf, false, std::slice::from_ref(g));
            let more: Vec<String> = fresh
                .iter()
                .filter(|r| !had.contains(&r.id) && r.was.iter().any(|w| if w == "*" { sees } else { had.contains(w) }))
                .map(|r| r.id.clone())
                .collect();
            if !more.is_empty() {
                let list = had.iter().cloned().chain(more).collect();
                c.rights.insert(g.clone(), list);
            }
        }
    }
    c.taken = m.rights.iter().filter(|r| !r.was.is_empty()).map(taken_key).collect();
    c
}

/// Les droits d'une personne dans une appli : tous pour un administrateur ; sinon ceux de ses groupes
/// qui ont accès à l'appli (les droits `default` pour un groupe jamais réglé).
/// - Une seule rubrique : son droit d'accès n'est pas réglé, il suit l'accès du groupe à l'appli.
/// - Plusieurs : le droit d'accès d'une rubrique la commande ; sans lui, le groupe n'en a aucun droit
///   (ils restent réglés, pour quand l'accès revient). Un droit d'accès sans rubrique est celui de
///   l'appli : il suit l'accès du groupe.
pub fn rights_of(m: &AppManifest, conf: &AppConf, admin: bool, groups: &[String]) -> Vec<String> {
    if admin {
        return m.rights.iter().map(|r| r.id.clone()).collect();
    }
    let conf = &settled(m, conf, groups);
    let defaults: Vec<String> = m.rights.iter().filter(|r| r.default).map(|r| r.id.clone()).collect();
    let single = rubrics(m).len() == 1;
    let mut out: Vec<String> = Vec::new();
    for g in groups {
        if !visible_to(conf, false, std::slice::from_ref(g)) {
            continue;
        }
        let given = conf.rights.get(g).unwrap_or(&defaults);
        let has = |r: &RightDecl| (single && is_access(r)) || is_app_access(r) || given.contains(&r.id);
        for r in &m.rights {
            // Plusieurs rubriques : le droit d'accès de la sienne d'abord, s'il y en a un.
            let open = single || is_access(r) || m.rights.iter().filter(|a| a.group == r.group && is_access(a)).all(has);
            if open && has(r) && !out.contains(&r.id) {
                out.push(r.id.clone());
            }
        }
    }
    out.sort();
    out
}

/// L'ancien réglage des sources par groupe est retiré (toutes les applis voient toutes les
/// sources). Une fois, au démarrage.
pub fn migrate_sources(s: &crate::state::AppState) {
    for (app, conf) in all(&s.data_dir) {
        if conf.sources.is_empty() {
            continue;
        }
        if let Err(e) = edit(&s.data_dir, &app, |c| c.sources.clear()) {
            tracing::warn!("{app} : {e}");
        }
    }
}

/// La personne voit-elle l'appli ? (Les administrateurs toujours.)
pub fn visible_to(conf: &AppConf, admin: bool, groups: &[String]) -> bool {
    let open = !conf.restricted && conf.visible.is_empty();
    admin || (open && (groups.is_empty() || groups.iter().any(|g| !conf.denied.contains(g)))) || groups.iter().any(|g| conf.visible.contains(g))
}

/// Ce que devient le réglage d'une appli quand le groupe `group` est créé : ouverte à tous, elle
/// ne lui est pas ouverte ; et il n'a aucun de ses droits par défaut (`default` de la fiche), même
/// quand l'accès lui sera donné.
///
/// `groups` : ceux d'avant, qui gardent ce qu'ils ont (`settled`).
pub fn closed_to(conf: &AppConf, m: &AppManifest, groups: &[String], group: &str) -> AppConf {
    let mut c = settled(m, conf, groups);
    if !c.restricted && c.visible.is_empty() && !c.denied.iter().any(|g| g == group) {
        c.denied.push(group.to_string());
    }
    if !m.rights.is_empty() {
        c.rights.entry(group.to_string()).or_default();
    }
    c
}

/// Un groupe vient d'être créé : il n'a accès à aucune appli (`closed_to`), jusqu'à ce qu'on le lui
/// donne (Accès › Groupes, ou l'onglet Droits de l'appli).
pub fn close_to_new_group(s: &crate::state::AppState, group: &str) {
    let others: Vec<String> = s.groups.list().into_iter().map(|g| g.id).filter(|g| g != group).collect();
    for a in s.apps.list() {
        if let Err(e) = edit(&s.data_dir, &a.manifest.id, |c| *c = closed_to(c, &a.manifest, &others, group)) {
            tracing::warn!("{} : {e}", a.manifest.id);
        }
    }
}

/// Les en-têtes de droits pour l'appli (`X-Strata-Rights`, `X-Strata-Sources`), si elle en déclare.
pub fn headers_for(data_dir: &Path, m: &AppManifest, u: &User) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if m.rights.is_empty() && !m.scopes.sources {
        return out;
    }
    let conf = get(data_dir, &m.id);
    if !m.rights.is_empty() {
        out.push(("x-strata-rights", rights_of(m, &conf, u.admin, &u.groups).join(",")));
    }
    if m.scopes.sources {
        // Toutes les sources, pour toutes les applis.
        out.push(("x-strata-sources", "*".to_string()));
    }
    out
}

// ---------- Stockage ----------

/// Le volume des données du Core (là où vont les espaces sans place choisie).
fn data_mount(data_dir: &Path) -> String {
    crate::disks::mount_of(data_dir)
}

/// Le dossier d'un espace, selon sa place. Un serveur de stockage absent ou qui n'a pas de dossier
/// sur ce serveur ne retombe pas sur le disque local : un chemin où rien ne s'écrit (l'espace est en
/// défaut, `place_fault`). Un montage absent laisse son point de montage vide, à root : rien ne s'y
/// crée non plus.
pub fn folder(data_dir: &Path, app: &str, space: &str, place: &str) -> PathBuf {
    if let Some(id) = place.strip_prefix("server:") {
        return match crate::storage::find(data_dir, id).and_then(|t| t.local_dir()) {
            Some(dir) => dir.join("strata").join(app).join(space),
            None => Path::new("/nonexistent/strata").join(app).join(space),
        };
    } else if !place.is_empty() && place != data_mount(data_dir) {
        return Path::new(place).join("strata").join(app).join(space);
    }
    data_dir.join("app-storage").join(app).join(space)
}

/// Ce qui empêche un espace d'être à sa place : son serveur de stockage effacé, sans dossier sur ce
/// serveur, pas monté (le volume prévu dans `/etc/fstab`, le montage du Core), ou injoignable à la
/// dernière mesure. Ne touche pas au serveur lui-même (un partage réseau figé ne bloque rien) :
/// `/etc/fstab`, `/proc/self/mounts`, le bilan des montages et la dernière mesure de `storehealth`.
pub fn place_fault(data_dir: &Path, place: &str) -> Option<String> {
    let id = place.strip_prefix("server:")?;
    let Some(t) = crate::storage::find(data_dir, id) else { return Some("the storage server was deleted".into()) };
    if let Some(m) = crate::storage::mount_fault(&t) {
        return Some(format!("{}: {m}", t.name));
    }
    let h = crate::storehealth::of(id);
    if h.reachable == Some(false) {
        return Some(format!("{}: {}", t.name, h.error.unwrap_or_else(|| "unreachable".into())));
    }
    None
}

/// Les espaces d'une appli : (déclaration, réglage, dossier).
pub fn spaces(data_dir: &Path, m: &AppManifest) -> Vec<(strata_core::manifest::StorageDecl, Space, PathBuf)> {
    let conf = get(data_dir, &m.id);
    m.storage
        .iter()
        .map(|d| {
            let sp = conf.storage.get(&d.id).cloned().unwrap_or_default();
            let dir = folder(data_dir, &m.id, &d.id, &sp.place);
            (d.clone(), sp, dir)
        })
        .collect()
}

/// `STRATA_STORAGE_LOOPS` pour l'espace `loops`.
pub fn env_name(space: &str) -> String {
    format!("STRATA_STORAGE_{}", space.to_ascii_uppercase().replace('-', "_"))
}

/// Les variables des dossiers, données à l'appli au lancement (ne touche pas aux dossiers).
pub fn storage_env(data_dir: &Path, m: &AppManifest) -> Vec<(String, String)> {
    spaces(data_dir, m).into_iter().map(|(d, _, dir)| (env_name(&d.id), dir.display().to_string())).collect()
}

/// Fait les dossiers d'une appli (avant de la lancer).
pub fn make_folders(data_dir: &Path, m: &AppManifest) {
    for (d, sp, dir) in spaces(data_dir, m) {
        // En défaut : le dossier n'est pas fait (sur un partage pas monté, il le serait sur le
        // disque local).
        if let Some(f) = place_fault(data_dir, &sp.place) {
            tracing::warn!("{} : {} : {f}", m.id, d.id);
        } else if let Err(e) = ensure_folder(&dir) {
            tracing::warn!("{} : {} : {e}", m.id, dir.display());
        }
    }
}

const FOLDERS_REQUEST: &str = "/etc/strata/folders.json";
const FOLDERS_OUTCOME: &str = "/run/strata-folders.json";

/// Le service `strata-folders` (posé par l'installateur) : crée un dossier d'appli sur un volume où
/// le compte du service ne peut pas écrire, et le lui donne.
pub const FOLDERS_UNIT: &str = "[Unit]\n\
Description=Strata: creates the folder of an app on a data volume\n\
\n\
[Service]\n\
Type=oneshot\n\
ExecStart=/usr/lib/strata/strata-media-setup folders-setup\n";

#[derive(Serialize, Deserialize, Default)]
struct FoldersRequest {
    paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct FoldersOutcome {
    ok: bool,
    error: Option<String>,
}

/// Un dossier d'appli acceptable : absolu, sans détour, sous un dossier `strata` ou `app-storage`.
fn folder_ok(p: &Path) -> bool {
    let s = p.to_string_lossy();
    p.is_absolute() && !s.contains("/../") && !s.ends_with("/..") && !s.contains("/./") && (s.contains("/strata/") || s.contains("/app-storage/"))
}

/// Crée le dossier ; s'il est sur un volume où le service ne peut pas écrire, le demande au service root.
pub fn ensure_folder(dir: &Path) -> Result<(), String> {
    if dir.is_dir() && writable(dir) {
        return Ok(());
    }
    if std::fs::create_dir_all(dir).is_ok() && writable(dir) {
        return Ok(());
    }
    if !folder_ok(dir) {
        return Err("not a folder for an app".into());
    }
    if !Path::new("/etc/systemd/system/strata-folders.service").exists() {
        return Err("the service cannot write there: run the installer again (it sets up the service that creates the apps' folders)".into());
    }
    let _ = std::fs::remove_file(FOLDERS_OUTCOME);
    let req = FoldersRequest { paths: vec![dir.display().to_string()] };
    std::fs::write(FOLDERS_REQUEST, serde_json::to_string_pretty(&req).unwrap_or_default()).map_err(|e| format!("cannot write {FOLDERS_REQUEST}: {e}"))?;
    let failed = crate::hardware::clock::run_for("systemctl", &["restart", "strata-folders"], Duration::from_secs(30));
    let outcome: Option<FoldersOutcome> = std::fs::read_to_string(FOLDERS_OUTCOME).ok().and_then(|t| serde_json::from_str(&t).ok());
    match (outcome, failed) {
        (Some(o), _) if o.ok => Ok(()),
        (Some(o), _) => Err(o.error.unwrap_or("the folder could not be created".into())),
        (None, Some(e)) => Err(format!("strata-folders: {e}")),
        (None, None) => Err("strata-folders gave no outcome".into()),
    }
}

/// Le même, sans refaire l'essai d'écriture à chaque demande : le résultat est gardé une minute.
fn ensure_folder_kept(dir: &Path) -> Result<(), String> {
    type Known = HashMap<PathBuf, (Instant, Result<(), String>)>;
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    if let Some((at, r)) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(dir) {
        if at.elapsed() < Duration::from_secs(60) {
            return r.clone();
        }
    }
    let r = ensure_folder(dir);
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(dir.to_path_buf(), (Instant::now(), r.clone()));
    r
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".strata-write-test");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Crée `rel` sous `base` (un volume monté) et donne au service chaque niveau à partir de `strata`
/// (ou `app-storage`). Niveau par niveau, sans suivre aucun lien : le service écrit là, il pourrait
/// y mettre un lien vers /etc et se le faire donner.
fn give_folder(base: &Path, rel: &Path, uid: u32, gid: u32) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let open = |p: &Path| std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(p);
    let mut cur = open(base)?;
    let mut given = false;
    for c in rel.components() {
        let std::path::Component::Normal(name) = c else { return Err(std::io::ErrorKind::InvalidInput.into()) };
        let p = PathBuf::from(format!("/proc/self/fd/{}", cur.as_raw_fd())).join(name);
        match std::fs::create_dir(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        cur = open(&p)?;
        given |= name == "strata" || name == "app-storage";
        if given {
            // Un export NFS peut refuser le changement de compte : l'essai d'écriture le dira.
            let _ = std::os::unix::fs::fchown(&cur, Some(uid), Some(gid));
        }
    }
    Ok(())
}

/// Côté root (`strata-core folders-setup`) : crée les dossiers demandés, au compte du service (le
/// propriétaire de `/etc/strata`), seulement sous un volume de données et un dossier `strata`.
pub fn folders_setup() -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let r: FoldersRequest = std::fs::read_to_string(FOLDERS_REQUEST).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let owner = std::fs::metadata("/etc/strata").map_err(|e| format!("/etc/strata: {e}"))?;
    let (uid, gid) = (owner.uid(), owner.gid());
    let mounts = crate::disks::mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default());
    let mut result = Ok(());
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    for p in &r.paths {
        let path = Path::new(p);
        // Un serveur de stockage monté par le Core (`/mnt/strata/<id>`), ou un volume de données.
        let managed = path
            .strip_prefix(crate::mounts::ROOT)
            .ok()
            .and_then(|r| r.components().next())
            .filter(|id| crate::mounts::is_mounted(&id.as_os_str().to_string_lossy(), &text))
            .map(|id| Path::new(crate::mounts::ROOT).join(id));
        let base = managed.or_else(|| mounts.iter().map(|(m, _, _)| PathBuf::from(m)).filter(|m| path.starts_with(m)).max_by_key(|m| m.as_os_str().len()));
        let Some(base) = base.filter(|_| folder_ok(path)) else {
            result = Err(format!("{p}: not a folder for an app"));
            break;
        };
        if let Err(e) = give_folder(&base, path.strip_prefix(&base).unwrap_or(Path::new("")), uid, gid) {
            result = Err(format!("{p}: {e}"));
            break;
        }
    }
    let o = FoldersOutcome { ok: result.is_ok(), error: result.clone().err() };
    let _ = std::fs::write(FOLDERS_OUTCOME, serde_json::to_string_pretty(&o).unwrap_or_default());
    result
}

/// La taille des dossiers, mesurée en tâche de fond (gardée une minute).
static SIZES: Mutex<Option<HashMap<PathBuf, (Instant, u64)>>> = Mutex::new(None);
static MEASURING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub fn size_of(dir: &Path) -> Option<u64> {
    let known = SIZES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(dir).copied());
    let stale = known.is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(60));
    if stale {
        let mut busy = MEASURING.lock().unwrap_or_else(|e| e.into_inner());
        if !busy.contains(&dir.to_path_buf()) {
            busy.push(dir.to_path_buf());
            let d = dir.to_path_buf();
            std::thread::spawn(move || {
                let n = crate::disks::dir_size(&d);
                SIZES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(d.clone(), (Instant::now(), n));
                MEASURING.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| *x != d);
            });
        }
    }
    known.map(|(_, n)| n)
}

/// Les espaces de toutes les applis, pour Système › Stockage : (appli, nom de l'appli, espace, nom,
/// dossier, volume, octets, limite en octets, place, disque local seulement, place du volume).
pub fn all_spaces(s: &Shared) -> Vec<Value> {
    let mut out = Vec::new();
    for a in s.apps.list() {
        for (d, sp, dir) in spaces(&s.data_dir, &a.manifest) {
            let u = measured(&s.data_dir, &sp.place, &dir);
            out.push(json!({
                "app": a.manifest.id, "appName": a.manifest.name, "icon": a.manifest.icon,
                "space": d.id, "name": d.name, "dir": dir, "mount": u.mount,
                "bytes": u.bytes, "limit": (sp.limit_gb * GB) as u64,
                "place": sp.place, "local": d.local, "total": u.total, "free": u.free, "fault": u.fault,
            }));
        }
    }
    out
}

/// Où est un espace et ce qu'il y prend, mesuré sur son dossier ; en défaut, rien n'est lu là-bas.
struct Measured {
    mount: String,
    total: u64,
    free: u64,
    bytes: Option<u64>,
    fault: Option<String>,
}

fn measured(data_dir: &Path, place: &str, dir: &Path) -> Measured {
    if let Some(fault) = place_fault(data_dir, place) {
        return Measured { mount: String::new(), total: 0, free: 0, bytes: None, fault: Some(fault) };
    }
    // Sur un serveur de stockage : sa dernière mesure (un partage réseau figé ne bloque pas la page).
    if let Some(id) = place.strip_prefix("server:") {
        let h = crate::storehealth::of(id);
        let mount = crate::storage::find(data_dir, id).and_then(|t| t.local_dir()).map(|d| d.display().to_string()).unwrap_or_default();
        return Measured { mount, total: h.total.unwrap_or(0), free: h.free.unwrap_or(0), bytes: size_of(dir), fault: None };
    }
    // Un partage de /etc/fstab figé : dit, sans retenir la page.
    let Ok(space) = crate::disks::space_quick(dir) else {
        return Measured { mount: String::new(), total: 0, free: 0, bytes: None, fault: Some("no answer".into()) };
    };
    let mount = crate::disks::mount_of(dir);
    let (total, free) = space.unwrap_or((0, 0));
    Measured { mount, total, free, bytes: size_of(dir), fault: None }
}

/// Les réglages de stockage de chaque appli qui a des espaces (ceux réglés seulement).
pub fn all_storage(s: &Shared) -> BTreeMap<String, BTreeMap<String, Space>> {
    let confs = shared(&s.data_dir);
    s.apps
        .list()
        .into_iter()
        .filter(|a| !a.manifest.storage.is_empty())
        .map(|a| {
            let mut st = confs.get(&a.manifest.id).map(|c| c.storage.clone()).unwrap_or_default();
            st.retain(|k, _| a.manifest.storage.iter().any(|d| d.id == *k));
            (a.manifest.id.clone(), st)
        })
        .collect()
}

/// Les places qu'on peut donner à un espace : les volumes de ce serveur, et les serveurs de stockage
/// (ceux de type « dossier du serveur » avec leur place libre).
pub fn places(s: &Shared) -> (Vec<Value>, Vec<Value>) {
    let mounts = crate::disks::mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default());
    let data = data_mount(&s.data_dir);
    let volumes = mounts
        .iter()
        .map(|(mnt, dev, fs)| {
            let (total, free) = crate::disks::space_quick(Path::new(mnt)).ok().flatten().unwrap_or((0, 0));
            json!({ "mount": mnt, "device": dev, "fs": fs, "total": total, "free": free, "data": *mnt == data })
        })
        .collect();
    // La place des serveurs : leur dernière mesure (un partage figé ne bloque pas la page). Tous (les
    // envois) ; seuls ceux qui ont un dossier sur ce serveur sont une place (`place` : un dossier du
    // serveur, un montage du Core) ; leur débit d'écriture mesuré dit s'ils tiennent un espace qui
    // écrit sans pause.
    let speeds = crate::storagespeed::all(&s.data_dir);
    let servers = crate::storage::load(&s.data_dir)
        .iter()
        .map(|t| {
            let h = crate::storehealth::of(&t.id);
            let fault = place_fault(&s.data_dir, &format!("server:{}", t.id));
            let write = speeds.get(&t.id).filter(|_| crate::storagespeed::enough(t, speeds.get(&t.id), 0.0).is_ok()).map(|x| x.write);
            json!({ "id": t.id, "name": t.name, "kind": t.kind, "address": t.address(), "total": h.total.unwrap_or(0), "free": h.free.unwrap_or(0), "fault": fault, "write": write, "place": t.local_dir().is_some() })
        })
        .collect();
    (volumes, servers)
}

/// Le détail de l'occupation d'un espace, donné par l'appli (`usage` de l'espace dans sa fiche) :
/// `[{name, bytes}]` ; None : pas de détail (pas déclaré, appli arrêtée, réponse illisible).
fn usage_parts(s: &Shared, a: &Installed, d: &strata_core::manifest::StorageDecl, who: &crate::access::Who) -> Option<Value> {
    let path = d.usage.as_deref().filter(|p| p.starts_with('/'))?;
    if a.manifest.run.is_some() && !s.supervisor.running().contains(&a.manifest.id) {
        return None;
    }
    let url = format!("http://127.0.0.1:{}{}", a.manifest.port, path);
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).http_status_as_error(false).build().into();
    let mut req = agent.get(&url);
    for (k, v) in who.headers() {
        req = req.header(k, v);
    }
    let mut res = req.call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let v: Value = serde_json::from_slice(&res.body_mut().read_to_vec().ok()?).ok()?;
    let parts: Vec<Value> = v["parts"]
        .as_array()?
        .iter()
        .filter_map(|p| Some(json!({ "name": p["name"].as_str()?.chars().take(40).collect::<String>(), "bytes": p["bytes"].as_u64()? })))
        .take(12)
        .collect();
    Some(json!(parts))
}

// ---------- Ce que voit l'appli ----------

/// Tout ce que le Core règle pour l'appli, tel qu'elle le lit.
pub fn runtime(s: &Shared, a: &Installed) -> Value {
    let m = &a.manifest;
    let conf = get(&s.data_dir, &m.id);
    let storage: serde_json::Map<String, Value> = spaces(&s.data_dir, m)
        .into_iter()
        .map(|(d, sp, dir)| {
            // Une appli lancée à part n'est pas passée par le lancement : ses dossiers sont faits ici.
            let fault = place_fault(&s.data_dir, &sp.place);
            if fault.is_none() {
                if let Err(e) = ensure_folder_kept(&dir) {
                    tracing::warn!("{} : {} : {e}", m.id, dir.display());
                }
            }
            // Plein (`alerts`, seuil d'arrêt) : elle n'y écrit plus (`full` de sa fiche).
            let full = s.alerts.is_full(&m.id, &d.id);
            (d.id.clone(), json!({ "dir": dir, "limit": (sp.limit_gb * GB) as u64, "local": d.local, "place": sp.place, "fault": fault, "full": full }))
        })
        .collect();
    let targets = crate::storage::load(&s.data_dir);
    let sends: Vec<Value> = if m.sends.is_some() {
        conf.sends
            .iter()
            .filter_map(|id| targets.iter().find(|t| t.id == *id))
            .map(|t| json!({ "id": t.id, "name": t.name, "kind": t.kind, "address": t.address(), "health": crate::storehealth::of(&t.id) }))
            .collect()
    } else {
        Vec::new()
    };
    // Les serveurs où elle lit (`[reads]`), à part de ceux où elle envoie.
    let reads: Vec<Value> = if m.reads.is_some() {
        conf.reads()
            .iter()
            .filter_map(|id| targets.iter().find(|t| t.id == *id))
            .map(|t| json!({ "id": t.id, "name": t.name, "kind": t.kind, "address": t.address(), "health": crate::storehealth::of(&t.id) }))
            .collect()
    } else {
        Vec::new()
    };
    json!({
        "app": m.id,
        "storage": storage,
        "sends": sends,
        "reads": reads,
        "visible": conf.visible,
        "restricted": conf.restricted,
        "denied": conf.denied,
        "rights": m.rights.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
        "grants": s.groups.list().iter().map(|g| (g.id.clone(), json!(rights_of(m, &conf, false, std::slice::from_ref(&g.id))))).collect::<serde_json::Map<_, _>>(),
        // Vide : toutes les sources (plus de liste par appli).
        "appSources": Vec::<String>::new(),
        "guard": crate::appguard::status(s),
        // Les profils de fichiers (Production › Profils), avec leur extension et leurs arguments ffmpeg.
        "profiles": crate::profiles::for_apps(&s.data_dir),
        // Son contrôle et son API (`[control]`, `[api]` de sa fiche) : la clé, chaque protocole, les
        // périphériques qui lui sont donnés. Absent : elle n'en déclare pas.
        "control": crate::control::runtime(s, m),
        // Ses besoins d'IA (`[[ai]]` de sa fiche) : le modèle choisi pour chacun, ses fichiers, sa carte.
        "ai": crate::ai::runtime(&s.data_dir, m),
    })
}

// ---------- API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/apps/{id}/runtime", routing::get(runtime_api))
        .route("/api/apps/{id}/conf", routing::get(conf_api).put(put_conf))
        .route("/api/disks/spaces", routing::put(put_spaces))
        .route("/api/apps/{id}/settings", routing::get(settings_get).put(settings_put))
}

fn app_of(s: &Shared, id: &str) -> ApiResult<Installed> {
    s.apps.get(id).ok_or((StatusCode::NOT_FOUND, "no such app".into()))
}

/// Pour l'appli elle-même (depuis la machine) ou un administrateur.
async fn runtime_api(
    State(s): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    MaybeUser(user): MaybeUser,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    if !(guard::this_machine(peer, &headers) || user.is_some_and(|u| u.admin)) {
        return Err((StatusCode::FORBIDDEN, "only the apps of this server".into()));
    }
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    Ok(Json(blocking(move || runtime(&s2, &a)).await?))
}

/// Les réglages de l'appli et ce qu'il faut pour les montrer (Réglages › une appli).
async fn conf_api(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    let who = crate::access::Who::of(&s, &me);
    let out = blocking(move || {
        let m = &a.manifest;
        let groups: Vec<String> = s2.groups.list().into_iter().map(|g| g.id).collect();
        let mut conf = settled(m, &get(&s2.data_dir, &m.id), &groups);
        // Les deux listes, toujours (une liste de lecture pas encore réglée : celle des envois).
        conf.reads = Some(conf.reads().to_vec());
        let (volumes, servers) = places(&s2);
        let spaces: Vec<Value> = spaces(&s2.data_dir, m)
            .into_iter()
            .map(|(d, sp, dir)| {
                let u = measured(&s2.data_dir, &sp.place, &dir);
                let parts = if u.fault.is_none() { usage_parts(&s2, &a, &d, &who) } else { None };
                json!({ "decl": d, "conf": sp, "dir": dir, "mount": u.mount, "bytes": u.bytes, "total": u.total, "free": u.free, "parts": parts, "fault": u.fault })
            })
            .collect();
        json!({
            "manifest": m,
            "conf": conf,
            "spaces": spaces,
            "volumes": volumes,
            "servers": servers,
            "thresholds": crate::alerts::thresholds(&s2),
            "groups": s2.groups.list().iter().map(|g| json!({ "id": g.id, "name": g.name })).collect::<Vec<_>>(),
            // Les sources reçues du serveur (droits par source, réglages de type `sources`).
            "sources": crate::sources::sources(&s2).iter().filter(|x| x.way == "in" && x.enabled).map(|x| json!({ "key": x.key, "label": x.label, "kind": x.kind })).collect::<Vec<_>>(),
        })
    })
    .await?;
    Ok(Json(out))
}

async fn put_conf(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(mut b): Json<AppConf>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let a = app_of(&s, &id)?;
    let s2 = s.clone();
    let who = me.username.clone();
    let restart = blocking(move || -> Result<bool, String> {
        // Sans liste de lecture (une page d'avant les deux listes) : celle gardée.
        if b.reads.is_none() {
            b.reads = get(&s2.data_dir, &a.manifest.id).reads;
        }
        clean(&s2, &a.manifest, &mut b)?;
        store(&s2, &a.manifest, &b, &who)
    })
    .await?
    .map_err(bad)?;
    let restarted = relaunch(&s, if restart { vec![id] } else { Vec::new() }).await;
    crate::access::changed(&s);
    Ok(Json(json!({ "ok": true, "restarted": !restarted.is_empty() })))
}

/// Enregistre des réglages déjà vérifiés (`clean`) ; vrai si un dossier change de place (ses
/// nouveaux dossiers existent avant que l'appli les reçoive).
fn store(s: &Shared, m: &AppManifest, b: &AppConf, who: &str) -> Result<bool, String> {
    let old = get(&s.data_dir, &m.id);
    let mut moved = false;
    for d in &m.storage {
        let sp = b.storage.get(&d.id).cloned().unwrap_or_default();
        let was = old.storage.get(&d.id).cloned().unwrap_or_default();
        let dir = folder(&s.data_dir, &m.id, &d.id, &sp.place);
        if folder(&s.data_dir, &m.id, &d.id, &was.place) != dir {
            ensure_folder(&dir)?;
            moved = true;
        }
    }
    save(&s.data_dir, &m.id, b)?;
    tracing::info!("{} : réglages changés par {who}", m.id);
    Ok(moved)
}

/// Un dossier qui change : l'appli est relancée pour le recevoir. Rend celles relancées.
async fn relaunch(s: &Shared, ids: Vec<String>) -> Vec<String> {
    let running = s.supervisor.running();
    let ids: Vec<String> = ids.into_iter().filter(|id| running.contains(id)).collect();
    for id in &ids {
        s.supervisor.stop(id).await;
    }
    if !ids.is_empty() {
        crate::apps::reconcile(s).await;
    }
    ids
}

/// Système › Stockage : la place et la limite des espaces de plusieurs applis d'un coup
/// (`{"storage": {<appli>: {<espace>: {place, limitGb}}}}`). Les applis absentes ne changent pas ;
/// tout est vérifié avant d'écrire quoi que ce soit.
#[derive(Deserialize)]
struct SpacesPut {
    storage: BTreeMap<String, BTreeMap<String, Space>>,
}

async fn put_spaces(State(s): State<Shared>, CurrentUser(me): CurrentUser, Json(b): Json<SpacesPut>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let s2 = s.clone();
    let who = me.username.clone();
    let moved = blocking(move || -> Result<Vec<String>, String> {
        let mut next = Vec::new();
        for (id, storage) in b.storage {
            let a = s2.apps.get(&id).ok_or_else(|| format!("{id}: no such app"))?;
            let old = get(&s2.data_dir, &id);
            let mut conf = AppConf { storage, ..old.clone() };
            clean(&s2, &a.manifest, &mut conf)?;
            if conf != old {
                next.push((a, conf));
            }
        }
        let mut moved = Vec::new();
        for (a, conf) in next {
            if store(&s2, &a.manifest, &conf, &who)? {
                moved.push(a.manifest.id.clone());
            }
        }
        Ok(moved)
    })
    .await?
    .map_err(bad)?;
    let restarted = relaunch(&s, moved).await;
    crate::access::changed(&s);
    // Les pages des applis (Réglages › une appli › Fichiers) relisent leurs espaces.
    s.revs.bump("apps");
    Ok(Json(json!({ "ok": true, "restarted": restarted })))
}

/// Garde ce que la fiche déclare ; vérifie les places et les limites.
fn clean(s: &Shared, m: &AppManifest, b: &mut AppConf) -> Result<(), String> {
    let groups: Vec<String> = s.groups.list().into_iter().map(|g| g.id).collect();
    b.visible.retain(|g| groups.contains(g));
    b.denied.retain(|g| groups.contains(g));
    // Une liste de groupes (ou personne) : ceux qui n'y sont pas ne la voient pas, `denied` ne sert plus.
    if b.restricted || !b.visible.is_empty() {
        b.denied.clear();
    }
    b.rights.retain(|g, _| groups.contains(g));
    // Avant de retirer les droits que la fiche n'a plus : ce qui en vient est donné.
    *b = settled(m, b, &groups);
    for list in b.rights.values_mut() {
        list.retain(|r| m.rights.iter().any(|d| d.id == *r));
        list.sort();
        list.dedup();
    }
    b.sources.clear();
    b.storage.retain(|k, _| m.storage.iter().any(|d| d.id == *k));
    let mounts = crate::disks::mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default());
    let targets = crate::storage::load(&s.data_dir);
    let speeds = crate::storagespeed::all(&s.data_dir);
    let old = get(&s.data_dir, &m.id);
    for d in &m.storage {
        let Some(sp) = b.storage.get_mut(&d.id) else { continue };
        let was = old.storage.get(&d.id).map(|x| x.place.as_str()).unwrap_or("");
        if !sp.limit_gb.is_finite() || sp.limit_gb < 0.0 {
            sp.limit_gb = 0.0;
        }
        sp.limit_gb = sp.limit_gb.round().min(1e6);
        if let Some(id) = sp.place.strip_prefix("server:") {
            // Une nouvelle place : prête maintenant (une place déjà donnée reste, même en défaut).
            let new = sp.place != was;
            let fault = if new { place_fault(&s.data_dir, &sp.place) } else { None };
            server_place(d, targets.iter().find(|t| t.id == id), speeds.get(id), fault, new)?;
        } else if !sp.place.is_empty() && !mounts.iter().any(|(mnt, _, _)| *mnt == sp.place) {
            return Err(format!("{}: not a data volume of this server", d.name));
        }
        if sp.limit_gb > 0.0 {
            let dir = folder(&s.data_dir, &m.id, &d.id, &sp.place);
            let at = if sp.place.is_empty() { dir.clone() } else { PathBuf::from(&sp.place) };
            // Un serveur de stockage : sa dernière mesure (un partage figé ne bloque pas).
            let total = if place_fault(&s.data_dir, &sp.place).is_some() {
                None
            } else if let Some(id) = sp.place.strip_prefix("server:") {
                crate::storehealth::of(id).total
            } else {
                crate::disks::space_quick(&at).ok().flatten().map(|(t, _)| t)
            };
            if let Some(total) = total {
                if sp.limit_gb * GB > total as f64 {
                    return Err(format!("{}: the limit is more than the volume holds", d.name));
                }
            }
        }
    }
    if m.sends.is_none() {
        b.sends.clear();
    }
    // Les destinations se réservent dans chacune (`dests`), plus ici.
    b.outputs.clear();
    b.sends.retain(|id| targets.iter().any(|t| t.id == *id));
    b.sends.sort();
    b.sends.dedup();
    if m.reads.is_none() {
        b.reads = None;
    } else if let Some(r) = b.reads.as_mut() {
        r.retain(|id| targets.iter().any(|t| t.id == *id));
        r.sort();
        r.dedup();
    }
    Ok(())
}

/// Un espace sur un serveur de stockage (`server:<id>`) : un serveur qui a un dossier sur ce serveur
/// (un dossier du serveur, un partage SMB ou un export NFS monté par le Core), prêt s'il est choisi
/// maintenant (`fault`) ; pour un espace qui écrit sans pause (`local`), un débit d'écriture mesuré
/// (par ce dossier) d'au moins ce que l'appli demande. SFTP, FTP, WebDAV : pour les envois seulement.
fn server_place(
    d: &strata_core::manifest::StorageDecl,
    t: Option<&crate::storage::Target>,
    speed: Option<&crate::storagespeed::Speed>,
    fault: Option<String>,
    new: bool,
) -> Result<(), String> {
    let Some(t) = t.filter(|t| t.local_dir().is_some()) else {
        return Err(format!("{}: only a storage server mounted on this server", d.name));
    };
    if !new {
        return Ok(());
    }
    if let Some(f) = fault {
        return Err(format!("{}: {f}", d.name));
    }
    if d.local {
        crate::storagespeed::enough(t, speed, d.needed_rate()).map_err(|e| format!("{}: {e}", d.name))?;
    }
    Ok(())
}

/// Dit à l'appli que ses réglages ont changé (`POST <port>/strata/changed`, sans attendre).
pub fn notify(s: &crate::state::AppState, id: &str) {
    let Some(a) = s.apps.get(id) else { return };
    if !s.supervisor.running().contains(&id.to_string()) && a.manifest.run.is_some() {
        return;
    }
    let port = a.manifest.port;
    std::thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).http_status_as_error(false).build().into();
        let _ = agent.post(&format!("http://127.0.0.1:{port}/strata/changed")).send_empty();
    });
}

// ---------- Réglages propres à l'appli ----------

/// Relaie vers l'appli (`settings` de sa fiche), avec l'identité de l'administrateur.
fn ask_app(a: &Installed, who: &crate::access::Who, body: Option<Value>) -> Result<(u16, Value), String> {
    let path = a.manifest.settings.clone().ok_or("this app has no settings of its own")?;
    let url = format!("http://127.0.0.1:{}{}", a.manifest.port, path);
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).http_status_as_error(false).build().into();
    let headers = who.headers();
    let res = match body {
        None => {
            let mut req = agent.get(&url);
            for (k, v) in &headers {
                req = req.header(*k, v);
            }
            req.call()
        }
        Some(b) => {
            let mut req = agent.put(&url).header("content-type", "application/json");
            for (k, v) in &headers {
                req = req.header(*k, v);
            }
            req.send(serde_json::to_vec(&b).unwrap_or_default().as_slice())
        }
    };
    let mut res = res.map_err(|_| "the app does not answer".to_string())?;
    let status = res.status().as_u16();
    let v: Value = res.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
    Ok((status, v))
}

/// Les réglages de l'appli, tels qu'elle les donne (pour voir quels profils elle a choisis).
pub fn ask_settings(a: &Installed, who: &crate::access::Who) -> Result<(u16, Value), String> {
    ask_app(a, who, None)
}

/// Les réglages propres d'une appli, pour une personne (les champs `profile` avec la liste des profils
/// de leur type). Bloquant : aussi pour le maître qui les demande (Exploitation › Postes).
pub fn read_settings(s: &Shared, id: &str, who: &crate::access::Who) -> ApiResult<Value> {
    let a = app_of(s, id)?;
    let (status, mut v) = ask_app(&a, who, None).map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    if status >= 400 {
        return Err((StatusCode::BAD_GATEWAY, v["error"].as_str().unwrap_or("the app refused").to_string()));
    }
    crate::profiles::expand_fields(&mut v, &crate::profiles::load(&s.data_dir));
    s.stations.learn(id, &v);
    Ok(v)
}

/// Enregistre des réglages propres d'une appli (`{"values": {...}}`), pour une personne. Bloquant.
pub fn write_settings(s: &Shared, id: &str, who: &crate::access::Who, body: Value) -> ApiResult<Value> {
    let a = app_of(s, id)?;
    let (status, v) = ask_app(&a, who, Some(body)).map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    if status >= 400 {
        let msg = v["error"].as_str().unwrap_or("the app refused these settings").to_string();
        return Err((StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), msg));
    }
    tracing::info!("{id} : ses propres réglages changés par {}", who.username);
    s.stations.learn(id, &v);
    Ok(v)
}

async fn settings_get(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = crate::access::Who::of(&s, &me);
    let s2 = s.clone();
    Ok(Json(blocking(move || read_settings(&s2, &id, &who)).await??))
}

async fn settings_put(State(s): State<Shared>, CurrentUser(me): CurrentUser, UrlPath(id): UrlPath<String>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    require(me.admin)?;
    let who = crate::access::Who::of(&s, &me);
    let s2 = s.clone();
    Ok(Json(blocking(move || write_settings(&s2, &id, &who, b)).await??))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_settings_close_the_apps() {
        let d = std::env::temp_dir().join(format!("strata-appconf-{}", strata_core::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(visible_to(&get(&d, "air"), false, &["g".into()]), "never set: open");
        std::fs::write(d.join("app-config.json"), "{ not json").unwrap();
        assert!(!visible_to(&get(&d, "air"), false, &["g".into()]) && visible_to(&get(&d, "air"), true, &[]));
        assert!(save(&d, "air", &AppConf::default()).is_err(), "the others' access would be lost");
        assert!(d.join("app-config.json.bad").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_is_given_without_following_links() {
        use std::os::unix::fs::MetadataExt;
        let d = std::env::temp_dir().join(format!("strata-give-{}", strata_core::new_id()));
        std::fs::create_dir_all(d.join("vol/strata")).unwrap();
        std::fs::create_dir_all(d.join("etc")).unwrap();
        let me = std::fs::metadata(&d).unwrap();
        give_folder(&d.join("vol"), Path::new("strata/air/media"), me.uid(), me.gid()).unwrap();
        assert!(d.join("vol/strata/air/media").is_dir());
        std::os::unix::fs::symlink(d.join("etc"), d.join("vol/strata/evil")).unwrap();
        assert!(give_folder(&d.join("vol"), Path::new("strata/evil/x"), me.uid(), me.gid()).is_err());
        assert!(!d.join("etc/x").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn reads_follow_sends_until_set() {
        // Des réglages d'avant les deux listes : la lecture reprend les envois.
        let old: AppConf = serde_json::from_value(json!({ "sends": ["nas", "mam"] })).unwrap();
        assert_eq!(old.reads, None);
        assert_eq!(old.reads(), ["nas", "mam"]);
        assert!(serde_json::to_value(&old).unwrap().get("reads").is_none());
        // Réglée à part : chacune la sienne, même vide.
        let new: AppConf = serde_json::from_value(json!({ "sends": ["nas"], "reads": [] })).unwrap();
        assert!(new.reads().is_empty());
        assert_eq!(new.sends, ["nas"]);
        let both: AppConf = serde_json::from_value(json!({ "sends": ["san"], "reads": ["nas", "mam"] })).unwrap();
        assert_eq!(both.reads(), ["nas", "mam"]);
        assert_eq!(serde_json::to_value(&both).unwrap()["reads"], json!(["nas", "mam"]));
    }

    fn manifest() -> AppManifest {
        AppManifest::parse(
            "id = \"livecut\"\nname = \"LiveCut\"\nversion = \"0.1.0\"\nport = 8101\n[requires]\ncore = \">=0.1\"\n\
             [[rights]]\nid = \"view\"\nname = \"Voir\"\ndefault = true\n[[rights]]\nid = \"clips.create\"\nname = \"Créer\"\n[scopes]\nsources = true\n",
            "t",
        )
        .unwrap()
    }

    #[test]
    fn rights_by_group() {
        let m = manifest();
        let mut conf = AppConf::default();
        // Jamais réglé : les droits par défaut.
        assert_eq!(rights_of(&m, &conf, false, &["g1".into()]), vec!["view"]);
        assert_eq!(rights_of(&m, &conf, true, &[]), vec!["view", "clips.create"]);
        assert!(rights_of(&m, &conf, false, &[]).is_empty(), "no group, no right");
        conf.rights.insert("g1".into(), vec!["clips.create".into(), "gone".into()]);
        conf.rights.insert("g2".into(), vec![]);
        assert_eq!(rights_of(&m, &conf, false, &["g1".into()]), vec!["clips.create"]);
        assert!(rights_of(&m, &conf, false, &["g2".into()]).is_empty());
        assert_eq!(rights_of(&m, &conf, false, &["g1".into(), "g3".into()]), vec!["clips.create", "view"]);
    }

    fn parse(rights: &[(&str, &str, &str, bool)]) -> AppManifest {
        let mut t = String::from("id = \"tt\"\nname = \"T\"\nversion = \"0.1.0\"\nport = 8101\n[requires]\ncore = \">=0.1\"\n");
        for (id, group, name, default) in rights {
            t += &format!("[[rights]]\nid = \"{id}\"\ngroup = \"{group}\"\nname = \"{name}\"\ndefault = {default}\n");
        }
        AppManifest::parse(&t, "t").unwrap()
    }

    #[test]
    fn single_rubric_access_follows_the_app() {
        let m = parse(&[("call.access", "Call", "Accès", true), ("call.talk", "Call", "Parler", false)]);
        let mut conf = AppConf::default();
        // Jamais réglé, même retiré : l'accès suit celui du groupe à l'appli.
        conf.rights.insert("g1".into(), vec!["call.talk".into()]);
        assert_eq!(rights_of(&m, &conf, false, &["g1".into()]), vec!["call.access", "call.talk"]);
        conf.rights.insert("g2".into(), vec![]);
        assert_eq!(rights_of(&m, &conf, false, &["g2".into()]), vec!["call.access"]);
        // Un groupe sans accès à l'appli : aucun droit, l'accès non plus.
        conf.visible = vec!["g2".into()];
        conf.restricted = true;
        assert!(rights_of(&m, &conf, false, &["g1".into()]).is_empty());
        assert_eq!(rights_of(&m, &conf, false, &["g1".into(), "g2".into()]), vec!["call.access"]);
        conf.visible.clear();
        assert!(rights_of(&m, &conf, false, &["g2".into()]).is_empty(), "admins only");
        // Nommé « Accès » sans finir par `.access`.
        let m = parse(&[("enter", "X", "Accès", false), ("x.do", "X", "Faire", false)]);
        assert_eq!(rights_of(&m, &AppConf::default(), false, &["g1".into()]), vec!["enter"]);
    }

    #[test]
    fn several_rubrics_access_commands_its_rubric() {
        let m = parse(&[
            ("cut.access", "Extraction", "Accès", true),
            ("cut.view", "Extraction", "Regarder", true),
            ("cut.make", "Extraction", "Faire", false),
            ("clips.access", "Clips", "Accès", true),
            ("clips.view", "Clips", "Voir", true),
            ("control.slots.own", "Control Room", "Programmer", false),
        ]);
        let mut conf = AppConf::default();
        assert_eq!(rights_of(&m, &conf, false, &["g1".into()]), vec!["clips.access", "clips.view", "cut.access", "cut.view"]);
        // L'accès d'une rubrique coupé : ses droits ne valent plus (gardés dans le réglage).
        conf.rights.insert("g1".into(), vec!["cut.view".into(), "cut.make".into(), "clips.access".into(), "control.slots.own".into()]);
        assert_eq!(rights_of(&m, &conf, false, &["g1".into()]), vec!["clips.access", "control.slots.own"]);
        // Réglé groupe par groupe : l'accès d'un autre groupe n'ouvre pas les droits de celui-ci.
        conf.rights.insert("g2".into(), vec!["cut.access".into()]);
        assert_eq!(rights_of(&m, &conf, false, &["g1".into(), "g2".into()]), vec!["clips.access", "control.slots.own", "cut.access"]);
        conf.rights.insert("g2".into(), vec!["cut.access".into(), "cut.make".into()]);
        assert!(rights_of(&m, &conf, false, &["g2".into()]).contains(&"cut.make".to_string()));
        // L'accès d'une rubrique n'est jamais implicite.
        conf.rights.insert("g3".into(), vec![]);
        assert!(rights_of(&m, &conf, false, &["g3".into()]).is_empty());
        assert_eq!(rights_of(&m, &conf, true, &[]).len(), 6);
    }

    #[test]
    fn a_new_group_has_no_access_and_no_right() {
        let m = parse(&[("cut.access", "Extraction", "Accès", true), ("cut.make", "Extraction", "Créer des clips", true)]);
        let open = AppConf::default();
        let old = vec!["g1".to_string()];
        let c = closed_to(&open, &m, &old, "g9");
        assert!(!visible_to(&c, false, &["g9".into()]), "not open to the new group");
        assert!(visible_to(&c, false, &["g1".into()]), "still open to the other groups");
        assert!(visible_to(&c, false, &[]), "and to the accounts without group");
        assert!(visible_to(&c, false, &["g9".into(), "g1".into()]), "a member of another group too");
        assert!(rights_of(&m, &c, false, &["g9".into()]).is_empty());
        // Ouvert ensuite au groupe : l'accès seul, aucun autre droit par défaut.
        let mut given = c.clone();
        given.denied.clear();
        assert_eq!(rights_of(&m, &given, false, &["g9".into()]), vec!["cut.access"]);
        assert_eq!(rights_of(&m, &given, false, &["g1".into()]), vec!["cut.access", "cut.make"], "the others keep the defaults");
        // Une appli réservée à des groupes : le nouveau n'y est pas, rien à retenir de plus.
        let shut = AppConf { visible: vec!["g1".into()], restricted: true, ..AppConf::default() };
        let c = closed_to(&shut, &m, &old, "g9");
        assert!(c.denied.is_empty() && !visible_to(&c, false, &["g9".into()]));
        // Sans droits déclarés : rien d'écrit pour eux.
        let bare = parse(&[]);
        assert!(closed_to(&open, &bare, &old, "g9").rights.is_empty());
        // Deux fois : pareil.
        assert_eq!(closed_to(&closed_to(&open, &m, &old, "g9"), &m, &old, "g9"), closed_to(&open, &m, &old, "g9"));
    }

    /// Un droit large séparé en plusieurs : les groupes gardent ce qu'ils pouvaient faire, et ce qu'on
    /// leur retire ensuite ne revient pas.
    #[test]
    fn a_split_right_keeps_what_the_groups_had() {
        let head = "id = \"tt\"\nname = \"T\"\nversion = \"0.1.0\"\nport = 8101\n[requires]\ncore = \">=0.1\"\n";
        let new = AppManifest::parse(
            &format!(
                "{head}[[rights]]\nid = \"s.access\"\nname = \"Accès\"\ndefault = true\n\
                 [[rights]]\nid = \"s.play\"\ngroup = \"Antenne\"\nname = \"Lancer\"\n\
                 [[rights]]\nid = \"s.lib\"\ngroup = \"Sons\"\nname = \"Importer\"\nwas = [\"s.edit\"]\n\
                 [[rights]]\nid = \"s.lib.delete\"\ngroup = \"Sons\"\nname = \"Supprimer\"\nwas = [\"s.edit\", \"s.admin\"]\n\
                 [[rights]]\nid = \"s.log\"\ngroup = \"Sons\"\nname = \"Journal\"\nwas = [\"*\"]\n"
            ),
            "t",
        )
        .unwrap();
        let groups: Vec<String> = ["edit", "play", "shut", "unset"].map(String::from).to_vec();
        let mut conf = AppConf { denied: vec!["shut".into()], ..AppConf::default() };
        conf.rights.insert("edit".into(), vec!["s.access".into(), "s.edit".into()]);
        conf.rights.insert("play".into(), vec!["s.play".into()]);
        conf.rights.insert("shut".into(), vec!["s.edit".into()]);
        let of = |c: &AppConf, g: &str| rights_of(&new, c, false, &[g.to_string()]);
        // Avant tout enregistrement ; l'accès sans rubrique suit celui de l'appli.
        assert_eq!(of(&conf, "edit"), vec!["s.access", "s.lib", "s.lib.delete", "s.log"]);
        assert_eq!(of(&conf, "play"), vec!["s.access", "s.log", "s.play"]);
        assert_eq!(of(&conf, "unset"), vec!["s.access", "s.log"]);
        assert!(of(&conf, "shut").is_empty());
        // Enregistré : pareil, et un groupe fermé ne reçoit pas ce qui était ouvert à tous.
        let mut c = settled(&new, &conf, &groups);
        assert_eq!(c.taken.len(), 3);
        for g in ["edit", "play", "unset"] {
            assert_eq!(of(&c, g), of(&conf, g), "{g}");
        }
        assert!(!c.rights["shut"].contains(&"s.log".to_string()) && c.rights["shut"].contains(&"s.lib".to_string()));
        // Retiré ensuite : ne revient pas, même avec l'ancien droit encore dans la liste.
        c.rights.insert("edit".into(), vec!["s.edit".into(), "s.lib".into()]);
        assert_eq!(of(&c, "edit"), vec!["s.access", "s.lib"]);
        assert_eq!(settled(&new, &c, &groups), c);
        // Un nouveau groupe n'a rien, les autres gardent tout.
        let n = closed_to(&conf, &new, &groups, "g9");
        assert_eq!(of(&n, "edit"), of(&conf, "edit"));
        let mut n = n;
        n.denied.clear();
        assert_eq!(of(&n, "g9"), vec!["s.access"]);
        assert!(AppManifest::parse(&format!("{head}[[rights]]\nid = \"a\"\nname = \"A\"\nwas = [\"B c\"]\n"), "t").is_err());
    }

    #[test]
    fn visibility() {
        let mut conf = AppConf::default();
        assert!(visible_to(&conf, false, &[]));
        conf.visible = vec!["g1".into()];
        assert!(visible_to(&conf, false, &["g1".into()]));
        assert!(!visible_to(&conf, false, &["g2".into()]));
        assert!(visible_to(&conf, true, &[]));
        // Aucun groupe coché : seuls les administrateurs.
        conf.visible.clear();
        conf.restricted = true;
        assert!(!visible_to(&conf, false, &["g1".into()]));
        assert!(!visible_to(&conf, false, &[]));
        assert!(visible_to(&conf, true, &[]));
    }

    #[test]
    fn a_space_goes_on_a_storage_server_mounted_here_and_fast_enough() {
        use crate::storage::Target;
        use crate::storagespeed::Speed;
        let m = AppManifest::parse(
            "id = \"livecut\"\nname = \"LiveCut\"\nversion = \"0.1.0\"\nport = 8101\n[requires]\ncore = \">=0.1\"\n\
             [[storage]]\nid = \"loops\"\nname = \"Enregistrements\"\nlocal = true\nrate = 150\n[[storage]]\nid = \"clips\"\nname = \"Clips\"\n",
            "t",
        )
        .unwrap();
        let (loops, clips) = (&m.storage[0], &m.storage[1]);
        let nfs =
            Target { id: "ab12".into(), name: "NAS".into(), kind: "nfs".into(), host: "nas".into(), path: "/v".into(), mount: true, ..Default::default() };
        let smb = Target { id: "cd34".into(), name: "Partage".into(), kind: "smb".into(), host: "nas".into(), share: "m".into(), ..Default::default() };
        let sftp = Target { id: "ef56".into(), name: "SFTP".into(), kind: "sftp".into(), host: "h".into(), ..Default::default() };
        let fast = Speed { write: 400.0, read: 400.0, bytes: 1, at: 1, direct: true, path: "/mnt/strata/ab12".into() };
        let slow = Speed { write: 110.0, ..fast.clone() };
        // SFTP, FTP, WebDAV, un partage SMB pas monté : jamais une place.
        for t in [&sftp, &smb] {
            assert!(server_place(clips, Some(t), None, None, true).unwrap_err().contains("only a storage server mounted on this server"));
        }
        assert!(server_place(clips, None, None, None, false).is_err(), "deleted");
        // Monté : une place, prête si elle est choisie maintenant.
        assert!(server_place(clips, Some(&nfs), None, None, true).is_ok());
        assert!(server_place(clips, Some(&nfs), None, Some("NAS: not mounted".into()), true).unwrap_err().contains("not mounted"));
        assert!(server_place(clips, Some(&nfs), None, Some("NAS: not mounted".into()), false).is_ok(), "kept, even at fault");
        // Écrit sans pause : un débit mesuré d'au moins ce que la fiche demande (150 Mo/s).
        assert!(server_place(loops, Some(&nfs), None, None, true).unwrap_err().contains("write speed not measured"));
        assert!(server_place(loops, Some(&nfs), Some(&slow), None, true).unwrap_err().contains("110 MB/s written, 150 MB/s needed"));
        assert!(server_place(loops, Some(&nfs), Some(&fast), None, true).is_ok());
        let mounted = Target { mount: true, ..smb.clone() };
        let at_smb = Speed { path: "/mnt/strata/cd34".into(), ..fast.clone() };
        assert!(server_place(loops, Some(&mounted), Some(&at_smb), None, true).is_ok());
        assert_eq!(folder(Path::new("/d"), "livecut", "loops", "server:x"), PathBuf::from("/nonexistent/strata/livecut/loops"));
    }

    #[test]
    fn folders() {
        let d = Path::new("/var/lib/strata");
        assert_eq!(folder(d, "livecut", "clips", ""), PathBuf::from("/var/lib/strata/app-storage/livecut/clips"));
        assert_eq!(folder(d, "livecut", "clips", "/srv/media"), PathBuf::from("/srv/media/strata/livecut/clips"));
        assert_eq!(env_name("raw-loops"), "STRATA_STORAGE_RAW_LOOPS");
        assert!(folder_ok(Path::new("/srv/media/strata/livecut/clips")));
        assert!(!folder_ok(Path::new("/srv/media/strata/../etc")));
        assert!(!folder_ok(Path::new("/etc/passwd")));
    }
}
