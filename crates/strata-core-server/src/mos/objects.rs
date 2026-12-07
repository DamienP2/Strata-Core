//! Les objets MOS des applis (`[mos]` de leur fiche) : lus chez chaque appli en marche
//! (`GET http://127.0.0.1:<port><objects>`), puis donnés à la rédaction (`mosListAll`, `mosObj`).
use serde::{Deserialize, Serialize};
use std::time::Duration;

use super::proto::{esc, mos_time};

/// Un objet tel que l'appli le décrit.
#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct AppObject {
    #[serde(rename = "objID")]
    pub obj_id: String,
    #[serde(rename = "objSlug")]
    pub obj_slug: String,
    #[serde(rename = "objGroup")]
    pub obj_group: Option<String>,
    #[serde(rename = "objType")]
    pub obj_type: Option<String>,
    /// La base de temps des durées (images par seconde) ; 25 par défaut.
    #[serde(rename = "objTB")]
    pub obj_tb: Option<u32>,
    #[serde(rename = "objDur")]
    pub obj_dur: Option<u64>,
    pub description: Option<String>,
    /// Ce qui se lit dans une page (MP4, avec son) : une adresse, ou un chemin chez l'appli.
    pub proxy: Option<String>,
    /// Son image (JPEG) : une adresse, ou un chemin chez l'appli.
    pub thumb: Option<String>,
    /// `false` : une place réservée, pas encore remplie (`objAir` NOT READY).
    pub ready: Option<bool>,
    #[serde(rename = "mosExternalMetadata")]
    pub metadata: Vec<AppMetadata>,
}

/// Ce que la rédaction demande à une appli : une place à réserver (`new`), à changer (`update`) ou
/// à retirer (`delete`).
#[derive(Serialize, Debug, Clone, Default, PartialEq)]
pub struct Ask {
    pub op: String,
    #[serde(rename = "objID")]
    pub obj_id: String,
    #[serde(rename = "objSlug")]
    pub obj_slug: String,
    #[serde(rename = "objGroup")]
    pub obj_group: String,
    #[serde(rename = "objType")]
    pub obj_type: String,
    #[serde(rename = "objTB")]
    pub obj_tb: u32,
    #[serde(rename = "objDur")]
    pub obj_dur: u64,
    pub description: String,
    #[serde(rename = "createdBy")]
    pub created_by: String,
    /// L'appli demandée (« » : la première qui réserve des places).
    #[serde(skip)]
    pub connector: String,
}

/// Demande une place à une appli (`POST`) : l'objet qu'elle a fait, ou pourquoi elle refuse.
pub fn ask(port: u16, path: &str, a: &Ask) -> Result<AppObject, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).http_status_as_error(false).build().into();
    let mut res = agent
        .post(&format!("http://127.0.0.1:{port}{path}"))
        .header("Content-Type", "application/json")
        .send(serde_json::to_string(a).unwrap_or_default())
        .map_err(|e| e.to_string())?;
    let ok = res.status().is_success();
    let body = res.body_mut().with_config().limit(1024 * 1024).read_to_string().unwrap_or_default();
    if !ok {
        return Err(body.chars().take(200).collect());
    }
    let o: AppObject = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    if o.obj_id.trim().is_empty() && a.op != "delete" {
        return Err("no object".into());
    }
    Ok(o)
}

#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct AppMetadata {
    #[serde(rename = "mosSchema")]
    pub schema: String,
    /// Le XML intérieur de `<mosPayload>`.
    #[serde(rename = "mosPayload")]
    pub payload: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Answer {
    objects: Vec<AppObject>,
}

/// Un canal d'une appli (une sortie, un enregistreur, un programme) : ce qu'une régie se réserve.
#[derive(Deserialize, serde::Serialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Channel {
    pub id: String,
    pub name: String,
    /// `player`, `recorder`, `graphics`, `output`… (« » : selon le type de l'appli).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Channels {
    channels: Vec<Channel>,
}

/// Les canaux d'une appli (« » : aucune adresse), vides si elle ne répond pas.
pub fn fetch_channels(port: u16, path: &str) -> Vec<Channel> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).http_status_as_error(false).build().into();
    let Ok(mut res) = agent.get(&format!("http://127.0.0.1:{port}{path}")).call() else { return Vec::new() };
    if !res.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = res.body_mut().with_config().limit(1024 * 1024).read_to_vec() else { return Vec::new() };
    let mut c = serde_json::from_slice::<Channels>(&body).map(|c| c.channels).unwrap_or_default();
    c.retain(|c| !c.id.trim().is_empty());
    c.truncate(200);
    c
}

