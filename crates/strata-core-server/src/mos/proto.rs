//! Le protocole MOS 2.8.5 : le codage des messages (UCS-2 / UTF-16, UTF-8), leur découpage, le
//! modèle générique des conducteurs (running orders) et ce qu'on répond. Repris de Strata
//! Graphics, sans rien de propre à une appli : l'élément `<item>` complet est gardé tel quel.
use serde::{Deserialize, Serialize};

// ---------- Le modèle ----------

/// Un bloc `mosExternalMetadata` d'un élément : son schéma et le XML intérieur de `mosPayload`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    pub schema: String,
    pub payload: String,
}

/// Un élément (`<item>`) d'un sujet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MosItem {
    pub id: String,
    pub slug: String,
    /// Le MOS ID de l'appareil qui le joue (le nôtre, ou un autre : serveur vidéo…).
    pub mos_id: String,
    pub obj_id: String,
    /// Où la rédaction le joue (`itemChannel`), renvoyé avec son état.
    pub channel: String,
    #[serde(rename = "abstract")]
    pub abstract_: String,
    pub metadata: Vec<Metadata>,
    /// Ses points d'entrée et de durée choisis par la rédaction (`itemEdStart`, `itemEdDur`), en
    /// `timeBase`-ièmes de seconde (0 : l'objet entier).
    #[serde(skip_serializing_if = "is_zero")]
    pub ed_start: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub ed_dur: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub time_base: u64,
    /// L'élément `<item>` complet, tel que reçu : l'appli y lit ce qu'elle veut.
    pub xml: String,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Un sujet (`<story>`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Story {
    pub id: String,
    pub slug: String,
    pub items: Vec<MosItem>,
}

/// Un conducteur (`roCreate`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunningOrder {
    pub id: String,
    pub slug: String,
    pub stories: Vec<Story>,
    /// Dernière modification (ms Unix).
    pub updated: i64,
    /// Le sujet à l'antenne (`roCtrl` EXECUTE ; vide : aucun).
    pub air: String,
    /// Prêt pour l'antenne (`roReadyToAir`).
    pub ready: bool,
    /// La régie qui le produit (« » : aucune), dite par la rédaction.
    pub room: String,
    /// Les canaux de cette régie, par appli (`graphics` → `["pgm-a"]`).
    pub channels: std::collections::BTreeMap<String, Vec<String>>,
}

/// Le schéma du bloc `mosExternalMetadata` d'un conducteur qui nomme sa régie et ses canaux :
/// `<room name="Régie A"><channel connector="graphics" id="pgm-a"/></room>`.
pub const ROOM_SCHEMA: &str = "urn:strata:room";

/// La régie d'un conducteur et ses canaux par appli (`roCreate`, `roReplace`, `roMetadataReplace`).
pub fn parse_room(n: roxmltree::Node) -> (String, std::collections::BTreeMap<String, Vec<String>>) {
    let mut channels = std::collections::BTreeMap::<String, Vec<String>>::new();
    let room = n
        .children()
        .filter(|c| c.has_tag_name("mosExternalMetadata") && text(*c, "mosSchema") == ROOM_SCHEMA)
        .find_map(|m| child(m, "mosPayload").and_then(|p| child(p, "room")));
    let Some(room) = room else { return (String::new(), channels) };
    for c in room.children().filter(|c| c.has_tag_name("channel")) {
        if let (Some(app), Some(id)) = (c.attribute("connector"), c.attribute("id")) {
            channels.entry(app.to_string()).or_default().push(id.to_string());
        }
    }
    (room.attribute("name").unwrap_or_default().to_string(), channels)
}

impl RunningOrder {
    pub fn items(&self) -> usize {
        self.stories.iter().map(|s| s.items.len()).sum()
    }
}

pub fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

pub fn text(n: roxmltree::Node, name: &str) -> String {
    child(n, name).map(|c| all_text(c).trim().to_string()).unwrap_or_default()
}

/// Le texte d'un élément et de ses enfants.
fn all_text(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect()
}

