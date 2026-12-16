//! Test kit for untrusted text. Views clean text when they draw it
//! (`format::plain`), so every screen's tests must feed [`text`] into every
//! field that shows other people's words, each with its own marker, and check
//! the result with [`assert_safe`].

use ratatui::buffer::Buffer;

/// Hostile text with a visible `marker`, as a PR author could write it.
/// Pick markers the interface never draws on its own, such as `«ti»`, so a
/// marker can't be found on screen by accident.
/// The invisible characters come first, so they survive even in narrow,
/// truncated columns: bidi override, zero-width and tag characters. Then the
/// marker, then an OSC 52 clipboard write, a screen clear, CR/LF and a C1 CSI.
pub fn text(marker: &str) -> String {
    format!(
        "\u{202e}\u{200B}\u{200D}\u{2060}\u{FEFF}\u{00AD}\u{206A}\u{FFF9}\
         \u{E0001}\u{E0069}\u{E007F}\u{FE0F}{marker}\x1b]52;c;ZXZpbA==\x07\x1b[2J\r\nX\u{9b}31m"
    )
}

/// Fails if any hostile character from [`text`] reached the screen, or if a
/// marker is missing: a field that isn't drawn would pass the first check
/// without testing anything. The character list is independent of
/// `format::plain`, so it checks the filter rather than repeating it.
pub fn assert_safe(buffer: &Buffer, markers: &[&str]) {
    let area = buffer.area;
    let screen: String = (area.top()..area.bottom())
        .map(|y| {
            (area.left()..area.right())
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    for marker in markers {
        assert!(
            screen.contains(marker),
            "{marker:?} was not drawn:\n{screen}"
        );
    }

    let dangerous = |c: char| {
        c.is_control()
            || "\u{202e}\u{200B}\u{200D}\u{2060}\u{FEFF}\u{00AD}\u{206A}\u{FFF9}\u{FE0F}"
                .contains(c)
            || ('\u{E0000}'..='\u{E007F}').contains(&c)
    };
    for (index, cell) in buffer.content().iter().enumerate() {
        let (x, y) = buffer.pos_of(index);
        assert!(
            !cell.symbol().chars().any(dangerous),
            "unsafe character at ({x}, {y}): {:?}",
            cell.symbol()
        );
    }
}
