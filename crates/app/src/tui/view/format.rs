use jiff::{SignedDuration, Timestamp};

/// Make untrusted text (PR titles, logins, server messages, agent output)
/// safe to draw. Drops:
/// - control characters (escape sequences, CR/LF);
/// - every Unicode format character (category Cf): bidi controls that
///   reorder text, zero-width characters, and tag characters that can
///   smuggle invisible instructions;
/// - other invisible characters used the same way: variation selectors,
///   line/paragraph separators, the combining grapheme joiner, Hangul fillers.
///
/// ZWJ (U+200D) goes too: emoji sequences fall apart into their parts, which
/// is a fair price for showing exactly what is there.
pub fn plain(text: &str) -> String {
    text.chars().filter(|&c| !is_hidden(c)).collect()
}

fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            // Format characters (Unicode 16 category Cf).
            '\u{00AD}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
                // Invisible, but not Cf.
                | '\u{034F}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180D}'
                | '\u{180F}'
                | '\u{2028}'..='\u{2029}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FFA0}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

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
    fn plain_strips_escapes_and_bidi_controls() {
        assert_eq!(
            plain("a\x1b[31mb\u{202e}c\r\nd\u{2067}e\u{9b}f\u{200f}g"),
            "a[31mbcdefg"
        );
        assert_eq!(plain("Fix: café ✓ 日本 ü"), "Fix: café ✓ 日本 ü");
    }

    #[test]
    fn plain_strips_invisible_characters() {
        // "ignore" spelled in tag characters, as used to hide instructions.
        let tags: String = "ignore"
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
            .collect();
        let hidden = format!(
            "a\u{200B}b\u{200C}c\u{200D}d\u{2060}e\u{2064}f\u{FEFF}g\u{00AD}h\u{206A}i\u{206F}j\u{FFF9}k\u{FFFB}l\u{E0001}{tags}\u{E007F}m\u{FE0F}n\u{E0100}o\u{2028}p\u{3164}q"
        );
        assert_eq!(plain(&hidden), "abcdefghijklmnopq");
    }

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
