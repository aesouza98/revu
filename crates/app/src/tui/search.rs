//! Search: the one-line box `/` opens, and finding its text in what revu
//! shows.
//!
//! The text is literal (no patterns, so nothing typed can make a search
//! slow) and its case doesn't matter. It is matched against text as it is
//! drawn, cleaned with [`plain`]: an invisible character can't hide a word
//! from a search, nor make one match where nothing shows. Nothing leaves the
//! machine.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use revu_editor::{Editor, EditorView};
use revu_kernel::text::plain;
use unicode_width::UnicodeWidthStr;

use crate::tui::view::ACCENT;

/// Longer than anyone searches for.
const MAX_CHARS: usize = 100;

/// The search box and its text. While `editing`, it takes the keys;
/// otherwise the search stays applied until it's cleared.
#[derive(Debug)]
pub struct Search {
    pub editor: Editor,
    pub editing: bool,
}

/// What a key in the search box means for the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The text may have changed: search again.
    Typed,
    /// `Enter`: stop typing, keep the search.
    Keep,
    /// `Esc`: drop the search.
    Clear,
    /// A key the box doesn't take: the screen may use it (moving through
    /// the results while typing).
    Pass,
}

impl Search {
    pub fn new() -> Self {
        Self {
            editor: Editor::new()
                .with_invisible(revu_kernel::text::is_hidden)
                .with_max_chars(MAX_CHARS),
            editing: true,
        }
    }

    /// What to look for; `None` while there's nothing visible to look for.
    pub fn needle(&self) -> Option<Needle> {
        Needle::new(self.editor.text())
    }

    /// The text as typed, cleaned: for saying what was searched.
    pub fn shown(&self) -> String {
        plain(self.editor.text())
    }

    /// One line: pasted line breaks go.
    pub fn paste(&mut self, text: &str) {
        let line: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
        self.editor.insert_str(&line);
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Outcome {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            // The editor's own Ctrl keys (word moves, undo) still work.
            return if self.editor.handle_key(key) {
                Outcome::Typed
            } else {
                Outcome::Pass
            };
        }
        match key.code {
            KeyCode::Enter => Outcome::Keep,
            KeyCode::Esc => Outcome::Clear,
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Tab
            | KeyCode::BackTab => Outcome::Pass,
            _ => {
                self.editor.handle_key(key);
                Outcome::Typed
            }
        }
    }
}

impl Default for Search {
    fn default() -> Self {
        Self::new()
    }
}

/// The search line: `/`, the text (with the cursor while typing), and
/// `note` on the right.
pub fn draw_line(frame: &mut Frame, area: Rect, search: &Search, placeholder: &str, note: &str) {
    let [label, text, right] = Layout::horizontal([
        Constraint::Length(3),
        Constraint::Min(8),
        Constraint::Length(note.width() as u16),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(" /").style(Style::new().fg(ACCENT).bold()),
        label,
    );
    let mut editor =
        EditorView::new(&search.editor).placeholder(placeholder, Style::new().dark_gray());
    if !search.editing {
        editor = editor.hide_cursor();
    }
    frame.render_widget(editor, text);
    frame.render_widget(Paragraph::new(note.to_owned()).dark_gray(), right);
}

/// Where a search found something.
pub const FOUND: Style = Style::new().fg(Color::Black).bg(Color::Yellow);

/// `shown` (already cleaned) in `style`, with what `needle` finds marked.
pub fn marked(shown: String, needle: Option<&Needle>, style: Style) -> Line<'static> {
    let Some(needle) = needle else {
        return Line::styled(shown, style);
    };
    let mut spans = Vec::new();
    let mut from = 0;
    for found in needle.find_in(&shown) {
        spans.push(Span::styled(shown[from..found.start].to_string(), style));
        spans.push(Span::styled(shown[found.clone()].to_string(), FOUND));
        from = found.end;
    }
    spans.push(Span::styled(shown[from..].to_string(), style));
    Line::from(spans)
}

