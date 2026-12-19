//! Les réglages du serveur (`config.json`). Chaque champ a une valeur par défaut : un fichier ancien,
//! incomplet ou absent donne un serveur qui démarre.
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, path::Path};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerConfig {
    /// Le nom d'usage du serveur, vu par les utilisateurs (« Régie A »).
    pub name: String,
    /// Son nom DNS (« strata01.regie.exemple.fr ») : le cockpit y répond, chaque appli à son
    /// sous-domaine (`livecut.strata01.regie.exemple.fr`).
    pub dns_name: String,
    /// L'adresse d'écoute (sinon `--bind`, sinon 0.0.0.0:8080).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind: Option<SocketAddr>,
    /// Les origines autorisées à envoyer des modifications avec le cookie (CSRF).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trusted_origins: Vec<String>,
    pub timezone: String,
    /// Le HTTPS : aucun, fait par Strata, de l'entreprise, ou fait par un relais devant le Core.
    pub https: HttpsConfig,
    /// La connexion par l'annuaire de l'entreprise (OpenID Connect).
    pub sso: crate::sso::SsoConfig,
    /// Les mises à jour du Core et des applis.
    pub updates: UpdatesConfig,
    /// Membre d'un cockpit : l'adresse de ce Core donnée au maître (avec son port s'il en a un).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_url: Option<String>,
}

/// Le dépôt des releases du Core.
pub const CORE_REPO: &str = "DamienP2/Strata-Core";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatesConfig {
    /// Chercher les mises à jour chaque jour (sans les installer).
    pub daily: bool,
    /// Le dépôt GitHub des releases du Core.
    pub core_repo: String,
    /// Le pilote NVIDIA et le noyau mis à jour seuls, à un créneau (puis le redémarrage).
    pub system: crate::sysupdate::Schedule,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        UpdatesConfig { daily: true, core_repo: CORE_REPO.into(), system: Default::default() }
    }
}

/// D'où vient le HTTPS.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum HttpsMode {
    /// Aucun : HTTP seulement.
    #[default]
    Off,
    /// Un certificat fait par Strata, signé par l'autorité de ce serveur (à installer une fois sur
    /// chaque poste).
    Strata,
    /// Le certificat de l'entreprise, importé.
    Company,
    /// Un relais devant le Core fait le HTTPS ; le Core reste en HTTP, ses adresses en `https://`.
    Proxy,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct HttpsConfig {
    pub mode: HttpsMode,
    /// Le port HTTPS du Core (Strata, entreprise).
    pub port: u16,
}

impl Default for HttpsConfig {
    fn default() -> Self {
        HttpsConfig { mode: HttpsMode::Off, port: 443 }
    }
}

impl HttpsConfig {
    /// Le Core écoute-t-il lui-même en HTTPS ?
    pub fn served(&self) -> bool {
        matches!(self.mode, HttpsMode::Strata | HttpsMode::Company)
    }
}

/// Le nom de la machine (« strata01 »).
pub fn hostname() -> String {
    gethostname::gethostname().to_string_lossy().split('.').next().unwrap_or("strata").to_lowercase()
}

impl Default for ServerConfig {
    fn default() -> Self {
        let host = hostname();
        ServerConfig {
            name: host.clone(),
            dns_name: format!("{host}.local"),
            bind: None,
            trusted_origins: Vec::new(),
            timezone: "Europe/Paris".into(),
            https: HttpsConfig::default(),
            updates: UpdatesConfig::default(),
            member_url: None,
            sso: crate::sso::SsoConfig::default(),
        }
    }
}

