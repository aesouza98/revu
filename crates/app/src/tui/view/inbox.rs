use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, TableState, Tabs, Wrap};
use revu_pull_requests::domain::{
    CiStatus, InboxSort, PullRequestSummary, ReviewDecision, SortColumn, SortDirection,
};

use super::format::{self, plain};
use super::{ACCENT, centered, spinner};
use crate::tui::state::{App, InboxTab, LoadState, SortMenu};

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let [header, list] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
    draw_header(frame, header, app);
    draw_list(frame, list, app);
    if let Some(menu) = app.inbox.sort_menu {
        draw_sort_menu(frame, menu, app.inbox.sort);
    }
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let [brand, tabs] = Layout::horizontal([Constraint::Length(7), Constraint::Min(1)]).areas(area);
    frame.render_widget(
        Paragraph::new(" revu ").style(Style::new().fg(Color::Black).bg(ACCENT).bold()),
        brand,
    );

    let titles = app.inbox.tabs.iter().enumerate().map(|(i, tab)| {
        let count = match tab.load {
            LoadState::Loaded if tab.page.is_complete() => format!(" ({})", tab.items().len()),
            LoadState::Loaded => format!(" ({}+)", tab.items().len()),
            _ => String::new(),
        };
        format!("{} {}{count}", i + 1, tab.filter.label())
    });
    let tabs_widget = Tabs::new(titles)
        .select(app.inbox.active)
        .style(Style::new().dark_gray())
        .highlight_style(Style::new().fg(ACCENT).bold().underlined())
        .divider("·");
    frame.render_widget(tabs_widget, tabs);
}

fn draw_list(frame: &mut Frame, area: Rect, app: &App) {
    let tab = app.inbox.active();
    let refreshing = tab.load == LoadState::Loading && !tab.items().is_empty();
    let title = if refreshing {
        format!(" {} {} refreshing ", tab.filter.label(), spinner(app))
    } else {
        format!(" {} ", tab.filter.label())
    };
    let mut block = Block::bordered()
        .title(title)
        .border_style(Style::new().dark_gray());
    if let Some(note) = completeness_note(tab) {
        block = block.title_bottom(note);
    }

    if tab.items().is_empty() {
        let message = empty_message(tab, app);
        frame.render_widget(
            Paragraph::new(message)
                .wrap(Wrap { trim: true })
                .block(block),
            area,
        );
        return;
    }

    let now = Timestamp::now();
    let rows = tab.items().iter().map(|pr| row(pr, now));
    let widths = [
        Constraint::Max(28),
        Constraint::Min(24),
        Constraint::Max(16),
        Constraint::Length(13),
        Constraint::Length(9),
        Constraint::Length(12),
        Constraint::Length(5),
    ];
    let sort = app.inbox.sort;
    let title = |column: SortColumn| {
        if column == sort.column {
            format!("{} {}", column.label(), arrow(sort.direction))
        } else {
            column.label().to_string()
        }
    };
    // CI can't be sorted by: see `CiStatus`.
    let header = Row::new([
        title(SortColumn::PullRequest),
        title(SortColumn::Title),
        title(SortColumn::Author),
        title(SortColumn::Changes),
        "CI".to_string(),
        title(SortColumn::Review),
        title(SortColumn::Age),
    ])
    .style(Style::new().dark_gray().add_modifier(Modifier::BOLD));
    let table = Table::new(rows, widths)
        .header(header)
        .block(block)
        .column_spacing(2)
        .row_highlight_style(Style::new().bg(Color::DarkGray).bold())
        .highlight_symbol("▌");
    let mut state = TableState::default().with_selected(Some(tab.selected));
    frame.render_stateful_widget(table, area, &mut state);
}

/// ▲ ascending, ▼ descending.
fn arrow(direction: SortDirection) -> &'static str {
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
        (SortColumn::Review, Ascending) => "changes requested first",
        (SortColumn::Review, Descending) => "changes requested last",
        (SortColumn::Age, Ascending) => "youngest first",
        (SortColumn::Age, Descending) => "oldest first",
    }
}

fn draw_sort_menu(frame: &mut Frame, menu: SortMenu, sort: InboxSort) {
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
    let area = centered(frame.area(), 46, height);
    let block = Block::bordered()
        .title(" Sort by ")
        .title_bottom(Line::from(" Enter or 1–6 · again reverses · Esc ").right_aligned())
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// Says when the list doesn't show every match, and why.
fn completeness_note(tab: &InboxTab) -> Option<Line<'static>> {
    if tab.load != LoadState::Loaded {
        return None;
    }
    if let Some(warning) = tab.page.warnings.first() {
        let more = match tab.page.warnings.len() {
            1 => String::new(),
            n => format!(" (+{} more)", n - 1),
        };
        let warning = plain(warning);
        return Some(Line::from(format!(" ⚠ Some results are hidden: {warning}{more} ")).yellow());
    }
    (!tab.page.is_complete()).then(|| {
        Line::from(format!(
            " Showing {} of {} matches; narrow the search on GitHub to see the rest ",
            tab.items().len(),
            tab.page.total_matches
        ))
        .dark_gray()
    })
}

fn empty_message(tab: &InboxTab, app: &App) -> Line<'static> {
    match &tab.load {
        LoadState::NotLoaded | LoadState::Loading => {
            Line::from(format!(" {} Loading pull requests…", spinner(app)))
        }
        LoadState::Failed(error) => Line::from(vec![
            Span::raw(format!(" Could not load pull requests: {}. ", plain(error))).red(),
            Span::raw("Press r to retry.").dark_gray(),
        ]),
        LoadState::Loaded => {
            Line::from(" Nothing here: no open pull requests match this filter.").dark_gray()
        }
    }
}

fn row(pr: &PullRequestSummary, now: Timestamp) -> Row<'static> {
    let id = Cell::from(pr.id.to_string()).style(Style::new().fg(ACCENT));
    let title = if pr.is_draft {
        Cell::from(Line::from(vec![
            Span::raw("[draft] ").dark_gray(),
            Span::raw(plain(&pr.title)).dark_gray(),
        ]))
    } else {
        Cell::from(plain(&pr.title))
    };
    let changes = Cell::from(Line::from(vec![
        Span::raw(format!("+{}", pr.additions)).green(),
        Span::raw(" "),
        Span::raw(format!("−{}", pr.deletions)).red(),
    ]));
    Row::new([
        id,
        title,
        Cell::from(plain(&pr.author)),
        changes,
        ci_cell(pr.ci),
        review_cell(pr.review_decision),
        Cell::from(format::age(pr.updated_at, now)).style(Style::new().dark_gray()),
    ])
}

fn ci_cell(ci: Option<CiStatus>) -> Cell<'static> {
    match ci {
        Some(CiStatus::Passed) => Cell::from("✓ passed").green(),
        Some(CiStatus::Failed) => Cell::from("✗ failed").red(),
        Some(CiStatus::Running) => Cell::from("● running").yellow(),
        None => Cell::from("–").dark_gray(),
    }
}

fn review_cell(decision: Option<ReviewDecision>) -> Cell<'static> {
    match decision {
        Some(ReviewDecision::Approved) => Cell::from("✓ approved").green(),
        Some(ReviewDecision::ChangesRequested) => Cell::from("✗ changes").red(),
        Some(ReviewDecision::ReviewRequired) => Cell::from("● pending").yellow(),
        None => Cell::from("–").dark_gray(),
    }
}
