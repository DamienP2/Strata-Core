//! La répartition : une réserve (un nombre d'unités) par élément, ce qui tourne de chacun, et,
//! quand elle est appliquée, le refus de ce qui la dépasse. Les flux du Core sont comptés d'après
//! leurs réglages ; les plugins disent les unités qu'ils ont ouvertes (leur route de test, ou leur
//! demande au garde-fou avant d'en ouvrir une de plus). Ce qui tourne déjà n'est jamais coupé.
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    hardware::{Direction, Essence, Function, HardwareConfig},
    state::AppState,
    streams::StreamsConfig,
};

/// La marge : au-delà de cette part d'une ressource, la répartition est trop chargée.
pub const MARGIN: f32 = 80.0;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Plan {
    /// Appliquée : le Core refuse ce qui dépasse la réserve d'un élément.
    pub apply: bool,
    /// Les unités réservées par élément (`core/sdi`, `app/air/channel`) ; absent : sans limite.
    pub reserve: BTreeMap<String, u32>,
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("tests")
}

fn path(data_dir: &Path) -> PathBuf {
    dir(data_dir).join("plan.json")
}

pub fn load(data_dir: &Path) -> Plan {
    strata_core::files::read_json(&path(data_dir)).unwrap_or_default()
}

pub fn save(data_dir: &Path, p: &Plan) -> Result<(), String> {
    std::fs::create_dir_all(dir(data_dir)).map_err(|e| e.to_string())?;
    strata_core::files::write_json(&path(data_dir), p, false).map_err(|e| e.to_string())
}

/// Un élément du Core : son id, son nom (anglais, traduit par l'interface), ce qu'est une unité,
/// son icône, la fonction qui le montre.
pub struct CoreElem {
    pub id: &'static str,
    pub name: &'static str,
    pub detail: &'static str,
    pub icon: &'static str,
    pub feature: Option<&'static str>,
}

pub const CORE: [CoreElem; 6] = [
    CoreElem { id: "core/st2110-rx", name: "ST 2110 reception", detail: "1080p50", icon: "ethernet-port", feature: Some("st2110") },
    CoreElem { id: "core/st2110-tx", name: "ST 2110 sending", detail: "1080p50", icon: "ethernet-port", feature: Some("st2110") },
    CoreElem { id: "core/stream-in", name: "Network stream reception", detail: "H.264 1080p50", icon: "globe", feature: Some("streams") },
    CoreElem { id: "core/stream-out", name: "IP destinations", detail: "H.264 1080p50", icon: "cast", feature: Some("streams") },
    CoreElem { id: "core/sdi", name: "SDI", detail: "1080p50", icon: "monitor-play", feature: None },
    CoreElem { id: "core/ndi", name: "NDI", detail: "1080p50", icon: "radio", feature: Some("ndi") },
];

/// Le nom d'un élément, pour un refus (« ST 2110 reception », « Air · channel »).
pub fn name_of(s: &AppState, id: &str) -> String {
    if let Some(c) = CORE.iter().find(|c| c.id == id) {
        return c.name.to_string();
    }
    if let Some((app, unit)) = id.strip_prefix("app/").and_then(|r| r.split_once('/')) {
        if let Some(a) = s.apps.get(app) {
            let u = a.manifest.tests.as_ref().and_then(|t| t.units.iter().find(|u| u.id == unit)).map(|u| u.name.clone()).unwrap_or(unit.to_string());
            return format!("{} · {u}", a.manifest.name);
        }
    }
    id.to_string()
}

/// Les unités 1080p50 qu'un format représente (un 2160p50 en vaut 4) ; inconnu : une.
pub fn units_of(format: &str) -> f32 {
    match crate::sources::cost::parse_format(format) {
        Some((h, fps)) => {
            let w = (h as f32 * 16.0 / 9.0).round();
            (w * h as f32 * fps / (1920.0 * 1080.0 * 50.0)).max(0.01)
        }
        None => 1.0,
    }
}

fn add(m: &mut BTreeMap<&'static str, f32>, k: &'static str, n: f32) {
    *m.entry(k).or_default() += n;
}

