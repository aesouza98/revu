//! A multi-line text editor widget for [ratatui](https://ratatui.rs) that
//! shows what is really there: characters that draw nothing (bidirectional
//! controls, zero-width spaces, terminal escapes, tag characters) are drawn
//! as marked `⟨U+XXXX⟩` tokens, while emoji built with joiners and
//! variation selectors (❤️, 👩🏽‍💻) are drawn whole.
//!
//! Being built in steps:
//! - [`Editor`]: the text, the cursor and undo; changed with [`Action`]s
//!   or [`Editor::insert_str`] for pastes;
//! - [`is_invisible`]: the default test for characters drawn as tokens.
//!
//! The view that draws it comes next.

mod action;
mod editor;
mod invisible;
mod layout;

pub use action::Action;
pub use editor::Editor;
pub use invisible::is_invisible;