/// Les objets d'une appli, ou `None` si elle ne répond pas (ou pas en JSON).
pub fn fetch(port: u16, path: &str) -> Option<Vec<AppObject>> {
    if path.is_empty() {
        return Some(Vec::new());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).http_status_as_error(false).build().into();
    let mut res = agent.get(&format!("http://127.0.0.1:{port}{path}")).call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body = res.body_mut().with_config().limit(16 * 1024 * 1024).read_to_vec().ok()?;
    let a: Answer = serde_json::from_slice(&body).ok()?;
    Some(a.objects.into_iter().filter(|o| !o.obj_id.trim().is_empty()).collect())
}

/// La clé que l'appli donne pour son plugin HTML5 (`GET <key>`, JSON `{"key": "…"}`), lu par une
/// rédaction d'un autre serveur sans session ; `None` si elle ne répond pas.
pub fn fetch_key(port: u16, path: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Key {
        key: String,
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).http_status_as_error(false).build().into();
    let mut res = agent.get(&format!("http://127.0.0.1:{port}{path}")).call().ok()?;
    if !res.status().is_success() {
        return None;
    }
    let body = res.body_mut().with_config().limit(64 * 1024).read_to_vec().ok()?;
    let k = serde_json::from_slice::<Key>(&body).ok()?.key;
    // Glissée dans une adresse : rien qui la coupe.
    (!k.is_empty() && k.len() <= 256 && k.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~".contains(c))).then_some(k)
}

/// Un contenu de `mosPayload` qui se lit comme du XML : tel quel ; sinon, en texte.
fn payload(p: &str) -> String {
    if roxmltree::Document::parse(&format!("<mosPayload>{p}</mosPayload>")).is_ok() {
        p.to_string()
    } else {
        esc(p)
    }
}

/// `<objPaths>` : ce qui se lit (MP4) et l'image (JPEG).
fn paths(o: &AppObject) -> String {
    let one = |p: &Option<String>, tech: &str| {
        p.as_deref().filter(|p| !p.is_empty()).map(|p| format!("<objProxyPath techDescription=\"{tech}\">{}</objProxyPath>", esc(p))).unwrap_or_default()
    };
    let inner = one(&o.proxy, "MP4") + &one(&o.thumb, "JPEG");
    if inner.is_empty() {
        String::new()
    } else {
        format!("<objPaths>{inner}</objPaths>")
    }
}

/// `<mosObj>` d'un objet.
pub fn mos_obj(o: &AppObject) -> String {
    let typ =
        o.obj_type.as_deref().map(str::to_ascii_uppercase).filter(|t| matches!(t.as_str(), "STILL" | "AUDIO" | "VIDEO")).unwrap_or_else(|| "STILL".into());
    let mut out = format!("<mosObj><objID>{}</objID><objSlug>{}</objSlug>", esc(&o.obj_id), esc(&o.obj_slug));
    if let Some(g) = o.obj_group.as_deref().filter(|g| !g.is_empty()) {
        out.push_str(&format!("<objGroup>{}</objGroup>", esc(g)));
    }
    out.push_str(&format!(
        "<objType>{typ}</objType><objTB>{}</objTB><objRev>1</objRev><objDur>{}</objDur><status>NEW</status><objAir>{}</objAir>{}<createdBy>Strata</createdBy><created>{}</created><description>{}</description>",
        o.obj_tb.unwrap_or(25).max(1),
        o.obj_dur.unwrap_or(0),
        if o.ready == Some(false) { "NOT READY" } else { "READY" },
        paths(o),
        mos_time(),
        esc(o.description.as_deref().unwrap_or(""))
    ));
    for m in &o.metadata {
        out.push_str(&format!(
            "<mosExternalMetadata><mosScope>PLAYLIST</mosScope><mosSchema>{}</mosSchema><mosPayload>{}</mosPayload></mosExternalMetadata>",
            esc(&m.schema),
            payload(&m.payload)
        ));
    }
    out.push_str("</mosObj>");
    out
}

/// `<mosListAll>` des objets.
pub fn list_all(objects: &[AppObject]) -> String {
    let mut out = String::from("<mosListAll>");
    for o in objects {
        out.push_str(&mos_obj(o));
    }
    out.push_str("</mosListAll>");
    out
}

/// Le schéma où se cherchent les objets (`generalSearch` : nom, groupe, description, objID).
pub const SEARCH_SCHEMA: &str = "urn:strata:mos:search";
/// Les objets rendus au plus par une recherche.
const MAX_LIST: usize = 1000;

/// Une recherche (`mosReqObjList`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Query {
    pub username: String,
    pub query_id: String,
    /// À partir de 1.
    pub start: usize,
    /// 0 : jusqu'au bout (1000 au plus).
    pub end: usize,
    pub general: String,
}