impl ServerConfig {
    /// Lit `config.json` ; absent, l'écrit avec les valeurs par défaut.
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("config.json");
        if let Some(c) = strata_core::files::read_json::<ServerConfig>(&path) {
            return c.normalized();
        }
        let c = ServerConfig::default();
        if !path.exists() {
            if let Err(e) = c.save(data_dir) {
                tracing::warn!("impossible d'écrire {} : {e}", path.display());
            }
        }
        c
    }

    /// Enregistre `config.json` (privé : il garde le secret du SSO).
    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        strata_core::files::write_json(&data_dir.join("config.json"), self, true)
    }

    /// `https` ou `http` : le début des adresses du cockpit et des applis.
    pub fn scheme(&self) -> &'static str {
        if self.https.mode == HttpsMode::Off {
            "http"
        } else {
            "https"
        }
    }

    /// L'adresse de retour à donner au fournisseur d'identité.
    pub fn sso_redirect_uri(&self) -> String {
        format!("{}://{}/api/auth/sso/callback", self.scheme(), self.dns_name)
    }

    pub(crate) fn normalized(mut self) -> Self {
        self.sso.normalize();
        self.name = self.name.trim().to_string();
        self.dns_name = self.dns_name.trim().trim_end_matches('.').to_lowercase();
        if self.name.is_empty() {
            self.name = hostname();
        }
        if self.dns_name.is_empty() {
            self.dns_name = format!("{}.local", hostname());
        }
        if crate::install::parse_repo(&self.updates.core_repo).is_err() {
            self.updates.core_repo = CORE_REPO.into();
        }
        if self.https.port == 0 {
            self.https.port = 443;
        }
        self
    }

    /// L'adresse d'une appli : `https://livecut.strata01.regie.exemple.fr/`.
    pub fn app_url(&self, id: &str) -> String {
        format!("{}://{id}.{}/", self.scheme(), self.dns_name)
    }

    /// L'adresse d'une appli vue depuis une requête arrivée par `host` : avec son port s'il en a un
    /// (`http://livecut.strata01.local:8080/`), pour un Core qui n'écoute pas sur 80 ou 443. Arrivé
    /// par une adresse IP (ou un nom qui n'est pas celui du serveur) : le port de l'appli sur
    /// cette adresse (`http://10.0.0.20:18101/`), sans DNS (voir appports.rs).
    pub fn app_url_at(&self, id: &str, app_port: u16, host: Option<&str>) -> String {
        if let (Some(name), Some(port)) = (self.by_address(host), ip_port(app_port)) {
            return format!("{}://{}:{port}/", self.scheme(), bracket(&name));
        }
        match host_port(host) {
            Some(port) => format!("{}://{id}.{}:{port}/", self.scheme(), self.dns_name),
            None => self.app_url(id),
        }
    }

    /// Arrivé par un nom qui n'est ni celui du serveur ni l'un de ses sous-domaines (une adresse
    /// IP, un nom court) : ce nom, sans le port. Les sous-domaines des applis n'y existent sans
    /// doute pas.
    pub fn by_address(&self, host: Option<&str>) -> Option<String> {
        let name = host_name(host?).to_ascii_lowercase();
        let dns = self.dns_name.to_ascii_lowercase();
        if name.is_empty() || (!dns.is_empty() && (name == dns || name.ends_with(&format!(".{dns}")))) {
            return None;
        }
        Some(name)
    }

    /// L'adresse du cockpit pour qui arrive par `host` sur le port d'une appli : la même adresse,
    /// au port du cockpit (`core_port`).
    pub fn core_url_by_address(&self, name: &str, core_port: u16) -> String {
        let port = if matches!((self.scheme(), core_port), ("http", 80) | ("https", 443)) { String::new() } else { format!(":{core_port}") };
        format!("{}://{}{port}/", self.scheme(), bracket(name))
    }

    /// L'adresse du cockpit vue depuis une requête arrivée par `host`.
    /// L'adresse de ce Core telle que le navigateur l'a jointe : par son adresse IP (ou un nom court)
    /// quand c'est ainsi qu'il est arrivé (les noms ne se résolvent peut-être pas), sinon par son nom.
    pub fn core_url_by(&self, host: Option<&str>) -> String {
        match (self.by_address(host), host_port(host)) {
            (Some(name), Some(port)) => format!("{}://{}:{port}/", self.scheme(), bracket(&name)),
            (Some(name), None) => format!("{}://{}/", self.scheme(), bracket(&name)),
            _ => self.core_url_at(host),
        }
    }

    pub fn core_url_at(&self, host: Option<&str>) -> String {
        match host_port(host) {
            Some(port) => format!("{}://{}:{port}/", self.scheme(), self.dns_name),
            None => format!("{}://{}/", self.scheme(), self.dns_name),
        }
    }

    /// Où revenir après la connexion : un chemin du cockpit (`/reglages`), ou l'adresse d'une appli de
    /// ce serveur (`https://livecut.strata01.local/…`) ; autre chose : le cockpit.
    pub fn safe_return(&self, next: Option<&str>) -> String {
        let Some(n) = next else { return "/".into() };
        if n.starts_with('/') {
            return crate::sso::safe_next(Some(n));
        }
        let clean = !n.contains('\\') && !n.chars().any(|c| c.is_control() || c.is_whitespace());
        let host = n.strip_prefix("https://").or_else(|| n.strip_prefix("http://")).map(|r| r.split(['/', '?', '#']).next().unwrap_or(""));
        let ok = clean && host.is_some_and(|h| !h.contains('@') && crate::relay::app_of_host(&self.dns_name, h).is_some());
        if ok {
            n.to_string()
        } else {
            "/".into()
        }
    }

    /// Le domaine du cookie de session quand la requête arrive par le nom du serveur ou un de ses
    /// sous-domaines : la session vaut alors pour toutes les applis. Par adresse IP ou localhost : aucun.
    pub fn cookie_domain(&self, host: Option<&str>) -> Option<String> {
        let host = host?.split(':').next()?.to_lowercase();
        let base = &self.dns_name;
        (host == *base || host.ends_with(&format!(".{base}"))).then(|| base.clone())
    }
}

