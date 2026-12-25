//! Ce qu'une entrée a montré la dernière fois (format, programme, guide), retenu pour repartir vite.
use super::*;

/// Le format d'une entrée vu la dernière fois (`streams-formats.json`).
pub(super) fn known_format(path: &std::path::Path, id: &str) -> Option<Video> {
    let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let f = &all[id];
    let n = |k: &str| f[k].as_u64().map(|x| x as u32);
    let v = Video { width: n("width")?, height: n("height")?, rate: (n("rateNum")?, n("rateDen")?.max(1)), interlaced: f["interlaced"].as_bool()? };
    (v.width > 0 && v.height > 0 && v.rate.0 > 0).then_some(v)
}

/// Le programme lu d'un flux TS à plusieurs programmes, vu la dernière fois.
pub(super) fn known_program(path: &std::path::Path, id: &str) -> Option<u32> {
    let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    all[id]["program"].as_u64().map(|p| p as u32)
}

/// Change ce qui est gardé d'une entrée (`streams-formats.json`) : une à la fois, toutes les
/// entrées partagent le fichier.
pub(super) fn remember(path: &std::path::Path, id: &str, f: impl FnOnce(&mut serde_json::Value)) {
    static EDIT: Mutex<()> = Mutex::new(());
    let _one = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut all: serde_json::Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if !all[id].is_object() {
        all[id] = serde_json::json!({});
    }
    f(&mut all[id]);
    let tmp = path.with_extension("json.new");
    if std::fs::write(&tmp, all.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Garde le programme lu (ou l'oublie).
pub(super) fn remember_program(path: &std::path::Path, id: &str, program: Option<u32>) {
    remember(path, id, |x| x["program"] = serde_json::json!(program));
}

/// Garde le format d'une entrée pour son prochain départ.
pub(super) fn remember_format(path: &std::path::Path, id: &str, v: &Video) {
    remember(path, id, |x| {
        for (k, n) in [("width", v.width), ("height", v.height), ("rateNum", v.rate.0), ("rateDen", v.rate.1)] {
            x[k] = serde_json::json!(n);
        }
        x["interlaced"] = serde_json::json!(v.interlaced);
    });
}

/// La source portait un EPG (des tables EIT) la dernière fois : demandé dès le départ, sans
/// attendre de le voir (ce qui relançait la lecture quelques secondes après chaque départ).
pub(super) fn known_epg(path: &std::path::Path, id: &str) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .is_some_and(|all| all[id]["epg"].as_bool() == Some(true))
}

pub(super) fn remember_epg(path: &std::path::Path, id: &str) {
    remember(path, id, |x| x["epg"] = serde_json::json!(true));
}
