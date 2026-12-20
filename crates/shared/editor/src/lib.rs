//! A multi-line text editor widget for [ratatui](https://ratatui.rs) that
//! shows what is really there: characters that draw nothing (bidirectional
//! controls, zero-width spaces, terminal escapes, tag characters) are drawn
//! as marked `⟨U+XXXX⟩` tokens, while emoji built with joiners and
//! variation selectors (❤️, 👩🏽‍💻) are drawn whole.
//!
//! Being built in steps: this part decides what each piece of the text
//! draws as ([`is_invisible`]) and how lines wrap. The editor and its view
//! follow.

mod invisible;
// Used by the editor, which comes next; until then only by its tests.
#[allow(dead_code)]
mod layout;

pub use invisible::is_invisible;