/// Le port d'un `Host` (`strata01.local:8080` → 8080), sauf 80 et 443.
/// L'écart entre le port interne d'une appli et celui où le Core la sert par adresse IP.
pub const IP_PORT_OFFSET: u16 = 10_000;

/// Le port d'une appli par adresse IP (port interne + 10 000), s'il existe.
pub fn ip_port(app_port: u16) -> Option<u16> {
    app_port.checked_add(IP_PORT_OFFSET)
}

/// `10.0.0.5:8080` → `10.0.0.5` ; `[fe80::1]:8080` → `fe80::1`.
fn host_name(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    }
}

/// Une adresse IPv6 entre crochets dans une URL.
fn bracket(name: &str) -> String {
    if name.contains(':') {
        format!("[{name}]")
    } else {
        name.to_string()
    }
}

fn host_port(host: Option<&str>) -> Option<u16> {
    let host = host?;
    if host.ends_with(']') {
        return None;
    }
    let port: u16 = host.rsplit_once(':')?.1.parse().ok()?;
    (port != 80 && port != 443).then_some(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_cookie_domain() {
        let c =
            ServerConfig { dns_name: "strata01.regie.exemple.fr".into(), https: HttpsConfig { mode: HttpsMode::Proxy, port: 443 }, ..ServerConfig::default() };
        assert_eq!(c.app_url("livecut"), "https://livecut.strata01.regie.exemple.fr/");
        assert_eq!(c.cookie_domain(Some("strata01.regie.exemple.fr")).as_deref(), Some("strata01.regie.exemple.fr"));
        assert_eq!(c.cookie_domain(Some("livecut.strata01.regie.exemple.fr:443")).as_deref(), Some("strata01.regie.exemple.fr"));
        assert_eq!(c.cookie_domain(Some("10.0.0.20:8080")), None);
        assert_eq!(c.cookie_domain(Some("evilstrata01.regie.exemple.fr")), None);
        assert_eq!(c.cookie_domain(None), None);
        assert_eq!(c.app_url_at("livecut", 8101, Some("strata01.regie.exemple.fr:8080")), "https://livecut.strata01.regie.exemple.fr:8080/");
        assert_eq!(c.app_url_at("livecut", 8101, Some("strata01.regie.exemple.fr:443")), "https://livecut.strata01.regie.exemple.fr/");
        assert_eq!(c.app_url_at("livecut", 8101, Some("probe.strata01.regie.exemple.fr")), "https://livecut.strata01.regie.exemple.fr/");
        // Par adresse IP, ou un nom court : le port de l'appli sur cette adresse.
        assert_eq!(c.app_url_at("livecut", 8101, Some("10.0.0.20:8080")), "https://10.0.0.20:18101/");
        assert_eq!(c.app_url_at("livecut", 8101, Some("[::1]")), "https://[::1]:18101/");
        assert_eq!(c.app_url_at("livecut", 8101, Some("strata01")), "https://strata01:18101/");
        assert_eq!(c.app_url_at("livecut", 60000, Some("10.0.0.20")), "https://livecut.strata01.regie.exemple.fr/");
        assert_eq!(c.core_url_by_address("10.0.0.20", 8080), "https://10.0.0.20:8080/");
        assert_eq!(c.core_url_by_address("10.0.0.20", 443), "https://10.0.0.20/");
        assert_eq!(c.core_url_at(Some("livecut.strata01.regie.exemple.fr:8090")), "https://strata01.regie.exemple.fr:8090/");
        let app = "https://livecut.strata01.regie.exemple.fr:8090/rushes?x=1";
        assert_eq!(c.safe_return(Some(app)), app);
        assert_eq!(c.safe_return(Some("/reglages")), "/reglages");
        assert_eq!(c.safe_return(Some("https://evil.com/")), "/");
        assert_eq!(c.safe_return(Some("https://livecut.strata01.regie.exemple.fr.evil.com/")), "/");
        assert_eq!(c.safe_return(Some("https://user@livecut.strata01.regie.exemple.fr/")), "/");
        assert_eq!(c.safe_return(Some("javascript:alert(1)")), "/");
        assert_eq!(c.safe_return(None), "/");
    }

    #[test]
    fn incomplete_file() {
        let c: ServerConfig = serde_json::from_str(r#"{"name":"  Régie A ","dnsName":"Strata01.Local.","https":{"mode":"strata"}}"#).unwrap();
        let c = c.normalized();
        assert_eq!(c.name, "Régie A");
        assert_eq!(c.dns_name, "strata01.local");
        assert_eq!((c.scheme(), c.https.port), ("https", 443));
        assert_eq!(ServerConfig::default().scheme(), "http");
        assert_eq!(c.timezone, "Europe/Paris");
    }
}
