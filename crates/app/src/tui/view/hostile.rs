//! Test kit for untrusted text. Views clean text when they draw it
//! (`format::plain`), so every screen's tests must feed it [`TEXT`] wherever
//! other people's words appear and check the result with [`assert_safe`].

use ratatui::buffer::Buffer;

/// Text a hostile PR author could write. The invisible characters come
/// first, so they survive even in narrow, truncated columns: bidi override,
/// zero-width and tag characters, then an OSC 52 clipboard write, a screen
/// clear, CR/LF and a C1 CSI.
pub const TEXT: &str = "\u{202e}\u{200B}\u{200D}\u{2060}\u{FEFF}\u{00AD}\u{206A}\u{FFF9}\
                        \u{E0001}\u{E0069}\u{E007F}\u{FE0F}x\x1b]52;c;ZXZpbA==\x07\x1b[2J\r\nX\u{9b}31m";

/// Fails if any hostile character from [`TEXT`] reached the screen. The
/// list is independent of `format::plain`, so it checks the filter rather
/// than repeating it.
pub fn assert_safe(buffer: &Buffer) {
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