/// Le XML d'un nœud tel qu'il est dans le message.
fn source<'i>(n: roxmltree::Node<'_, 'i>) -> &'i str {
    &n.document().input_text()[n.range()]
}

/// Le XML intérieur d'un élément (entre ses deux balises ; « » pour `<e/>`).
fn inner<'i>(n: roxmltree::Node<'_, 'i>) -> &'i str {
    let input = n.document().input_text();
    let all = n.range();
    // La fin de la balise ouvrante : le `>` après le dernier attribut (une valeur peut en contenir).
    let from = n.attributes().map(|a| a.range().end).max().unwrap_or(all.start).max(all.start);
    let Some(gt) = input[from..all.end].find('>') else { return "" };
    let open = from + gt + 1;
    if input[..open].ends_with("/>") {
        return "";
    }
    let close = input[open..all.end].rfind("</").map_or(open, |i| open + i);
    &input[open..close]
}

pub fn parse_item(n: roxmltree::Node) -> MosItem {
    MosItem {
        id: text(n, "itemID"),
        slug: text(n, "itemSlug"),
        mos_id: text(n, "mosID"),
        obj_id: text(n, "objID"),
        channel: text(n, "itemChannel"),
        abstract_: text(n, "mosAbstract"),
        metadata: n
            .children()
            .filter(|c| c.has_tag_name("mosExternalMetadata"))
            .map(|m| Metadata { schema: text(m, "mosSchema"), payload: child(m, "mosPayload").map(|p| inner(p).to_string()).unwrap_or_default() })
            .collect(),
        ed_start: text(n, "itemEdStart").parse().unwrap_or(0),
        ed_dur: text(n, "itemEdDur").parse().unwrap_or(0),
        time_base: Some(text(n, "itemTimeBase")).filter(|t| !t.is_empty()).unwrap_or_else(|| text(n, "objTB")).parse().unwrap_or(0),
        xml: source(n).to_string(),
    }
}

pub const CONNECTOR_SCHEMA: &str = "urn:strata:connector";

/// `mosObjCreate`, ou `mosReqObjAction` (NEW, UPDATE, DELETE) : ce que la rédaction demande.
pub fn parse_ask(n: roxmltree::Node) -> super::objects::Ask {
    let op = match n.attribute("operation").unwrap_or("NEW").to_ascii_uppercase().as_str() {
        "DELETE" => "delete",
        "UPDATE" => "update",
        _ => "new",
    };
    let connector = n
        .children()
        .filter(|c| c.has_tag_name("mosExternalMetadata") && text(*c, "mosSchema") == CONNECTOR_SCHEMA)
        .find_map(|m| m.descendants().find(|c| c.has_tag_name("connector")).and_then(|c| c.attribute("id")).map(str::to_string))
        .unwrap_or_default();
    super::objects::Ask {
        op: op.into(),
        obj_id: n.attribute("objID").map(str::to_string).unwrap_or_else(|| text(n, "objID")),
        obj_slug: text(n, "objSlug"),
        obj_group: text(n, "objGroup"),
        obj_type: text(n, "objType"),
        obj_tb: text(n, "objTB").parse().unwrap_or(25),
        obj_dur: text(n, "objDur").parse().unwrap_or(0),
        description: text(n, "description"),
        created_by: text(n, "createdBy"),
        connector,
    }
}

/// `mosReqObjList` (profil 3) : la recherche demandée.
pub fn parse_query(n: roxmltree::Node) -> super::objects::Query {
    super::objects::Query {
        username: n.attribute("username").unwrap_or_default().to_string(),
        query_id: text(n, "queryID"),
        start: text(n, "listReturnStart").trim().parse().unwrap_or(1),
        end: text(n, "listReturnEnd").trim().parse().unwrap_or(0),
        general: text(n, "generalSearch"),
    }
}

pub fn mos_ack(obj_id: &str) -> String {
    format!("<mosAck><objID>{}</objID><objRev>1</objRev><status>ACK</status><statusDescription></statusDescription></mosAck>", esc(obj_id))
}

