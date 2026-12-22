//! Drawing an editor.

use ratatui_core::buffer::Buffer;
use ratatui_core::layout::Rect;
use ratatui_core::style::{Color, Modifier, Style};
use ratatui_core::widgets::Widget;

use crate::Editor;
use crate::layout::{Kind, token};

/// Draws an [`Editor`]: its text wrapped at word boundaries, characters
/// that draw nothing as `⟨U+XXXX⟩` tokens in their own style, and the
/// cursor. Scrolls to keep the cursor in sight. With
/// [`Self::line_numbers`], each line's number is drawn in a gutter on the
/// left.
///
/// Nothing from the text reaches the terminal unless it draws something:
/// control characters, bidirectional controls and the like are always
/// drawn as tokens.
#[derive(Debug, Clone)]
pub struct EditorView<'a> {
    editor: &'a Editor,
    style: Style,
    token_style: Style,
    cursor_style: Option<Style>,
    placeholder: Option<(&'a str, Style)>,
    line_numbers: Option<Style>,
}

impl<'a> EditorView<'a> {
    pub fn new(editor: &'a Editor) -> Self {
        Self {
            editor,
            style: Style::new(),
            token_style: Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            cursor_style: Some(Style::new().add_modifier(Modifier::REVERSED)),
            placeholder: None,
            line_numbers: None,
        }
    }

    /// The style of the whole area and its text.
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// The style of tokens, on top of [`Self::style`]. Yellow and bold by
    /// default.
    pub fn token_style(mut self, style: Style) -> Self {
        self.token_style = style;
        self
    }

    /// The style of the cursor's cell. Reversed by default.
    pub fn cursor_style(mut self, style: Style) -> Self {
        self.cursor_style = Some(style);
        self
    }

    /// Don't draw the cursor (e.g. while the editor isn't focused).
    pub fn hide_cursor(mut self) -> Self {
        self.cursor_style = None;
        self
    }

    /// Text shown while the editor is empty. Drawn as it is: pass only
    /// your own text here.
    pub fn placeholder(mut self, text: &'a str, style: Style) -> Self {
        self.placeholder = Some((text, style));
        self
    }

    /// Draw line numbers in a gutter on the left, dark gray. They count
    /// lines, not rows: a line that wraps has its number on its first row
    /// only. The cursor's line has its number in [`Self::style`]. Left out
    /// when the area is too narrow for the gutter and some text.
    pub fn line_numbers(self) -> Self {
        self.line_number_style(Style::new().fg(Color::DarkGray))
    }

    /// [`Self::line_numbers`], in `style` on top of [`Self::style`].
    pub fn line_number_style(mut self, style: Style) -> Self {
        self.line_numbers = Some(style);
        self
    }
}

/// The text a gutter needs room for: the number of the last line, and a
/// space before the text.
fn gutter_width(text: &str) -> u16 {
    let lines = text.bytes().filter(|&b| b == b'\n').count() + 1;
    u16::try_from(lines.to_string().len() + 1).unwrap_or(u16::MAX)
}

