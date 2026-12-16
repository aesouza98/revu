use chrono::{DateTime, TimeDelta, Utc};

/// Compact age, as in "5m", "3h", "2d", "3w", "4mo", "1y".
pub fn age(since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let elapsed = (now - since).max(TimeDelta::zero());
    let minutes = elapsed.num_minutes();
    let hours = elapsed.num_hours();
    let days = elapsed.num_days();
    match () {
        _ if minutes < 1 => "now".to_owned(),
        _ if hours < 1 => format!("{minutes}m"),
        _ if days < 1 => format!("{hours}h"),
        _ if days < 14 => format!("{days}d"),
        _ if days < 60 => format!("{}w", days / 7),
        _ if days < 365 => format!("{}mo", days / 30),
        _ => format!("{}y", days / 365),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_ages() {
        let now = Utc::now();
        let cases = [
            (TimeDelta::seconds(20), "now"),
            (TimeDelta::minutes(5), "5m"),
            (TimeDelta::hours(3), "3h"),
            (TimeDelta::days(2), "2d"),
            (TimeDelta::days(21), "3w"),
            (TimeDelta::days(125), "4mo"),
            (TimeDelta::days(800), "2y"),
            (TimeDelta::minutes(-5), "now"),
        ];
        for (elapsed, expected) in cases {
            assert_eq!(age(now - elapsed, now), expected, "{elapsed}");
        }
    }
}