/// Ce qui tourne de chaque élément du Core d'après ces réglages, en unités 1080p50 (arrondies
/// au-dessus).
pub fn core_counts(data_dir: &Path, hw: &HardwareConfig, st: &StreamsConfig) -> BTreeMap<&'static str, u32> {
    let mut m: BTreeMap<&'static str, f32> = CORE.iter().map(|c| (c.id, 0.0)).collect();
    for f in hw.flows.iter().filter(|f| f.enabled && f.essence == Essence::Video) {
        let k = if f.direction == Direction::Input { "core/st2110-rx" } else { "core/st2110-tx" };
        add(&mut m, k, units_of(if f.format.is_empty() { "1080p50" } else { &f.format }));
    }
    for i in st.inputs.iter().filter(|i| i.enabled) {
        add(&mut m, "core/stream-in", units_of(&i.format));
    }
    for o in st.outputs.iter().filter(|o| o.enabled) {
        add(&mut m, "core/stream-out", units_of(&o.format));
    }
    let off = crate::sources::inactive_sdi(data_dir);
    for c in &hw.cards {
        for (i, k) in c.connectors.iter().enumerate() {
            match k.function {
                Function::Input if !off.contains(&format!("sdi/{}/{}", c.id, i + 1)) => add(&mut m, "core/sdi", 1.0),
                Function::Output if !k.off && (!k.plugin.is_empty() || !k.source.trim().is_empty()) => add(&mut m, "core/sdi", 1.0),
                _ => {}
            }
        }
    }
    add(&mut m, "core/ndi", hw.ndi_outputs.iter().filter(|o| o.enabled).count() as f32);
    let given = crate::sources::meta::shared(data_dir);
    add(&mut m, "core/ndi", given.iter().filter(|(k, g)| k.starts_with("ndi-in/") && g.enabled == Some(true)).count() as f32);
    m.into_iter().map(|(k, v)| (k, (v - 0.001).ceil().max(0.0) as u32)).collect()
}

/// Ce qui tourne de chaque élément du Core maintenant.
pub fn core_now(s: &AppState) -> BTreeMap<&'static str, u32> {
    core_counts(&s.data_dir, &HardwareConfig::load(&s.data_dir), &StreamsConfig::load(&s.data_dir))
}

/// L'élément du Core d'une source qu'on active (une entrée SDI, une source NDI, un flux réseau).
pub fn element_of_source(key: &str) -> Option<&'static str> {
    if key.starts_with("sdi/") {
        Some("core/sdi")
    } else if key.starts_with("ndi-in/") {
        Some("core/ndi")
    } else if key.starts_with("stream-in/") {
        Some("core/stream-in")
    } else {
        None
    }
}

fn full(s: &AppState, id: &str, reserved: u32) -> (StatusCode, String) {
    (StatusCode::CONFLICT, format!("the reserve of {} is full ({reserved} reserved)", name_of(s, id)))
}

/// Ce qui passe d'avant à après : refusé (409) si un élément augmente au-delà de sa réserve.
pub fn check_counts(s: &AppState, plan: &Plan, before: &BTreeMap<&'static str, u32>, after: &BTreeMap<&'static str, u32>) -> Result<(), (StatusCode, String)> {
    if !plan.apply {
        return Ok(());
    }
    for (id, n) in after {
        let was = before.get(id).copied().unwrap_or(0);
        if let Some(r) = plan.reserve.get(*id) {
            if *n > was && *n > *r {
                return Err(full(s, id, *r));
            }
        }
    }
    Ok(())
}

/// Le garde-fou des flux du Core, quand la répartition est appliquée : des réglages qui
/// remplacent ceux enregistrés (`hw`, `st`) et des unités en plus (`more`) ne doivent pas faire
/// dépasser la réserve d'un élément. Refusé : 409, avec la raison.
pub fn check_core(s: &AppState, hw: Option<&HardwareConfig>, st: Option<&StreamsConfig>, more: &[(&'static str, u32)]) -> Result<(), (StatusCode, String)> {
    let plan = load(&s.data_dir);
    if !plan.apply {
        return Ok(());
    }
    let (hw0, st0) = (HardwareConfig::load(&s.data_dir), StreamsConfig::load(&s.data_dir));
    let before = core_counts(&s.data_dir, &hw0, &st0);
    let mut after = core_counts(&s.data_dir, hw.unwrap_or(&hw0), st.unwrap_or(&st0));
    for (k, n) in more {
        *after.entry(k).or_default() += n;
    }
    check_counts(s, &plan, &before, &after)
}

// ---------- Les unités ouvertes par les plugins ----------

/// Dites par un plugin depuis moins longtemps : encore vraies.
const FRESH: Duration = Duration::from_secs(60);

type Told = HashMap<(String, String), (u32, Instant)>;
static TOLD: Mutex<Option<Told>> = Mutex::new(None);

/// Ce qu'un plugin a dit avoir ouvert (sa demande au garde-fou, sa route de test).
pub fn note_running(app: &str, unit: &str, n: u32) {
    let mut g = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new).insert((app.to_string(), unit.to_string()), (n, Instant::now()));
}

/// Les plugins actifs qui déclarent des unités de test, en marche.
pub fn test_apps(s: &AppState) -> Vec<crate::apps::Installed> {
    let running = s.supervisor.running();
    s.apps
        .list()
        .into_iter()
        .filter(|a| a.active && a.manifest.tests.as_ref().is_some_and(|t| !t.units.is_empty()))
        .filter(|a| a.manifest.run.is_none() || running.contains(&a.manifest.id))
        .collect()
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(secs))).http_status_as_error(false).build().into()
}

