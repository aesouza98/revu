use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Paragraph, Row, Table, TableState, Tabs, Wrap};
use revu_pull_requests::domain::{
    CiStatus, InboxFilter, PullRequestSummary, ReviewDecision, SortColumn,
};
use unicode_width::UnicodeWidthStr;

use super::format::{self, plain};
use super::sort_menu::arrow;
use super::{ACCENT, spinner};
use crate::tui::app::{App, LoadState};
use crate::tui::state::InboxTab;

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let [header, list] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
    draw_header(frame, header, app);
    draw_list(frame, list, app);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let [brand, tabs] = Layout::horizontal([Constraint::Length(7), Constraint::Min(1)]).areas(area);
    frame.render_widget(
        Paragraph::new(" revu ").style(Style::new().fg(Color::Black).bg(ACCENT).bold()),
        brand,
    );

    // `all_counts`: every tab shows its count, or only the active one.
    let titles_with = |label: fn(InboxFilter) -> &'static str, all_counts: bool| -> Vec<String> {
        app.inbox
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let count = match tab.load {
                    _ if !all_counts && i != app.inbox.active => String::new(),
                    LoadState::Loaded if tab.page.is_complete() => {
                        format!(" ({})", tab.items().len())
                    }
                    LoadState::Loaded => format!(" ({}+)", tab.items().len()),
                    _ => String::new(),
                };
                format!("{} {}{count}", i + 1, label(tab.filter))
            })
            .collect()
    };
    // Each title is padded by a space on both sides, between dividers.
    let width = |titles: &[String]| -> usize {
        titles.iter().map(|t| t.width() + 2).sum::<usize>() + titles.len().saturating_sub(1)
    };
    // The fullest titles that fit: five tabs with "(50+)" need 100
    // columns even with short labels, so at 80 only the active tab says
    // how many it has.
    let fits = |titles: &Vec<String>| width(titles) <= usize::from(tabs.width);
    let titles = [
        titles_with(InboxFilter::label, true),
        titles_with(short_label, true),
    ]
    .into_iter()
    .find(fits)
    .unwrap_or_else(|| titles_with(short_label, false));
    let tabs_widget = Tabs::new(titles)
        .select(app.inbox.active)
        .style(Style::new().dark_gray())
        .highlight_style(Style::new().fg(ACCENT).bold().underlined())
        .divider("·");
    frame.render_widget(tabs_widget, tabs);
}

/// A filter's name for a narrow tab bar: four tabs with counts such as
/// `(50+)` fit in 80 columns.
fn short_label(filter: InboxFilter) -> &'static str {
    match filter {
        InboxFilter::ReviewRequested => "Requested",
        other => other.label(),
    }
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
