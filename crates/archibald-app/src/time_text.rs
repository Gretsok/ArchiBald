//! Dates relatives : justes dans tous les fuseaux horaires, sans avoir à les connaître.

use archibald_i18n::Lang;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// « il y a 5 min ». Une date légèrement dans le futur (horloges décalées) compte comme présente.
pub fn relative_date_text(lang: Lang, now_ms: i64, then_ms: i64) -> String {
    let seconds = now_ms.saturating_sub(then_ms).max(0) / 1000;
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86_400);
    let (key, n) = match (minutes, hours, days) {
        (0, ..) => return lang.tr("time.now").to_owned(),
        (_, 0, _) => ("time.minutes", minutes),
        (_, _, 0) => ("time.hours", hours),
        (_, _, 1) => return lang.tr("time.yesterday").to_owned(),
        (_, _, 2..=59) => ("time.days", days),
        (_, _, 60..=729) => ("time.months", days / 30),
        _ => ("time.years", days / 365),
    };
    lang.tr_with(key, &[("n", &n.to_string())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_use_the_largest_useful_unit() {
        let minute = 60_000;
        let day = 24 * 60 * minute;
        let text = |elapsed| relative_date_text(Lang::Fr, 1_000 * day, 1_000 * day - elapsed);
        assert_eq!(text(-5_000), "à l'instant");
        assert_eq!(text(59_000), "à l'instant");
        assert_eq!(text(5 * minute), "il y a 5\u{a0}min");
        assert_eq!(text(3 * 60 * minute), "il y a 3\u{a0}h");
        assert_eq!(text(day), "hier");
        assert_eq!(text(12 * day), "il y a 12\u{a0}jours");
        assert_eq!(text(90 * day), "il y a 3\u{a0}mois");
        assert_eq!(text(800 * day), "il y a 2\u{a0}ans");
    }
}
