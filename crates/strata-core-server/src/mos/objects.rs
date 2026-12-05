//! Les objets MOS des applis (`[mos]` de leur fiche) : lus chez chaque appli en marche
//! (`GET http://127.0.0.1:<port><objects>`), puis donnés à la rédaction (`mosListAll`, `mosObj`).
use serde::Deserialize;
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
    #[serde(rename = "mosExternalMetadata")]
    pub metadata: Vec<AppMetadata>,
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

/// Un contenu de `mosPayload` qui se lit comme du XML : tel quel ; sinon, en texte.
fn payload(p: &str) -> String {
    if roxmltree::Document::parse(&format!("<mosPayload>{p}</mosPayload>")).is_ok() {
        p.to_string()
    } else {
        esc(p)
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
        "<objType>{typ}</objType><objTB>{}</objTB><objRev>1</objRev><objDur>{}</objDur><status>NEW</status><objAir>READY</objAir><createdBy>Strata</createdBy><created>{}</created><description>{}</description>",
        o.obj_tb.unwrap_or(25).max(1),
        o.obj_dur.unwrap_or(0),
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
