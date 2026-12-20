mod files;
mod format;
#[cfg(test)]
pub mod hostile;
mod inbox;
mod pull_request;
mod sort_menu;

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

pub use files::DiffLayout;
pub use pull_request::SummaryCache;

use super::app::{App, Screen};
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
        sort_menu::draw(frame, menu, app.inbox.sort);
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
            Screen::Inbox => hints(&[
                ("j/k", "move"),
                ("Enter", "open"),
                ("Tab", "filter"),
                ("s", "sort"),
                ("o", "open in browser"),
                ("r", "refresh"),
                ("?", "help"),
                ("q", "quit"),
            ]),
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

const INBOX_HELP: &[(&str, &str)] = &[
    ("j / k, ↓ / ↑", "move the selection"),
    ("PgDn / PgUp", "move a page"),
    ("g / G", "first / last"),
    ("Enter", "open the pull request"),
    ("Tab / Shift+Tab", "next / previous filter"),
    ("1 2 3 …", "jump to a filter by its number"),
    ("s", "sort by a column, or reverse it"),
    ("o", "open the pull request in the browser"),
    ("r", "refresh this filter"),
    ("?", "this help"),
    ("q, Esc, Ctrl+C", "quit"),
];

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
        Screen::Inbox => INBOX_HELP,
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

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    area
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use revu_kernel::{PullRequestRef, WebUrl};
    use revu_pull_requests::domain::{
        CiStatus, InboxFilter, InboxPage, PullRequestSummary, ReviewDecision, SortColumn,
    };

    use super::*;
    use crate::tui::app::Status;
    use crate::tui::msg::Msg;
    use crate::tui::update::update;

    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(120, 12)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn pr(
        number: u64,
        title: &str,
        decision: Option<ReviewDecision>,
        is_draft: bool,
    ) -> PullRequestSummary {
        let id = PullRequestRef::new("acme/api".parse().unwrap(), number).unwrap();
        let url = WebUrl::pull_request("github.com", &id).unwrap();
        PullRequestSummary {
            id,
            url,
            title: title.into(),
            author: "octocat".into(),
            is_draft,
            updated_at: Timestamp::now() - SignedDuration::from_hours(3),
            additions: 120,
            deletions: 7,
            review_decision: decision,
            ci: (!is_draft).then_some(CiStatus::Failed),
        }
    }

    #[test]
    fn inbox_shows_tabs_rows_and_hints() {
        let mut app = App::new();
        app.start();
        let items = vec![
            pr(
                42,
                "Add rate limiting",
                Some(ReviewDecision::ChangesRequested),
                false,
            ),
            pr(7, "Spike: new cache", None, true),
        ];
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(InboxPage {
                    total_matches: items.len(),
                    pull_requests: items,
                    warnings: vec![],
                }),
            },
        );

        let screen = render(&app);
        for expected in [
            " revu ",
            "1 Review requested (2)",
            "2 Involved",
            "4 My repos",
            "acme/api#42",
            "Add rate limiting",
            "octocat",
            "+120 −7",
            "✗ failed",
            "✗ changes",
            "3h",
            "[draft] Spike: new cache",
            "j/k move",
            "revu v0.1.0",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in:\n{screen}"
            );
        }
    }

    fn load(app: &mut App, page: InboxPage) {
        update(
            app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page),
            },
        );
    }

    #[test]
    fn the_sort_menu_and_header_show_the_sort() {
        let mut app = App::new();
        app.start();
        load(
            &mut app,
            InboxPage {
                pull_requests: vec![pr(1, "One", None, false)],
                total_matches: 1,
                warnings: vec![],
            },
        );
        assert!(render(&app).contains("Age ▲"));

        app.inbox.open_sort_menu();
        let screen = render(&app);
        for expected in [
            "Sort by",
            " 1   Pull request",
            " 6 ▲ Age",
            "Age          oldest first",
            "Review       changes requested first",
            "Enter or 1–6 · again reverses · Esc",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in:\n{screen}"
            );
        }
        // CI can't be sorted by: see `CiStatus`.
        assert!(!screen.contains(" 7 "), "{screen}");

        app.inbox.sort_by(SortColumn::Changes);
        app.inbox.sort_by(SortColumn::Changes);
        let screen = render(&app);
        assert!(!screen.contains("Sort by"), "{screen}");
        assert!(screen.contains("Changes ▼"), "{screen}");
        assert!(!screen.contains("Age ▲"), "{screen}");

        app.inbox.open_sort_menu();
        let screen = render(&app);
        assert!(
            screen.contains(" 4 ▼ Changes      smallest first"),
            "{screen}"
        );
        assert!(
            screen.contains(" 6   Age          youngest first"),
            "{screen}"
        );
    }

    #[test]
    fn incomplete_lists_say_so() {
        let mut app = App::new();
        app.start();
        load(
            &mut app,
            InboxPage {
                pull_requests: vec![pr(1, "One", None, false)],
                total_matches: 120,
                warnings: vec![],
            },
        );
        let screen = render(&app);
        assert!(screen.contains("1 Review requested (1+)"), "{screen}");
        assert!(screen.contains("Showing 1 of 120 matches"), "{screen}");
    }

    #[test]
    fn hidden_results_are_explained() {
        let mut app = App::new();
        app.start();
        load(
            &mut app,
            InboxPage {
                pull_requests: vec![],
                total_matches: 2,
                warnings: vec!["Resource protected by SAML".into(), "other".into()],
            },
        );
        let screen = render(&app);
        assert!(
            screen.contains("⚠ Some results are hidden: Resource protected by SAML (+1 more)"),
            "{screen}"
        );
    }

    /// Every piece of other people's text on the inbox screen: title,
    /// author, GitHub warnings, load errors and the status line.
    #[test]
    fn untrusted_text_cannot_inject_terminal_sequences() {
        let mut app = App::new();
        app.start();
        let mut item = pr(1, &hostile::text("«ti»"), None, false);
        item.author = hostile::text("«au»");
        load(
            &mut app,
            InboxPage {
                pull_requests: vec![item],
                total_matches: 1,
                warnings: vec![hostile::text("«wa»")],
            },
        );
        app.status = Some(Status::error(hostile::text("«st»")));
        hostile::assert_safe(&render_buffer(&app), &["«ti»", "«au»", "«wa»", "«st»"]);

        // A failed load on a tab that has nothing to show yet.
        let mut app = App::new();
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Err(hostile::text("«er»")),
            },
        );
        hostile::assert_safe(&render_buffer(&app), &["«er»"]);
    }

    fn render_buffer(app: &App) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(110, 12)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn failed_tab_explains_and_offers_retry() {
        let mut app = App::new();
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Err("rate limited".into()),
            },
        );
        let screen = render(&app);
        assert!(
            screen.contains("Could not load pull requests: rate limited"),
            "{screen}"
        );
        assert!(screen.contains("Press r to retry"), "{screen}");
    }

    /// The tab bar's row, `width` columns wide, with every tab showing
    /// "(50+)", the widest a count gets.
    fn full_tab_bar(filters: Vec<InboxFilter>, width: u16) -> String {
        let mut app = App::with_filters(filters.clone());
        app.start();
        for filter in filters {
            update(
                &mut app,
                Msg::InboxLoaded {
                    filter,
                    result: Ok(InboxPage {
                        total_matches: 1_000,
                        pull_requests: (1..=50).map(|n| pr(n, "A", None, false)).collect(),
                        warnings: vec![],
                    }),
                },
            );
        }
        let mut terminal = Terminal::new(TestBackend::new(width, 12)).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..width).map(|x| buffer[(x, 0)].symbol()).collect()
    }

    #[test]
    fn every_filter_tab_fits_in_80_columns() {
        let tabs = full_tab_bar(InboxFilter::ALL.to_vec(), 80);
        assert!(tabs.contains("1 Requested (50+)"), "{tabs:?}");
        assert!(tabs.contains("4 My repos (50+)"), "{tabs:?}");
        // With room, the full labels.
        let wide = full_tab_bar(InboxFilter::ALL.to_vec(), 120);
        assert!(wide.contains("1 Review requested (50+)"), "{wide:?}");
    }

    #[test]
    fn five_tabs_fit_in_80_columns_with_the_active_count() {
        let mut filters = vec![InboxFilter::Favourites];
        filters.extend(InboxFilter::ALL);
        let tabs = full_tab_bar(filters, 80);
        assert!(tabs.contains("1 Favourites (50+)"), "{tabs:?}");
        assert!(tabs.contains("5 My repos"), "{tabs:?}");
        assert!(!tabs.contains("My repos ("), "{tabs:?}");
    }
}