/// `<mosObjList>` : les objets dont le nom, le groupe, la description ou l'objID contiennent tous
/// les mots cherchés, de `start` à `end`.
pub fn obj_list(q: &Query, objects: &[AppObject]) -> String {
    let words: Vec<String> = q.general.split_whitespace().map(str::to_lowercase).collect();
    let found: Vec<&AppObject> = objects
        .iter()
        .filter(|o| {
            let hay = format!("{} {} {} {}", o.obj_slug, o.obj_group.as_deref().unwrap_or(""), o.description.as_deref().unwrap_or(""), o.obj_id).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    let start = q.start.max(1);
    let end = if q.end == 0 { start + MAX_LIST - 1 } else { q.end.min(start + MAX_LIST - 1) };
    let page: Vec<&AppObject> = found.iter().skip(start - 1).take(end.saturating_sub(start) + 1).copied().collect();
    let (first, last) = if page.is_empty() { (0, 0) } else { (start, start + page.len() - 1) };
    let mut out = format!(
        "<mosObjList username=\"{}\"><queryID>{}</queryID><listReturnStart>{first}</listReturnStart><listReturnEnd>{last}</listReturnEnd><listReturnTotal>{}</listReturnTotal>",
        esc(&q.username),
        esc(&q.query_id),
        found.len()
    );
    if page.is_empty() {
        out.push_str("<listReturnStatus>no object found</listReturnStatus>");
    }
    out.push_str("<list>");
    for o in page {
        out.push_str(&mos_obj(o));
    }
    out.push_str("</list></mosObjList>");
    out
}

/// `<mosListSearchableSchema>` : la recherche générale, dans les noms et descriptions.
pub fn searchable_schema(username: &str) -> String {
    format!("<mosListSearchableSchema username=\"{}\"><mosSchema>{SEARCH_SCHEMA}</mosSchema></mosListSearchableSchema>", esc(username))
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"objects":[
        {"objID":"graphics/demo/lt","objSlug":"Demo — Lower third","objGroup":"Demo","objType":"still","objDur":125,
         "description":"Fields: name, title",
         "mosExternalMetadata":[{"mosSchema":"https://stratagraphics.io/mos/v1","mosPayload":"<strata project=\"demo\" template=\"lt\"/>"}]},
        {"objID":"x2","objSlug":"Bad payload","mosExternalMetadata":[{"mosSchema":"s","mosPayload":"<open> & broken"}]},
        {"objSlug":"no id"}
    ]}"#;

    #[test]
    fn objects_to_xml() {
        let a: Answer = serde_json::from_str(JSON).unwrap();
        let objs = &a.objects;
        let x = list_all(&objs[..2]);
        let doc = roxmltree::Document::parse(&x).expect("valid XML");
        let first = doc.root_element().children().find(|c| c.has_tag_name("mosObj")).unwrap();
        assert_eq!(super::super::proto::text(first, "objID"), "graphics/demo/lt");
        assert_eq!(super::super::proto::text(first, "objType"), "STILL");
        assert_eq!(super::super::proto::text(first, "objGroup"), "Demo");
        assert_eq!(super::super::proto::text(first, "objDur"), "125");
        assert!(x.contains("<mosPayload><strata project=\"demo\" template=\"lt\"/></mosPayload>"), "payload inserted raw");
        assert!(x.contains("<mosPayload>&lt;open&gt; &amp; broken</mosPayload>"), "a broken payload is escaped");
        assert!(!mos_obj(&objs[1]).contains("<objGroup>"));
        assert!(!x.contains("<objPaths>") && x.contains("<objAir>READY</objAir>"));
        let o = AppObject {
            obj_id: "livecut:p1".into(),
            proxy: Some("/api/clips/c1/download?inline=1".into()),
            thumb: Some("/t.jpg".into()),
            ready: Some(false),
            ..AppObject::default()
        };
        let x = mos_obj(&o);
        assert!(x.contains("<objAir>NOT READY</objAir><objPaths><objProxyPath techDescription=\"MP4\">/api/clips/c1/download?inline=1</objProxyPath><objProxyPath techDescription=\"JPEG\">/t.jpg</objProxyPath></objPaths>"), "{x}");
        roxmltree::Document::parse(&x).expect("valid XML");
    }

    /// Une appli de test : un petit serveur HTTP qui répond une fois.
    fn fake_app(status: &str, body: &'static str) -> u16 {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let status = status.to_string();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = l.accept() {
                let mut buf = [0u8; 4096];
                let _ = c.read(&mut buf);
                let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        port
    }

    #[test]
    fn fetches_an_apps_objects() {
        let port = fake_app("200 OK", JSON);
        let objs = fetch(port, "/strata/mos/objects").expect("answers");
        assert_eq!(objs.len(), 2, "the object without an id is left out");
        assert_eq!(objs[0].metadata[0].schema, "https://stratagraphics.io/mos/v1");
        assert!(fetch(fake_app("404 Not Found", "{}"), "/x").is_none());
        assert!(fetch(fake_app("200 OK", "not json"), "/x").is_none());
        // Personne n'écoute.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(fetch(free, "/x").is_none());
    }
}