pub fn parse_story(n: roxmltree::Node) -> Story {
    Story { id: text(n, "storyID"), slug: text(n, "storySlug"), items: n.children().filter(|c| c.has_tag_name("item")).map(parse_item).collect() }
}

pub fn parse_ro(n: roxmltree::Node) -> RunningOrder {
    RunningOrder {
        id: text(n, "roID"),
        slug: text(n, "roSlug"),
        stories: n.children().filter(|c| c.has_tag_name("story")).map(parse_story).collect(),
        room: parse_room(n).0,
        channels: parse_room(n).1,
        ..RunningOrder::default()
    }
}

/// La place avant `target` (« » ou inconnu : la fin).
fn index_before<T>(list: &[T], target: &str, id: impl Fn(&T) -> &str) -> usize {
    if target.is_empty() {
        return list.len();
    }
    list.iter().position(|x| id(x) == target).unwrap_or(list.len())
}

/// INSERT, REPLACE, MOVE, DELETE, SWAP d'une liste (de sujets ou d'éléments).
fn apply_op<T>(list: &mut Vec<T>, op: &str, target: &str, new: Vec<T>, ids: &[String], id: impl Fn(&T) -> &str, what: &str) -> Result<(), String> {
    match op {
        "INSERT" => {
            let at = index_before(list, target, &id);
            list.splice(at..at, new);
        }
        "REPLACE" => {
            let at = list.iter().position(|x| id(x) == target).ok_or_else(|| format!("unknown {what} {target}"))?;
            list.splice(at..=at, new);
        }
        "MOVE" => {
            let moved: Vec<T> = ids.iter().filter_map(|i| list.iter().position(|x| id(x) == i).map(|p| list.remove(p))).collect();
            let at = index_before(list, target, &id);
            list.splice(at..at, moved);
        }
        "DELETE" => list.retain(|x| !ids.iter().any(|i| i == id(x))),
        "SWAP" => {
            let [a, b] = ids else { return Err(format!("SWAP needs two {what} ids")) };
            let ia = list.iter().position(|x| id(x) == a).ok_or_else(|| format!("unknown {what} {a}"))?;
            let ib = list.iter().position(|x| id(x) == b).ok_or_else(|| format!("unknown {what} {b}"))?;
            list.swap(ia, ib);
        }
        _ => return Err(format!("unknown operation {op}")),
    }
    Ok(())
}

impl RunningOrder {
    /// roElementAction (MOS 2.8) : INSERT, REPLACE, MOVE, DELETE, SWAP de sujets ou d'éléments.
    pub fn element_action(&mut self, n: roxmltree::Node) -> Result<(), String> {
        let op = n.attribute("operation").unwrap_or("").to_ascii_uppercase();
        let target = child(n, "element_target");
        let t_story = target.map(|t| text(t, "storyID")).unwrap_or_default();
        let t_item = target.map(|t| text(t, "itemID")).unwrap_or_default();
        let source = child(n, "element_source").ok_or("element_source missing")?;
        let named = |tag: &str| -> Vec<String> { source.children().filter(|c| c.has_tag_name(tag)).map(|c| all_text(c).trim().to_string()).collect() };
        let src_items: Vec<MosItem> = source.children().filter(|c| c.has_tag_name("item")).map(parse_item).collect();
        let src_item_ids = named("itemID");
        // Les opérations sur des éléments nomment leur sujet dans la cible.
        if !src_items.is_empty() || !src_item_ids.is_empty() {
            let story = self.stories.iter_mut().find(|s| s.id == t_story).ok_or_else(|| format!("unknown story {t_story}"))?;
            return apply_op(&mut story.items, &op, &t_item, src_items, &src_item_ids, |i| &i.id, "item");
        }
        let src_stories: Vec<Story> = source.children().filter(|c| c.has_tag_name("story")).map(parse_story).collect();
        apply_op(&mut self.stories, &op, &t_story, src_stories, &named("storyID"), |s| &s.id, "story")
    }
}

