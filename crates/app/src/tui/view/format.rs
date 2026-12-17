use jiff::{SignedDuration, Timestamp};

/// The filter for other people's text: see [`revu_kernel::text::plain`].
pub use revu_kernel::text::plain;

/// Compact age, as in "5m", "3h", "2d", "3w", "4mo", "1y".
pub fn age(since: Timestamp, now: Timestamp) -> String {
    let elapsed = now.duration_since(since).max(SignedDuration::ZERO);
    let minutes = elapsed.as_mins();
    let hours = elapsed.as_hours();
    let days = hours / 24;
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
        let now = Timestamp::now();
        let days = |n: i64| SignedDuration::from_hours(24 * n);
        let cases = [
            (SignedDuration::from_secs(20), "now"),
            (SignedDuration::from_mins(5), "5m"),
            (SignedDuration::from_hours(3), "3h"),
            (days(2), "2d"),
            (days(21), "3w"),
            (days(125), "4mo"),
            (days(800), "2y"),
            (SignedDuration::from_mins(-5), "now"),
        ];
        for (elapsed, expected) in cases {
            assert_eq!(age(now - elapsed, now), expected, "{elapsed}");
        }
    }
}
