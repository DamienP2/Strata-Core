//! Le remplissage des disques du serveur, des serveurs de stockage et des espaces des applis (par
//! rapport à leur limite) : trois seuils réglés dans Réglages › Envoi des alertes — attention,
//! critique, et l'arrêt des enregistrements (un pourcentage, ou trop peu de place libre : le premier
//! atteint). Un niveau se lève dès son seuil, et ne retombe qu'une marge plus bas (`MARGIN` points),
//! pour ne pas battre autour d'un seuil.
use serde::Serialize;

/// La marge, en points de pourcentage, sous un seuil avant que son niveau retombe.
pub const MARGIN: f64 = 3.0;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    #[default]
    Ok,
    Warn,
    Critical,
    /// Les enregistrements qui y écrivent sont arrêtés.
    Stop,
}

/// Les seuils, en % de la place (ou de la limite d'un espace).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thresholds {
    pub warn: f64,
    pub critical: f64,
    /// L'arrêt des enregistrements : % et octets libres au moins ; None : jamais.
    pub stop: Option<(f64, u64)>,
}

impl Thresholds {
    pub fn of(a: &crate::alerts::AlertSettings) -> Self {
        Thresholds {
            warn: a.disk_warn as f64,
            critical: a.disk_critical as f64,
            stop: a.stop_recordings.then_some((a.disk_stop as f64, a.disk_stop_gb as u64 * (1 << 30))),
        }
    }

    /// Sans l'arrêt (la limite d'un espace : l'appli la tient elle-même, en effaçant le plus ancien).
    pub fn without_stop(self) -> Self {
        Thresholds { stop: None, ..self }
    }
}

/// Le niveau atteint avec `used` octets sur `total`, sachant celui d'avant : monté dès un seuil,
/// redescendu seulement une marge plus bas. `total` à 0 (inconnu) : rien.
pub fn level(prev: Level, used: u64, total: u64, th: &Thresholds) -> Level {
    if total == 0 {
        return Level::Ok;
    }
    let pct = used as f64 / total as f64 * 100.0;
    let free = total.saturating_sub(used);
    let reached = |margin: f64| {
        let extra = (total as f64 * margin / 100.0) as u64;
        if th.stop.is_some_and(|(p, bytes)| pct >= p - margin || (bytes > 0 && free < bytes.saturating_add(extra))) {
            Level::Stop
        } else if pct >= th.critical - margin {
            Level::Critical
        } else if pct >= th.warn - margin {
            Level::Warn
        } else {
            Level::Ok
        }
    };
    reached(0.0).max(prev.min(reached(MARGIN)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TH: Thresholds = Thresholds { warn: 80.0, critical: 90.0, stop: Some((97.0, 3 << 30)) };

    /// Suit une suite de remplissages (en %, sur 1 To), niveau après niveau.
    fn walk(th: &Thresholds, pcts: &[f64]) -> Vec<Level> {
        let total: u64 = 1 << 40;
        let mut l = Level::Ok;
        pcts.iter()
            .map(|p| {
                l = level(l, (total as f64 * p / 100.0).ceil() as u64, total, th);
                l
            })
            .collect()
    }

    #[test]
    fn a_level_rises_at_its_threshold_and_falls_a_margin_lower() {
        use Level::*;
        assert_eq!(walk(&TH, &[50.0, 79.9, 80.0, 79.0, 77.5, 76.9]), [Ok, Ok, Warn, Warn, Warn, Ok]);
        assert_eq!(walk(&TH, &[85.0, 90.0, 88.0, 86.9, 80.0, 76.0]), [Warn, Critical, Critical, Warn, Warn, Ok]);
        assert_eq!(walk(&TH, &[97.0, 95.0, 93.9, 60.0]), [Stop, Stop, Critical, Ok]);
        // Sans l'arrêt : critique au plus.
        assert_eq!(walk(&TH.without_stop(), &[99.0, 100.0]), [Critical, Critical]);
        // Inconnu : rien.
        assert_eq!(level(Warn, 10, 0, &TH), Ok);
    }

    #[test]
    fn stop_also_when_too_little_is_left() {
        use Level::*;
        // 40 Go : 3 Go libres, c'est 92,5 % ; il repart avec 3 Go + 3 % de plus (4,2 Go).
        let total: u64 = 40 << 30;
        let gb = |g: f64| total - (g * (1u64 << 30) as f64) as u64;
        assert_eq!(level(Critical, gb(3.5), total, &TH), Critical);
        assert_eq!(level(Critical, gb(2.9), total, &TH), Stop);
        assert_eq!(level(Stop, gb(4.0), total, &TH), Stop);
        assert_eq!(level(Stop, gb(4.3), total, &TH), Critical);
        // 0 Go : seulement le pourcentage.
        let pct_only = Thresholds { stop: Some((97.0, 0)), ..TH };
        assert_eq!(level(Critical, gb(0.5), total, &pct_only), Stop);
        assert_eq!(level(Critical, gb(2.9), total, &pct_only), Critical);
    }
}