// ---------- Les messages ----------

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// L'heure au format MOS (UTC).
pub fn mos_time() -> String {
    jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Un message complet : l'enveloppe `<mos>` autour de `body`.
pub fn wrap(mos_id: &str, ncs_id: &str, message_id: &str, body: &str) -> String {
    format!("<mos><mosID>{}</mosID><ncsID>{}</ncsID><messageID>{}</messageID>{body}</mos>", esc(mos_id), esc(ncs_id), esc(message_id))
}

pub fn ro_ack(ro_id: &str, status: &str) -> String {
    format!("<roAck><roID>{}</roID><roStatus>{}</roStatus></roAck>", esc(ro_id), esc(status))
}

pub fn mos_nack(obj_id: &str, why: &str) -> String {
    format!("<mosAck><objID>{}</objID><objRev>0</objRev><status>NACK</status><statusDescription>{}</statusDescription></mosAck>", esc(obj_id), esc(why))
}

pub fn heartbeat() -> String {
    format!("<heartbeat><time>{}</time></heartbeat>", mos_time())
}

/// Les profils servis : 0 (connexion), 1 (objets : `mosReqObj`, `mosReqAll`), 2 (conducteurs),
/// 3 (`mosObjCreate`, `mosReqObjAction`, `mosReqObjList`, `mosReqSearchableSchema` sur le port de
/// requête), 4 (`roReqAll`, `roStorySend`), 5 (`roItemCue`, `roCtrl`). Ni 6 (redirection) ni 7
/// (conducteurs créés par l'appareil).
pub const PROFILES: [bool; 8] = [true, true, true, true, true, true, false, false];

/// listMachInfo : ce que l'appareil est, et ses profils.
pub fn list_mach_info() -> String {
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    let profiles: String =
        PROFILES.iter().enumerate().map(|(n, on)| format!("<mosProfile number=\"{n}\">{}</mosProfile>", if *on { "YES" } else { "NO" })).collect();
    format!(
        "<listMachInfo><manufacturer>Strata</manufacturer><model>Strata Core</model><hwRev></hwRev><swRev>{}</swRev><DOM></DOM><SN>{}</SN><ID>{}</ID><time>{}</time><mosRev>2.8.5</mosRev><supportedProfiles deviceType=\"MOS\">{profiles}</supportedProfiles></listMachInfo>",
        esc(strata_core::VERSION),
        esc(&host),
        esc(&host),
        mos_time()
    )
}

/// roList : un conducteur, ses sujets et leurs éléments tels que reçus.
pub fn ro_list(ro: &RunningOrder) -> String {
    let mut out = format!("<roList><roID>{}</roID><roSlug>{}</roSlug>", esc(&ro.id), esc(&ro.slug));
    for s in &ro.stories {
        out.push_str(&format!("<story><storyID>{}</storyID><storySlug>{}</storySlug>", esc(&s.id), esc(&s.slug)));
        for i in &s.items {
            out.push_str(&i.xml);
        }
        out.push_str("</story>");
    }
    out.push_str("</roList>");
    out
}

/// roListAll : les conducteurs connus.
pub fn ro_list_all<'a>(ros: impl Iterator<Item = &'a RunningOrder>) -> String {
    let mut out = String::from("<roListAll>");
    for ro in ros {
        out.push_str(&format!("<ro><roID>{}</roID><roSlug>{}</roSlug></ro>", esc(&ro.id), esc(&ro.slug)));
    }
    out.push_str("</roListAll>");
    out
}

/// `roElementStat` d'un élément (MOS 2.8) : READY, NOT READY, PLAY, STOP.
pub fn element_stat(ro_id: &str, story_id: &str, item_id: &str, obj_id: &str, channel: &str, status: &str) -> String {
    format!(
        "<roElementStat element=\"ITEM\"><roID>{}</roID><storyID>{}</storyID><itemID>{}</itemID><objID>{}</objID><itemChannel>{}</itemChannel><status>{}</status><time>{}</time></roElementStat>",
        esc(ro_id),
        esc(story_id),
        esc(item_id),
        esc(obj_id),
        esc(channel),
        esc(status),
        mos_time()
    )
}