impl Widget for EditorView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let editor = self.editor;
        buf.set_style(area, self.style);

        // The gutter, if there is room for it and at least two columns of
        // text (one for text, one kept for the cursor).
        let gutter = self
            .line_numbers
            .map(|style| (gutter_width(editor.text()), style))
            .filter(|&(width, _)| area.width >= width.saturating_add(2));
        let full = area;
        let area = match gutter {
            Some((width, _)) => Rect {
                x: area.x + width,
                width: area.width - width,
                ..area
            },
            None => area,
        };

        editor.columns.set(area.width);
        editor.height.set(area.height);
        let units = editor.units();
        let layout = editor.layout(&units);
        let cursor = layout.place_of(&units, editor.cursor());

        // Scroll just enough to keep the cursor's row in sight.
        let height = usize::from(area.height);
        let mut top = editor.top.get().min(layout.rows.len() - 1);
        if cursor.row < top {
            top = cursor.row;
        } else if cursor.row >= top + height {
            top = cursor.row + 1 - height;
        }
        editor.top.set(top);

        if let Some((width, style)) = gutter {
            let style = self.style.patch(style);
            // A row starts a line if it's the first, or the row before it
            // ends with a line break.
            let starts_line = |row: usize| {
                row == 0
                    || layout.rows[row - 1]
                        .end
                        .checked_sub(1)
                        .is_some_and(|last| units[last].kind == Kind::Newline)
            };
            let cursor_line = (0..=cursor.row).rev().find(|&row| starts_line(row));
            let mut line = 0;
            for index in 0..layout.rows.len().min(top + height) {
                if !starts_line(index) {
                    continue;
                }
                line += 1;
                if index < top {
                    continue;
                }
                let on_cursor = self.cursor_style.is_some() && cursor_line == Some(index);
                let number = format!("{line:>0$}", usize::from(width - 1));
                let y = full.y + (index - top) as u16;
                buf.set_stringn(
                    full.x,
                    y,
                    number,
                    usize::from(width - 1),
                    if on_cursor { self.style } else { style },
                );
            }
        }

        if editor.is_empty()
            && let Some((text, style)) = self.placeholder
        {
            buf.set_stringn(area.x, area.y, text, usize::from(area.width), style);
        }
        let width = usize::from(area.width);
        let token_style = self.style.patch(self.token_style);
        for (y, row) in (area.y..).zip(layout.rows.iter().skip(top).take(height)) {
            for i in row.clone() {
                let (unit, place) = (units[i], layout.place[i]);
                if place.col >= width {
                    continue;
                }
                let x = area.x + place.col as u16;
                let room = width - place.col;
                match unit.kind {
                    Kind::Text => {
                        let text = &editor.text()[unit.start..unit.end];
                        buf.set_stringn(x, y, text, room, self.style);
                    }
                    Kind::Token(c) => {
                        buf.set_stringn(x, y, token(c), room, token_style);
                    }
                    // Blank: the area's style is already there.
                    Kind::Tab | Kind::Newline => {}
                }
            }
        }

        if let Some(style) = self.cursor_style
            && (top..top + height).contains(&cursor.row)
        {
            let x = area.x + cursor.col.min(width - 1) as u16;
            let y = area.y + (cursor.row - top) as u16;
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_style(style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, is_invisible};

    fn draw(editor: &Editor, width: u16, height: u16) -> Buffer {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        EditorView::new(editor).render(area, &mut buf);
        buf
    }

    fn lines(buf: &Buffer) -> Vec<String> {
        let area = buf.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn text_wraps_and_the_cursor_is_drawn() {
        let editor = Editor::new().with_text("the quick brown fox");
        let buf = draw(&editor, 11, 3);
        assert_eq!(lines(&buf), ["the quick", "brown fox", ""]);
        assert!(
            buf[(9, 1)].modifier.contains(Modifier::REVERSED),
            "after \"fox\""
        );
    }

    #[test]
    fn hidden_characters_are_drawn_as_tokens() {
        let editor = Editor::new().with_text("a\u{202E}b\u{200B}");
        let buf = draw(&editor, 30, 1);
        assert_eq!(lines(&buf), ["a⟨U+202E⟩b⟨U+200B⟩"]);
        assert_eq!(buf[(1, 0)].fg, Color::Yellow);
        assert_eq!(buf[(0, 0)].fg, Color::Reset);
    }

    #[test]
    fn emoji_are_drawn_whole() {
        let editor = Editor::new().with_text("ok ❤\u{FE0F} 👍🏽");
        let buf = draw(&editor, 20, 1);
        let drawn: String = lines(&buf).concat();
        assert!(drawn.contains("❤\u{FE0F}"), "{drawn:?}");
        assert!(!drawn.contains('⟨'), "{drawn:?}");
    }

    /// Every character that draws nothing, or moves the terminal, from the
    /// list and beyond: none may reach a cell.
    #[test]
    fn nothing_invisible_reaches_the_terminal() {
        let mut hostile: String = (0u32..0x20)
            .chain(0x7f..0xa0)
            // Line breaks and tabs are text; `\r` becomes a line break.
            .filter(|&c| !matches!(char::from_u32(c), Some('\n' | '\t' | '\r')))
            .filter_map(char::from_u32)
            .collect();
        hostile
            .push_str("\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}");
        hostile.push_str("\u{200B}\u{200C}\u{200D}\u{200E}\u{200F}\u{2060}\u{FEFF}\u{00AD}");
        hostile.push_str("\u{FE0F}\u{E0041}\u{E007F}\u{E0100}\u{034F}\u{3164}\u{0301}");
        let editor = Editor::new().with_text(&format!("x{hostile}y"));
        let buf = draw(&editor, 40, 40);
        for cell in buf.content() {
            for c in cell.symbol().chars() {
                assert!(
                    !is_invisible(c) && c != '\u{0301}',
                    "drawn: U+{:04X}",
                    c as u32
                );
            }
        }
        let drawn: String = lines(&buf).concat();
        assert!(
            drawn.contains("⟨U+001B⟩") && drawn.contains("⟨U+202E⟩"),
            "{drawn}"
        );
        assert_eq!(editor.token_count(), hostile.chars().count());
    }

    #[test]
    fn control_characters_are_tokens_whatever_the_list_says() {
        let editor = Editor::new()
            .with_invisible(|_| false)
            .with_text("a\x1b[2Jb\u{9b}c");
        assert_eq!(lines(&draw(&editor, 40, 1)), ["a⟨U+001B⟩[2Jb⟨U+009B⟩c"]);
    }

    #[test]
    fn the_view_scrolls_to_the_cursor() {
        let mut editor = Editor::new().with_text("0\n1\n2\n3\n4");
        assert_eq!(lines(&draw(&editor, 5, 2)), ["3", "4"]);
        editor.apply(Action::Top);
        assert_eq!(lines(&draw(&editor, 5, 2)), ["0", "1"]);
        editor.apply(Action::Down);
        assert_eq!(lines(&draw(&editor, 5, 2)), ["0", "1"], "no need to scroll");
    }

    fn draw_numbered(editor: &Editor, width: u16, height: u16) -> Buffer {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        EditorView::new(editor)
            .line_numbers()
            .render(area, &mut buf);
        buf
    }

    #[test]
    fn line_numbers_count_lines_not_rows() {
        // 14 columns: 2 for the gutter, 12 for the text.
        let editor = Editor::new().with_text("the quick brown fox\nb");
        let buf = draw_numbered(&editor, 14, 4);
        assert_eq!(lines(&buf), ["1 the quick", "  brown fox", "2 b", ""]);
        assert!(
            buf[(3, 2)].modifier.contains(Modifier::REVERSED),
            "after \"b\""
        );
    }

    #[test]
    fn the_gutter_fits_the_last_line_and_scrolls_with_the_text() {
        let text: Vec<String> = (1..=11).map(|n| n.to_string()).collect();
        let mut editor = Editor::new().with_text(&text.join("\n"));
        assert_eq!(lines(&draw_numbered(&editor, 10, 2)), ["10 10", "11 11"]);
        editor.apply(Action::Top);
        assert_eq!(lines(&draw_numbered(&editor, 10, 2)), [" 1 1", " 2 2"]);
    }

    #[test]
    fn the_cursors_line_number_stands_out() {
        let mut editor = Editor::new().with_text("a\nb");
        editor.apply(Action::Top);
        let buf = draw_numbered(&editor, 10, 2);
        assert_eq!(buf[(0, 0)].fg, Color::Reset);
        assert_eq!(buf[(0, 1)].fg, Color::DarkGray);
    }

    #[test]
    fn no_gutter_without_room_for_text() {
        let editor = Editor::new().with_text("ab");
        // A gutter of 2 would leave 1 column: none.
        assert_eq!(lines(&draw_numbered(&editor, 3, 2)), ["ab", ""]);
        assert_eq!(lines(&draw_numbered(&editor, 4, 2)), ["1 a", "  b"]);
    }

    #[test]
    fn the_placeholder_shows_while_empty() {
        let editor = Editor::new();
        let area = Rect::new(0, 0, 20, 1);
        let mut buf = Buffer::empty(area);
        EditorView::new(&editor)
            .placeholder("Leave a comment", Style::new())
            .render(area, &mut buf);
        assert_eq!(lines(&buf), ["Leave a comment"]);
    }
}