/// Demande à un plugin les unités ouvertes (`GET` de sa route de test).
fn ask_running(a: &crate::apps::Installed) -> Option<BTreeMap<String, u32>> {
    let t = a.manifest.tests.as_ref()?;
    let mut res = agent(1).get(&format!("http://127.0.0.1:{}{}", a.manifest.port, t.path)).call().ok()?;
    if res.status().as_u16() >= 400 {
        return None;
    }
    let v: Value = serde_json::from_slice(&res.body_mut().read_to_vec().ok()?).ok()?;
    let m = v.get("running")?.as_object()?;
    Some(m.iter().filter_map(|(k, n)| Some((k.clone(), n.as_u64()? as u32))).collect())
}

/// Les unités ouvertes par chaque plugin (`app/<id>/<unité>` → nombre) : demandées aux plugins
/// (au plus toutes les 3 s), sinon ce qu'ils ont dit au garde-fou depuis moins d'une minute.
pub fn plugins_now(s: &AppState) -> BTreeMap<String, u32> {
    type Asked = (Instant, PathBuf, BTreeMap<String, u32>);
    static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
    if let Some((at, d, m)) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < Duration::from_secs(3) && *d == s.data_dir {
            return m.clone();
        }
    }
    let mut out = BTreeMap::new();
    let told: Told = TOLD.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    for a in test_apps(s) {
        let asked = ask_running(&a);
        for u in a.manifest.tests.iter().flat_map(|t| t.units.iter()) {
            let n = asked
                .as_ref()
                .and_then(|m| m.get(&u.id).copied())
                .or_else(|| told.get(&(a.manifest.id.clone(), u.id.clone())).filter(|(_, at)| at.elapsed() < FRESH).map(|(n, _)| *n));
            out.insert(format!("app/{}/{}", a.manifest.id, u.id), n.unwrap_or(0));
        }
    }
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), s.data_dir.clone(), out.clone()));
    out
}

/// La réponse du garde-fou à un plugin qui veut ouvrir une unité de plus (il en a `running`) :
/// `{"ok", "reserved", "running", "reason"}`.
pub fn check_unit(s: &AppState, app: &str, unit: &str, running: u32) -> Value {
    note_running(app, unit, running);
    let id = format!("app/{app}/{unit}");
    let plan = load(&s.data_dir);
    let reserved = plan.reserve.get(&id).copied();
    let known = s.apps.get(app).and_then(|a| a.manifest.tests).is_some_and(|t| t.units.iter().any(|u| u.id == unit));
    let refused = plan.apply && known && reserved.is_some_and(|r| running + 1 > r);
    json!({
        "ok": !refused,
        "applied": plan.apply,
        "reserved": reserved,
        "running": running,
        "reason": refused.then(|| full(s, &id, reserved.unwrap_or(0)).1),
    })
}

/// Les sorties qui envoient vraiment (les tests chargent le serveur : refusés tant qu'il y en a).
pub fn on_air(s: &AppState) -> u32 {
    let hw = HardwareConfig::load(&s.data_dir);
    let st = StreamsConfig::load(&s.data_dir);
    let tx = hw.flows.iter().filter(|f| f.enabled && f.essence == Essence::Video && f.direction != Direction::Input).count();
    let ndi = hw.ndi_outputs.iter().filter(|o| o.enabled).count();
    let net = st.outputs.iter().filter(|o| o.enabled).count();
    (tx + ndi + net) as u32 + crate::hardware::sdi_sending(s, &hw)
}

/// Ce qui tourne sans être à l'antenne : les entrées et les unités des plugins (les tests
/// les gênent : on demande confirmation).
pub fn running(s: &AppState) -> u32 {
    let hw = HardwareConfig::load(&s.data_dir);
    let st = StreamsConfig::load(&s.data_dir);
    let rx = hw.flows.iter().filter(|f| f.enabled && f.essence == Essence::Video && f.direction == Direction::Input).count();
    let net = st.inputs.iter().filter(|i| i.enabled).count();
    let off = crate::sources::inactive_sdi(&s.data_dir);
    let sdi = hw
        .cards
        .iter()
        .flat_map(|c| c.connectors.iter().enumerate().map(move |(i, k)| (c, i, k)))
        .filter(|(c, i, k)| k.function == Function::Input && !off.contains(&format!("sdi/{}/{}", c.id, i + 1)))
        .count();
    let given = crate::sources::meta::shared(&s.data_dir);
    let ndi = given.iter().filter(|(k, g)| k.starts_with("ndi-in/") && g.enabled == Some(true)).count();
    let plugins: u32 = plugins_now(s).values().sum();
    (rx + net + sdi + ndi) as u32 + plugins
}