/// A row's text, as drawn: its spans, end to end.
pub fn row_text(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

/// `line` (already cleaned) with what `needle` finds marked, its spans'
/// own styles kept around the marks. A mark may cross spans.
pub fn mark_line(line: &Line<'static>, needle: &Needle) -> Line<'static> {
    let text = row_text(line);
    let found = needle.find_in(&text);
    if found.is_empty() {
        return line.clone();
    }
    let mut spans = Vec::new();
    let mut at = 0;
    for span in &line.spans {
        let (start, end) = (at, at + span.content.len());
        at = end;
        let mut cut = start;
        for range in &found {
            let (from, to) = (range.start.max(start), range.end.min(end));
            if from >= to {
                continue;
            }
            if cut < from {
                spans.push(Span::styled(text[cut..from].to_owned(), span.style));
            }
            spans.push(Span::styled(
                text[from..to].to_owned(),
                span.style.patch(FOUND),
            ));
            cut = to;
        }
        if cut < end {
            spans.push(Span::styled(text[cut..end].to_owned(), span.style));
        }
    }
    let mut marked = line.clone();
    marked.spans = spans;
    marked
}

/// Search text, ready to find: cleaned and folded to lower case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Needle(String);

impl Needle {
    /// `None` when `text` has nothing visible.
    pub fn new(text: &str) -> Option<Self> {
        let folded = fold(&plain(text)).0;
        (!folded.trim().is_empty()).then_some(Self(folded))
    }

    /// Whether `shown` (text as drawn, already cleaned) contains it.
    pub fn is_in(&self, shown: &str) -> bool {
        self.is_in_folded(&Self::fold(shown))
    }

    /// `shown` (text as drawn, already cleaned) as searched: in lower case.
    /// To search the same text many times, fold it once with this and use
    /// [`Needle::is_in_folded`].
    pub fn fold(shown: &str) -> String {
        fold(shown).0
    }

    /// Whether text already folded with [`Needle::fold`] contains it.
    pub fn is_in_folded(&self, folded: &str) -> bool {
        folded.contains(&self.0)
    }

    /// Where it is in `shown`, as byte ranges of `shown`, in order and
    /// apart.
    pub fn find_in(&self, shown: &str) -> Vec<Range<usize>> {
        let (folded, starts) = fold(shown);
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(at) = folded[from..].find(&self.0) {
            let start = from + at;
            let end = start + self.0.len();
            // `starts` maps each folded byte back to the character it came
            // from, so a match covers whole characters of `shown`: up to
            // the end of the one its last byte came from, even when the
            // match ends inside what that character lowered to ('İ' is
            // "i̇": a search for "i" marks the whole 'İ').
            let last = starts[end - 1];
            let to = last + shown[last..].chars().next().map_or(0, char::len_utf8);
            found.push(starts[start]..to);
            // Go on after that character: a match starting inside it would
            // overlap this one.
            from = end;
            while from < folded.len() && starts[from] < to {
                from += 1;
            }
        }
        found
    }
}

/// `text` in lower case, and for each of its bytes (and one past the end)
/// where the character it came from starts in `text`. Lower-casing can
/// change a character's length, so ranges are mapped through this.
fn fold(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut starts = Vec::with_capacity(text.len() + 1);
    for (at, c) in text.char_indices() {
        for lower in c.to_lowercase() {
            let before = folded.len();
            folded.push(lower);
            starts.extend(std::iter::repeat_n(at, folded.len() - before));
        }
    }
    starts.push(text.len());
    (folded, starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn case_doesnt_matter_and_text_is_literal() {
        let needle = Needle::new("GRPC").unwrap();
        assert!(needle.is_in("Move to gRPC"));
        assert!(!needle.is_in("Move to rpc"));
        let pattern = Needle::new("a.*b").unwrap();
        assert!(!pattern.is_in("axxb"));
        assert!(pattern.is_in("see a.*b"));
    }

    #[test]
    fn nothing_visible_is_no_search() {
        assert_eq!(Needle::new(""), None);
        assert_eq!(Needle::new("   "), None);
        assert_eq!(Needle::new("\u{200B}\u{202E}"), None);
    }

    #[test]
    fn hidden_characters_neither_hide_nor_make_a_match() {
        // Typed with a zero-width space, it still finds the shown word.
        let needle = Needle::new("gr\u{200B}pc").unwrap();
        assert!(needle.is_in(&plain("g\u{200B}rpc")));
        // A title that hides a word between invisible characters shows it
        // joined, and is found as shown.
        assert!(Needle::new("grpc").unwrap().is_in(&plain("gr\u{2060}pc")));
    }

    #[test]
    fn matches_are_ranges_of_the_shown_text() {
        let needle = Needle::new("ab").unwrap();
        assert_eq!(needle.find_in("xAbyab"), [1..3, 4..6]);
        assert_eq!(needle.find_in("ababab"), [0..2, 2..4, 4..6]);
        assert!(needle.find_in("a b").is_empty());
    }

    #[test]
    fn ranges_hold_when_lower_case_changes_length() {
        // 'İ' (2 bytes) lowers to "i̇" (3 bytes): ranges still land on
        // character boundaries of the original.
        let shown = "İstanbul and istanbul";
        let needle = Needle::new("stanbul").unwrap();
        let found = needle.find_in(shown);
        assert_eq!(found.len(), 2);
        for range in &found {
            assert_eq!(&shown[range.clone()], "stanbul");
        }
        let whole = Needle::new("i̇stanbul").unwrap();
        assert_eq!(&shown[whole.find_in(shown)[0].clone()], "İstanbul");
    }

    #[test]
    fn a_match_ending_inside_a_character_marks_all_of_it() {
        // 'İ' lowers to "i̇": "i" matches its first part only. The mark
        // still covers the whole 'İ', not nothing.
        let marks = |needle: &Needle, shown: &'static str| -> Vec<&'static str> {
            needle
                .find_in(shown)
                .into_iter()
                .map(|r| &shown[r])
                .collect()
        };
        let needle = Needle::new("i").unwrap();
        assert_eq!(marks(&needle, "İstanbul"), ["İ"]);
        assert_eq!(needle.find_in("İİ"), [0..2, 2..4]);
        assert_eq!(needle.find_in("xİi"), [1..3, 3..4]);
        // A match across characters marks each of them whole.
        let across = Needle::new("i̇i").unwrap();
        assert_eq!(marks(&across, "İİİ"), ["İİ"]);
        // A match starting inside a character already marked is skipped,
        // so the marks stay in order and apart: the dot then "i" is found
        // at the first 'İ' (marking two) and again inside the second.
        let dotted = Needle::new("\u{307}i").unwrap();
        assert_eq!(marks(&dotted, "İİİ"), ["İİ"]);
        let line = marked("aİb".to_owned(), Some(&needle), Style::new());
        let texts: Vec<&str> = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(texts, ["a", "İ", "b"]);
    }

    /// A small pseudo-random generator, so the test is the same every run.
    fn pick(seed: &mut u64, n: usize) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % n as u64) as usize
    }

    #[test]
    fn marks_are_whole_characters_in_order_and_apart() {
        // Characters whose lower case is longer ('İ'), shorter (the Kelvin
        // sign), different ('ẞ', 'Σ') or the same, and a combining dot.
        let alphabet = [
            'İ', 'i', '\u{307}', 'a', 'A', 'ß', 'ẞ', 'Σ', 'σ', '\u{212A}', 'k', ' ',
        ];
        let mut seed = 0x2545_F491_4F6C_DD1D;
        for _ in 0..20_000 {
            let len = 1 + pick(&mut seed, 12);
            let shown: String = (0..len)
                .map(|_| alphabet[pick(&mut seed, alphabet.len())])
                .collect();
            let len = 1 + pick(&mut seed, 3);
            let text: String = (0..len)
                .map(|_| alphabet[pick(&mut seed, alphabet.len())])
                .collect();
            let Some(needle) = Needle::new(&text) else {
                continue;
            };
            let found = needle.find_in(&shown);
            let mut after = 0;
            for range in &found {
                let case = format!("{text:?} in {shown:?}: {found:?}");
                assert!(range.start >= after && range.start < range.end, "{case}");
                assert!(shown.is_char_boundary(range.start), "{case}");
                assert!(shown.is_char_boundary(range.end), "{case}");
                after = range.end;
            }
            assert_eq!(
                needle.is_in(&shown),
                !found.is_empty(),
                "{text:?} in {shown:?}"
            );
        }
    }

    #[test]
    fn the_box_takes_text_enter_keeps_esc_clears() {
        let mut search = Search::new();
        assert_eq!(search.on_key(key(KeyCode::Char('q'))), Outcome::Typed);
        assert_eq!(search.editor.text(), "q", "q is text here, not quit");
        assert_eq!(search.on_key(key(KeyCode::Down)), Outcome::Pass);
        assert_eq!(search.on_key(key(KeyCode::Enter)), Outcome::Keep);
        assert_eq!(search.on_key(key(KeyCode::Esc)), Outcome::Clear);
    }

    #[test]
    fn marks_keep_each_spans_style_and_may_cross_spans() {
        let line = Line::from(vec![
            Span::raw("ab").bold(),
            Span::raw("cd").green(),
            Span::raw("ab"),
        ]);
        let marked = mark_line(&line, &Needle::new("bc").unwrap());
        let parts: Vec<(&str, bool)> = marked
            .spans
            .iter()
            .map(|s| (s.content.as_ref(), s.style.bg == Some(Color::Yellow)))
            .collect();
        assert_eq!(
            parts,
            [
                ("a", false),
                ("b", true),
                ("c", true),
                ("d", false),
                ("ab", false)
            ]
        );
        assert!(
            marked.spans[1]
                .style
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD)
        );
        assert_eq!(marked.spans[3].style.fg, Some(Color::Green));
        assert_eq!(row_text(&marked), "abcdab");
        // Nothing found: the line as it was.
        assert_eq!(mark_line(&line, &Needle::new("zz").unwrap()), line);
    }

    #[test]
    fn a_paste_is_one_line() {
        let mut search = Search::new();
        search.paste("one\ntwo\r\n");
        assert_eq!(search.editor.text(), "onetwo");
        assert_eq!(search.shown(), "onetwo");
    }
}
