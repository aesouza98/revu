//! The sort menu: a popup over the PR list to pick the column it's sorted
//! by, and the ▲ / ▼ marker the list's header shares with it.

use ratatui::Frame;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use revu_pull_requests::domain::{InboxSort, SortColumn, SortDirection};

use super::SortMenu;
use crate::tui::view::{ACCENT, centered};

pub fn draw(frame: &mut Frame, menu: SortMenu, sort: InboxSort) {
    let lines: Vec<Line> = SortColumn::ALL
        .iter()
        .enumerate()
        .map(|(i, &column)| {
            // The marker says how the list is sorted now; the hint, what
            // picking this entry would do.
            let next = sort.pick(column);
            let marker = if column == sort.column {
                arrow(sort.direction)
            } else {
                " "
            };
            let line = Line::from(vec![
                Span::styled(format!(" {} ", i + 1), Style::new().fg(ACCENT).bold()),
                Span::raw(format!("{marker} {:<13}", column.label())),
                Span::raw(describe(column, next.direction)).dark_gray(),
            ]);
            if i == menu.cursor {
                line.style(Style::new().bg(Color::DarkGray).bold())
            } else {
                line
            }
        })
        .collect();
    let height = lines.len() as u16 + 2;
    let area = centered(frame.area(), 54, height);
    let block = Block::bordered()
        .title(" Sort by ")
        .title_bottom(
            Line::from(format!(
                " Enter or 1–{} · again reverses · Ctrl+S save · Esc ",
                SortColumn::ALL.len()
            ))
            .right_aligned(),
        )
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// ▲ ascending, ▼ descending.
pub fn arrow(direction: SortDirection) -> &'static str {
    match direction {
        SortDirection::Ascending => "▲",
        SortDirection::Descending => "▼",
    }
}

/// What sorting by `column` in `direction` looks like.
fn describe(column: SortColumn, direction: SortDirection) -> &'static str {
    use SortDirection::{Ascending, Descending};
    match (column, direction) {
        (SortColumn::PullRequest | SortColumn::Title | SortColumn::Author, Ascending) => "A to Z",
        (SortColumn::PullRequest | SortColumn::Title | SortColumn::Author, Descending) => "Z to A",
        (SortColumn::Changes, Ascending) => "smallest first",
        (SortColumn::Changes, Descending) => "largest first",
        (SortColumn::Ci, Ascending) => "failed first",
        (SortColumn::Ci, Descending) => "failed last",
        (SortColumn::Review, Ascending) => "changes requested first",
        (SortColumn::Review, Descending) => "changes requested last",
        (SortColumn::Age, Ascending) => "youngest first",
        (SortColumn::Age, Descending) => "oldest first",
    }
}
