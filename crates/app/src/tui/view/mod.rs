mod files;
pub mod format;
#[cfg(test)]
pub mod hostile;
mod pull_request;

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

pub use files::DiffLayout;
pub use pull_request::SummaryCache;

use super::app::{App, Screen};
use super::inbox;
use super::state::PullRequestTab;

pub const ACCENT: Color = Color::Cyan;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn spinner(app: &App) -> &'static str {
    SPINNER[app.spinner % SPINNER.len()]
}

pub fn draw(frame: &mut Frame, app: &App) {
    let [body, status] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
    match &app.screen {
        Screen::Inbox => inbox::draw(frame, body, app),
        Screen::PullRequest(screen) => pull_request::draw(frame, body, app, screen),
    }
    draw_status(frame, status, app);
    if let (Screen::Inbox, Some(menu)) = (&app.screen, app.inbox.sort_menu) {
        inbox::draw_sort_menu(frame, menu, app.inbox.sort);
    }
    if app.show_help {
        draw_help(frame, help(app));
    }
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let version = concat!("revu v", env!("CARGO_PKG_VERSION"), " ");
    let [left, right] =
        Layout::horizontal([Constraint::Min(1), Constraint::Length(version.len() as u16)])
            .areas(area);

    let line = match &app.status {
        Some(status) if status.is_error => {
            Line::from(format!(" {}", format::plain(&status.text))).red()
        }
        Some(status) => Line::from(format!(" {}", format::plain(&status.text))),
        None => match app.screen {
            Screen::Inbox => hints(inbox::HINTS),
            Screen::PullRequest(ref screen) => match screen.tab {
                PullRequestTab::Summary => hints(&[
                    ("j/k", "scroll"),
                    ("Tab", "files"),
                    ("o", "open in browser"),
                    ("r", "refresh"),
                    ("?", "help"),
                    ("q", "back"),
                ]),
                PullRequestTab::Files => hints(&[
                    ("j/k", "line"),
                    ("n/p", "file"),
                    ("f", "file list"),
                    ("c", "comments"),
                    ("Tab", "summary"),
                    ("o", "open in browser"),
                    ("?", "help"),
                    ("q", "back"),
                ]),
            },
        },
    };
    frame.render_widget(Paragraph::new(line), left);
    frame.render_widget(Paragraph::new(version).dark_gray().right_aligned(), right);
}

fn hints(pairs: &[(&str, &str)]) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, (key, action)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  ").dark_gray());
        }
        spans.push(Span::styled(
            key.to_string(),
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(format!(" {action}")).dark_gray());
    }
    Line::from(spans)
}

const SUMMARY_HELP: &[(&str, &str)] = &[
    ("j / k, ↓ / ↑", "scroll"),
    ("PgDn / PgUp, Space", "scroll a page"),
    ("g / G", "top / bottom"),
    ("Tab, 1 2", "switch tabs"),
    ("o", "open the pull request in the browser"),
    ("r", "refresh"),
    ("?", "this help"),
    ("q, Esc", "back to the inbox"),
    ("Ctrl+C", "quit"),
];

const FILES_HELP: &[(&str, &str)] = &[
    ("j / k, ↓ / ↑", "move the line cursor"),
    ("Ctrl+d / Ctrl+u", "half a page down / up"),
    ("PgDn / PgUp, Space", "a page down / up"),
    ("g / G", "first / last line"),
    ("n / p, ] / [", "next / previous file"),
    ("f", "show or hide the file list"),
    ("c", "show or hide comments"),
    ("Tab, 1 2", "switch tabs"),
    ("o", "open the pull request in the browser"),
    ("r", "refresh"),
    ("?", "this help"),
    ("q, Esc", "back to the inbox"),
    ("Ctrl+C", "quit"),
];

fn help(app: &App) -> &'static [(&'static str, &'static str)] {
    match app.screen {
        Screen::Inbox => inbox::HELP,
        Screen::PullRequest(ref screen) => match screen.tab {
            PullRequestTab::Summary => SUMMARY_HELP,
            PullRequestTab::Files => FILES_HELP,
        },
    }
}

fn draw_help(frame: &mut Frame, help: &[(&str, &str)]) {
    let width = 58;
    let height = help.len() as u16 + 4;
    let area = centered(frame.area(), width, height);
    let lines: Vec<Line> = help
        .iter()
        .map(|(keys, action)| {
            Line::from(vec![
                Span::styled(format!(" {keys:<20}"), Style::new().fg(ACCENT).bold()),
                Span::raw(*action),
            ])
        })
        .collect();
    let block = Block::bordered()
        .title(" Keys ")
        .title_bottom(Line::from(" any key to close ").right_aligned())
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

pub(crate) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    area
}
