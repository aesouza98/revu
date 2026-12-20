//! Drawing the compose window, over the pull request.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use revu_editor::EditorView;

use super::{Compose, NoticeKind};
use crate::tui::app::App;
use crate::tui::view::format::plain;
use crate::tui::view::{ACCENT, centered, spinner};

pub fn draw(frame: &mut Frame, area: Rect, app: &App, compose: &Compose) {
    let width = area.width.saturating_sub(4).clamp(20, 100).min(area.width);
    let height = (area.height * 2 / 3).max(8).min(area.height);
    let window = centered(area, width, height);
    // The target names the repository and number, so Ctrl+S says where
    // the comment goes. Both are validated: no free text in the title.
    let keys = if compose.posting {
        format!(" {} posting… ", spinner(app))
    } else {
        format!(
            " Ctrl+S post to {} · Esc close (kept) · Ctrl+D discard ",
            compose.target
        )
    };
    let block = Block::bordered()
        .title(format!(" Comment on {} ", compose.target).bold())
        .title_bottom(Line::from(keys).right_aligned())
        .border_style(Style::new().fg(ACCENT));
    let inner = block.inner(window);
    frame.render_widget(Clear, window);
    frame.render_widget(block, window);

    // Two lines: GitHub's answer and the questions can be long.
    let [text, notice] = Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).areas(inner);
    let mut editor = EditorView::new(&compose.editor)
        .placeholder("Write a comment. Markdown works.", Style::new().dark_gray());
    if compose.posting {
        editor = editor.hide_cursor();
    }
    frame.render_widget(editor, text);

    // GitHub's reasons come from outside: cleaned like any other text.
    let line = match &compose.notice {
        Some(notice) => {
            let line = Line::from(plain(&notice.text));
            match notice.kind {
                NoticeKind::Ask => line.yellow(),
                NoticeKind::Error => line.red(),
            }
        }
        None => match compose.editor.token_count() {
            0 => Line::default(),
            n => Line::from(format!(
                "{n} hidden character{}, shown as ⟨U+…⟩",
                if n == 1 { "" } else { "s" }
            ))
            .yellow(),
        },
    };
    frame.render_widget(Paragraph::new(line).wrap(Wrap { trim: true }), notice);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use revu_review::domain::PostError;

    use super::*;
    use crate::tui::fixtures;
    use crate::tui::view::hostile;

    fn render(compose: &Compose) -> Buffer {
        let app = App::new();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| draw(frame, frame.area(), &app, compose))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    fn screen(buffer: &Buffer) -> String {
        let area = buffer.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_window_names_where_the_comment_goes() {
        let compose = Compose::new(fixtures::id(7));
        let shown = screen(&render(&compose));
        assert!(shown.contains("Comment on acme/api#7"), "{shown}");
        assert!(shown.contains("Ctrl+S post to acme/api#7"), "{shown}");
        assert!(shown.contains("Write a comment."), "{shown}");
    }

    #[test]
    fn pasted_hostile_text_is_shown_as_tokens_and_counted() {
        let mut compose = Compose::new(fixtures::id(7));
        compose.paste(&hostile::text("«pasted»"));
        let buffer = render(&compose);
        hostile::assert_safe(&buffer, &["«pasted»"]);
        let shown = screen(&buffer);
        assert!(shown.contains("⟨U+202E⟩"), "{shown}");
        assert!(shown.contains("hidden characters, shown as"), "{shown}");
    }

    #[test]
    fn githubs_reason_is_cleaned() {
        let mut compose = Compose::new(fixtures::id(7));
        compose.paste("LGTM");
        compose.failed(&PostError::Refused(hostile::text("«reason»")));
        hostile::assert_safe(&render(&compose), &["«reason»"]);
    }
}