// ---------- Le codage, le découpage ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf16Be,
    Utf16Le,
    Utf8,
}

pub fn detect(bytes: &[u8]) -> Option<Encoding> {
    match bytes {
        [0xfe, 0xff, ..] | [0, b'<', ..] => Some(Encoding::Utf16Be),
        [0xff, 0xfe, ..] | [b'<', 0, ..] => Some(Encoding::Utf16Le),
        [b'<', _, ..] | [0xef, 0xbb, ..] => Some(Encoding::Utf8),
        _ if bytes.len() < 2 => None,
        _ => Some(Encoding::Utf8),
    }
}

pub fn encode(s: &str, enc: Encoding) -> Vec<u8> {
    match enc {
        Encoding::Utf8 => s.as_bytes().to_vec(),
        Encoding::Utf16Be => s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect(),
        Encoding::Utf16Le => s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
    }
}

/// Sort de `buf` les messages `<mos>…</mos>` complets.
pub fn take_messages(buf: &mut Vec<u8>, enc: Encoding) -> Vec<String> {
    let end = encode("</mos>", enc);
    let mut out = Vec::new();
    loop {
        // UTF-16 : seulement sur des unités entières.
        let pos = buf.windows(end.len()).enumerate().find(|(i, w)| *w == end.as_slice() && (enc == Encoding::Utf8 || i % 2 == 0)).map(|(i, _)| i);
        let Some(i) = pos else { break };
        let chunk: Vec<u8> = buf.drain(..i + end.len()).collect();
        let text = match enc {
            Encoding::Utf8 => String::from_utf8_lossy(&chunk).into_owned(),
            Encoding::Utf16Be | Encoding::Utf16Le => {
                let units: Vec<u16> =
                    chunk.as_chunks::<2>().0.iter().map(|c| if enc == Encoding::Utf16Be { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) }).collect();
                String::from_utf16_lossy(&units)
            }
        };
        let text = text.trim_start_matches('\u{feff}');
        // Ce qui précède <mos> (espaces, déclaration XML) est laissé.
        if let Some(start) = text.find("<mos>").or_else(|| text.find("<mos ")) {
            out.push(text[start..].to_string());
        }
    }
    out
}

/// Une requête HTTP arrivée sur un port MOS (une page web a fait se connecter un navigateur).
pub fn looks_like_http(buf: &[u8]) -> bool {
    [&b"GET "[..], b"POST ", b"PUT ", b"HEAD ", b"OPTIONS ", b"DELETE ", b"PATCH "].iter().any(|m| buf.starts_with(m))
}

