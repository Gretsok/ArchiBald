//! La date du jour (UTC), sans dépendance : il ne faut qu'`AAAA-MM-JJ`.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let (year, month, day) = date_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Jour du calendrier grégorien à partir du nombre de jours depuis le 1er janvier 1970
/// (algorithme « civil_from_days » de Howard Hinnant).
fn date_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_days() {
        assert_eq!(date_from_days(0), (1970, 1, 1));
        assert_eq!(date_from_days(31), (1970, 2, 1));
        assert_eq!(date_from_days(11_016), (2000, 2, 29));
        assert_eq!(date_from_days(20_805), (2026, 12, 18));
        assert_eq!(date_from_days(20_818), (2026, 12, 31));
        assert_eq!(date_from_days(20_819), (2027, 1, 1));
    }

    #[test]
    fn today_looks_like_a_date() {
        let today = today();
        assert_eq!(today.len(), 10);
        assert!(today.as_str() >= "2026-12-18");
    }
}