// ---------- Conseiller ----------

/// Un élément pour le conseil : son coût d'une unité par ressource (%), ce qui tourne, sa réserve.
pub struct Want {
    pub id: String,
    pub cost: BTreeMap<String, f32>,
    pub used: u32,
    pub reserved: Option<u32>,
}

fn totals(list: &[Want], q: &[u32]) -> BTreeMap<String, f32> {
    let mut t = BTreeMap::new();
    for (w, n) in list.iter().zip(q) {
        for (r, c) in &w.cost {
            *t.entry(r.clone()).or_insert(0.0) += c * *n as f32;
        }
    }
    t
}

/// Des quantités qui tiennent dans la marge sans descendre sous ce qui tourne : trop chargée, on
/// retire une unité à l'élément qui a le plus de marge sur la ressource qui déborde ; sinon, on
/// en ajoute une à chacun, tour à tour, tant que tout tient. Un élément sans coût mesuré garde sa
/// réserve.
pub fn advise(list: &[Want], margin: f32) -> BTreeMap<String, u32> {
    let mut q: Vec<u32> = list.iter().map(|w| w.used.max(w.reserved.unwrap_or(w.used))).collect();
    let fits = |q: &[u32]| totals(list, q).values().all(|v| *v <= margin + 1e-3);
    let mut guard = 0;
    while !fits(&q) && guard < 100_000 {
        guard += 1;
        let t = totals(list, &q);
        let Some((over, _)) = t.iter().filter(|(_, v)| **v > margin).max_by(|a, b| a.1.total_cmp(b.1)) else { break };
        let pick = (0..list.len())
            .filter(|i| q[*i] > list[*i].used && list[*i].cost.get(over).is_some_and(|c| *c > 0.0))
            .max_by(|a, b| (list[*a].cost[over] * (q[*a] - list[*a].used) as f32).total_cmp(&(list[*b].cost[over] * (q[*b] - list[*b].used) as f32)));
        let Some(i) = pick else { break };
        q[i] -= 1;
    }
    if fits(&q) {
        loop {
            let mut grew = false;
            for i in 0..list.len() {
                if list[i].cost.values().all(|c| *c <= 0.0) {
                    continue;
                }
                q[i] += 1;
                if fits(&q) {
                    grew = true;
                } else {
                    q[i] -= 1;
                }
            }
            if !grew {
                break;
            }
        }
    }
    list.iter().zip(q).map(|(w, n)| (w.id.clone(), n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(id: &str, cost: &[(&str, f32)], used: u32, reserved: Option<u32>) -> Want {
        Want { id: id.into(), cost: cost.iter().map(|(k, v)| (k.to_string(), *v)).collect(), used, reserved }
    }

    #[test]
    fn formats_count_in_1080p50_units() {
        assert!((units_of("1080p50") - 1.0).abs() < 0.01);
        assert!((units_of("2160p50") - 4.0).abs() < 0.01);
        assert!((units_of("1080i50") - 0.5).abs() < 0.01);
        assert_eq!(units_of(""), 1.0);
    }

    #[test]
    fn advice_fits_the_margin_and_keeps_what_runs() {
        let list = vec![want("a", &[("cpu", 10.0)], 3, Some(9)), want("b", &[("cpu", 5.0), ("disk", 30.0)], 1, None), want("c", &[], 2, Some(7))];
        let q = advise(&list, 80.0);
        let cpu = q["a"] as f32 * 10.0 + q["b"] as f32 * 5.0;
        assert!(cpu <= 80.0 && q["b"] as f32 * 30.0 <= 80.0, "{q:?}");
        assert!(q["a"] >= 3 && q["b"] >= 1);
        assert_eq!(q["c"], 7, "no cost measured: its reserve stays");
        // Trop pour la marge même au plus bas : rien sous ce qui tourne.
        let list = vec![want("a", &[("cpu", 50.0)], 2, Some(4))];
        assert_eq!(advise(&list, 80.0)["a"], 2);
        // De la place : elle est donnée.
        let list = vec![want("a", &[("cpu", 10.0)], 0, Some(1)), want("b", &[("cpu", 10.0)], 0, Some(1))];
        let q = advise(&list, 80.0);
        assert_eq!(q["a"] + q["b"], 8);
    }
}