/// Le `roCreate` des essais (sans l'enveloppe).
#[cfg(test)]
pub fn tests_ro() -> String {
    let r = tests::RO;
    r[r.find("<roCreate>").unwrap()..r.find("</mos>").unwrap()].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const RO: &str = r#"<mos><mosID>strata.mos</mosID><ncsID>SAGA</ncsID><messageID>12</messageID>
<roCreate><roID>RO-1</roID><roSlug>Evening news</roSlug>
 <story><storyID>S1</storyID><storySlug>Opening</storySlug>
  <item><itemID>1</itemID><itemSlug>LT Ada</itemSlug><objID>x</objID><mosID>strata.mos</mosID><itemChannel>CG1</itemChannel><mosAbstract>Ada <b>L</b></mosAbstract>
   <mosExternalMetadata><mosScope>PLAYLIST</mosScope><mosSchema>https://stratagraphics.io/mos/v1</mosSchema>
   <mosPayload><strata project="demo" template="lower-third"><field key="name">Ada &amp; co</field></strata></mosPayload></mosExternalMetadata></item>
  <item><itemID>2</itemID><itemSlug>Video</itemSlug><objID>v</objID><mosID>video.server</mosID></item>
 </story>
 <story><storyID>S2</storyID><storySlug>Sport</storySlug>
  <item><itemID>1</itemID><itemSlug>Score</itemSlug><objID>y</objID><mosID>strata.mos</mosID><mosExternalMetadata><mosPayload/></mosExternalMetadata></item>
 </story>
</roCreate></mos>"#;

    fn ro() -> RunningOrder {
        let doc = roxmltree::Document::parse(RO).unwrap();
        parse_ro(child(doc.root_element(), "roCreate").unwrap())
    }

    #[test]
    fn parses_a_running_order() {
        let ro = ro();
        assert_eq!((ro.id.as_str(), ro.slug.as_str(), ro.stories.len(), ro.items()), ("RO-1", "Evening news", 2, 3));
        let it = &ro.stories[0].items[0];
        assert_eq!((it.id.as_str(), it.slug.as_str(), it.mos_id.as_str(), it.obj_id.as_str(), it.channel.as_str()), ("1", "LT Ada", "strata.mos", "x", "CG1"));
        assert_eq!(it.abstract_, "Ada L");
        assert_eq!(it.metadata.len(), 1);
        assert_eq!(it.metadata[0].schema, "https://stratagraphics.io/mos/v1");
        assert_eq!(it.metadata[0].payload, r#"<strata project="demo" template="lower-third"><field key="name">Ada &amp; co</field></strata>"#);
        assert!(it.xml.starts_with("<item><itemID>1</itemID>") && it.xml.ends_with("</mosExternalMetadata></item>"));
        // L'élément complet se relit.
        assert!(roxmltree::Document::parse(&it.xml).is_ok());
        assert!(ro.stories[0].items[1].metadata.is_empty());
        assert_eq!(ro.stories[1].items[0].metadata[0].payload, "");
        // roList le redonne.
        let list = ro_list(&ro);
        assert!(roxmltree::Document::parse(&list).is_ok());
        assert!(list.contains(&it.xml));
        // En JSON : le modèle des applis.
        let v = serde_json::to_value(it).unwrap();
        assert_eq!(v["objId"], "x");
        assert_eq!(v["abstract"], "Ada L");
        assert_eq!(v["metadata"][0]["payload"], it.metadata[0].payload);
    }

    #[test]
    fn element_actions() {
        let mut ro = ro();
        let act = |xml: &str, ro: &mut RunningOrder| {
            let d = roxmltree::Document::parse(xml).unwrap();
            ro.element_action(d.root_element())
        };
        let ids = |ro: &RunningOrder| ro.stories.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        act(r#"<roElementAction operation="MOVE"><roID>RO-1</roID><element_target><storyID>S1</storyID></element_target><element_source><storyID>S2</storyID></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(ids(&ro), ["S2", "S1"]);
        act(r#"<roElementAction operation="DELETE"><roID>RO-1</roID><element_target><storyID>S1</storyID></element_target><element_source><itemID>1</itemID></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(ro.stories[1].items.len(), 1);
        act(r#"<roElementAction operation="INSERT"><roID>RO-1</roID><element_target><storyID></storyID></element_target><element_source><story><storyID>S3</storyID><storySlug>End</storySlug></story></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(ids(&ro), ["S2", "S1", "S3"]);
        act(r#"<roElementAction operation="SWAP"><roID>RO-1</roID><element_target/><element_source><storyID>S2</storyID><storyID>S3</storyID></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(ids(&ro), ["S3", "S1", "S2"]);
        act(r#"<roElementAction operation="REPLACE"><roID>RO-1</roID><element_target><storyID>S1</storyID></element_target><element_source><story><storyID>S1b</storyID><storySlug>New</storySlug><item><itemID>9</itemID></item></story></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(ids(&ro), ["S3", "S1b", "S2"]);
        // Des éléments : insérés avant la cible, remplacés, déplacés, échangés.
        act(r#"<roElementAction operation="INSERT"><roID>RO-1</roID><element_target><storyID>S1b</storyID><itemID>9</itemID></element_target><element_source><item><itemID>8</itemID></item><item><itemID>7</itemID></item></element_source></roElementAction>"#, &mut ro).unwrap();
        let items = |ro: &RunningOrder| ro.stories[1].items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        assert_eq!(items(&ro), ["8", "7", "9"]);
        act(r#"<roElementAction operation="REPLACE"><roID>RO-1</roID><element_target><storyID>S1b</storyID><itemID>7</itemID></element_target><element_source><item><itemID>6</itemID></item></element_source></roElementAction>"#, &mut ro).unwrap();
        act(r#"<roElementAction operation="MOVE"><roID>RO-1</roID><element_target><storyID>S1b</storyID><itemID>8</itemID></element_target><element_source><itemID>9</itemID></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(items(&ro), ["9", "8", "6"]);
        act(r#"<roElementAction operation="SWAP"><roID>RO-1</roID><element_target><storyID>S1b</storyID></element_target><element_source><itemID>9</itemID><itemID>6</itemID></element_source></roElementAction>"#, &mut ro).unwrap();
        assert_eq!(items(&ro), ["6", "8", "9"]);
        // Les erreurs.
        assert!(act(r#"<roElementAction operation="DELETE"><element_target><storyID>nope</storyID></element_target><element_source><itemID>1</itemID></element_source></roElementAction>"#, &mut ro).is_err());
        assert!(act(r#"<roElementAction operation="FLY"><element_target/><element_source><storyID>S1</storyID></element_source></roElementAction>"#, &mut ro)
            .is_err());
        assert!(act(r#"<roElementAction operation="SWAP"><element_target/><element_source><storyID>S1</storyID></element_source></roElementAction>"#, &mut ro)
            .is_err());
        assert!(act(r#"<roElementAction operation="INSERT"><element_target/></roElementAction>"#, &mut ro).is_err());
    }

    #[test]
    fn the_state_of_an_item_goes_back_with_its_ids() {
        let x = element_stat("RO1", "S1", "I1", "OBJ<1>", "CG1", "PLAY");
        assert!(x.starts_with("<roElementStat element=\"ITEM\"><roID>RO1</roID><storyID>S1</storyID><itemID>I1</itemID>"));
        assert!(x.contains("<objID>OBJ&lt;1&gt;</objID><itemChannel>CG1</itemChannel><status>PLAY</status>"));
        let w = wrap("strata.mos", "SAGA", "3", &ro_ack("RO&1", "OK"));
        assert_eq!(
            w,
            "<mos><mosID>strata.mos</mosID><ncsID>SAGA</ncsID><messageID>3</messageID><roAck><roID>RO&amp;1</roID><roStatus>OK</roStatus></roAck></mos>"
        );
        assert!(roxmltree::Document::parse(&wrap("a", "b", "1", &list_mach_info())).is_ok());
    }

    #[test]
    fn frames_utf16_messages() {
        let msg = "<mos><mosID>a</mosID><heartbeat/></mos>";
        for enc in [Encoding::Utf16Be, Encoding::Utf16Le] {
            let mut buf = if enc == Encoding::Utf16Be { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
            buf.extend(encode(msg, enc));
            buf.extend(encode(msg, enc));
            let half = buf.len() - 7;
            let mut acc = buf[..half].to_vec();
            assert_eq!(detect(&acc), Some(enc));
            assert_eq!(take_messages(&mut acc, enc), vec![msg.to_string()]);
            acc.extend_from_slice(&buf[half..]);
            assert_eq!(take_messages(&mut acc, enc), vec![msg.to_string()]);
            assert!(acc.is_empty());
        }
        // Sans BOM.
        assert_eq!(detect(&encode(msg, Encoding::Utf16Be)), Some(Encoding::Utf16Be));
        assert_eq!(detect(&encode(msg, Encoding::Utf16Le)), Some(Encoding::Utf16Le));
        let mut u8buf = format!("<?xml version=\"1.0\"?>\n{msg}").into_bytes();
        assert_eq!(take_messages(&mut u8buf, detect(msg.as_bytes()).unwrap()), vec![msg.to_string()]);
        assert_eq!(detect(b"<"), None);
        assert!(looks_like_http(b"GET / HTTP/1.1\r\n") && !looks_like_http(msg.as_bytes()));
    }
}
