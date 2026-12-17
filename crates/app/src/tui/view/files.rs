//! The Files tab: the changed files on the left, the selected file's diff on
//! the right. Paths, hunk headers and diff lines are written by the PR's
//! author, so all of it goes through `plain`. Diff lines are cut at the edge,
//! never wrapped: every row starts with revu's own line numbers.
//!
//! A PR can list 3,000 files and a diff can have 20,000 lines, so each draw
//! builds only the rows that fit.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use revu_pull_requests::domain::{
    ChangedFile, DiffLine, FileDiff, FileStatus, Gap, Hunk, LineKind, MAX_PULL_REQUEST_PATCH_LINES,
    Patch, PullRequest,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::ACCENT;
use super::format::plain;
use crate::tui::state::{FilesTab, PullRequestScreen};

const CURSOR: Style = Style::new().bg(Color::DarkGray);

/// Notes for the outermost panel: the list, or the diff when the list is
/// hidden.
#[derive(Debug, Default)]
struct Notes {
    /// "⠋ refreshing" while a reload is in flight.
    refreshing: Option<String>,
    /// Files GitHub has that this list doesn't.
    gap: Option<String>,
}

pub fn draw(
    frame: &mut Frame,
    area: Rect,
    screen: &PullRequestScreen,
    pr: &PullRequest,
    refreshing: Option<String>,
) {
    let files = &screen.files;
    let notes = Notes {
        refreshing,
        gap: files_gap(pr.incomplete.files),
    };
    let Some(file) = pr.files.get(files.selected) else {
        let mut block = Block::bordered().border_style(Style::new().dark_gray());
        if let Some(refreshing) = &notes.refreshing {
            block = block.title(format!(" {refreshing} "));
        }
        let empty = Paragraph::new(Line::from(" No files changed.").dark_gray())
            .block(with_notes(block, &notes));
        frame.render_widget(empty, area);
        return;
    };
    if files.show_list {
        let width = (area.width * 3 / 10).clamp(24, 48).min(area.width / 2);
        let [list, diff] =
            Layout::horizontal([Constraint::Length(width), Constraint::Min(1)]).areas(area);
        draw_list(frame, list, files, pr, &notes);
        draw_diff(frame, diff, files, file, pr.files.len(), &Notes::default());
    } else {
        draw_diff(frame, area, files, file, pr.files.len(), &notes);
    }
}

/// Short enough for the list's border: a cut or skipped file must not go
/// unnoticed on the tab where people read code.
fn files_gap(gap: Gap) -> Option<String> {
    match (gap.cut, gap.skipped) {
        (false, 0) => None,
        (true, 0) => Some(" ⚠ more files on GitHub ".to_owned()),
        (false, n) => Some(format!(" ⚠ {n} unreadable, see GitHub ")),
        (true, n) => Some(format!(" ⚠ more on GitHub, {n} unreadable ")),
    }
}

fn with_notes(block: Block<'static>, notes: &Notes) -> Block<'static> {
    match &notes.gap {
        Some(gap) => block.title_bottom(Line::from(gap.clone()).yellow()),
        None => block,
    }
}

fn draw_list(frame: &mut Frame, area: Rect, files: &FilesTab, pr: &PullRequest, notes: &Notes) {
    let mut title = format!(" Files {} ", pr.files.len());
    if let Some(refreshing) = &notes.refreshing {
        title.push_str(&format!("{refreshing} "));
    }
    let block = with_notes(
        Block::bordered()
            .title(title)
            .border_style(Style::new().dark_gray()),
        notes,
    );
    let inner = block.inner(area);
    let height = usize::from(inner.height);
    let top = follow(files.list_top.get(), files.selected, height);
    files.list_top.set(top);

    let width = usize::from(inner.width);
    let rows: Vec<Line> = pr
        .files
        .iter()
        .enumerate()
        .skip(top)
        .take(height)
        .map(|(index, file)| {
            let line = list_row(file, width);
            if index == files.selected {
                line.patch_style(CURSOR.add_modifier(Modifier::BOLD))
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(rows).block(block), area);
}

/// `M src/limits.rs   +96 −4`. A long path loses its start, not its name.
fn list_row(file: &ChangedFile, width: usize) -> Line<'static> {
    let (letter, color) = status(file.status);
    let mut counts = vec![];
    if file.additions > 0 {
        counts.push(Span::raw(format!("+{}", file.additions)).green());
    }
    if file.deletions > 0 {
        if !counts.is_empty() {
            counts.push(Span::raw(" "));
        }
        counts.push(Span::raw(format!("−{}", file.deletions)).red());
    }
    let counts_width: usize = counts.iter().map(|s| s.width()).sum();
    let room = width.saturating_sub(3 + counts_width + 1);
    let path = keep_end(&plain(&file.path), room);
    let pad = room.saturating_sub(path.width());
    let mut spans = vec![
        Span::raw(" "),
        Span::raw(letter).fg(color).bold(),
        Span::raw(" "),
        Span::raw(path),
        Span::raw(" ".repeat(pad + 1)),
    ];
    spans.extend(counts);
    Line::from(spans)
}

fn status(status: FileStatus) -> (&'static str, Color) {
    match status {
        FileStatus::Added => ("A", Color::Green),
        FileStatus::Modified => ("M", Color::Yellow),
        FileStatus::Removed => ("D", Color::Red),
        FileStatus::Renamed => ("R", Color::Cyan),
        FileStatus::Copied => ("C", Color::Cyan),
        // Only the mode or type changed, as in git's `T`.
        FileStatus::Changed => ("T", Color::DarkGray),
    }
}

/// The end of `text` in at most `room` columns, with `…` for what was cut.
fn keep_end(text: &str, room: usize) -> String {
    if text.width() <= room {
        return text.to_owned();
    }
    let mut kept = Vec::new();
    let mut used = 1; // the ellipsis
    for c in text.chars().rev() {
        let w = c.width().unwrap_or(0);
        if used + w > room {
            break;
        }
        used += w;
        kept.push(c);
    }
    let tail: String = kept.into_iter().rev().collect();
    if room == 0 {
        String::new()
    } else {
        format!("…{tail}")
    }
}

fn draw_diff(
    frame: &mut Frame,
    area: Rect,
    files: &FilesTab,
    file: &ChangedFile,
    count: usize,
    notes: &Notes,
) {
    let mut title = vec![Span::raw(" "), Span::raw(plain(&file.path)).bold()];
    if let Some(previous) = &file.previous_path {
        title.push(Span::raw(format!(" (was {})", plain(previous))).dark_gray());
    }
    title.push(Span::raw(" "));
    let mut position = match &notes.refreshing {
        Some(refreshing) => format!(" {refreshing} · file {}/{count}", files.selected + 1),
        None => format!(" file {}/{count}", files.selected + 1),
    };
    let block = with_notes(
        Block::bordered().border_style(Style::new().dark_gray()),
        notes,
    );
    let inner = block.inner(area);
    let height = usize::from(inner.height);
    files.height.set(height);

    let FileDiff::Parsed(patch) = &file.diff else {
        let message = no_diff(&file.diff);
        let block = block
            .title(Line::from(title))
            .title(Line::from(format!("{position} ").dark_gray()).right_aligned());
        frame.render_widget(
            Paragraph::new(message)
                .wrap(Wrap { trim: true })
                .block(block),
            area,
        );
        return;
    };

    let top = follow(files.top.get(), files.cursor, height);
    files.top.set(top);
    if let Some(Row::Line(line)) = row_at(patch, files.cursor) {
        match (line.new_line(), line.old_line()) {
            (Some(new), _) => position.push_str(&format!(" · line {new}")),
            (None, Some(old)) => position.push_str(&format!(" · old line {old}")),
            (None, None) => {}
        }
    }
    let block = block
        .title(Line::from(title))
        .title(Line::from(format!("{position} ").dark_gray()).right_aligned());

    let digits = number_width(patch);
    let rows: Vec<Line> = rows(patch)
        .enumerate()
        .skip(top)
        .take(height)
        .map(|(index, row)| {
            let line = match row {
                Row::Header(hunk) => header_row(hunk, digits),
                Row::Line(line) => line_row(line, digits),
            };
            if index == files.cursor {
                line.patch_style(CURSOR)
            } else {
                line
            }
        })
        .collect();
    if rows.is_empty() {
        let empty = Line::from(" No changes to show in this diff.").dark_gray();
        frame.render_widget(Paragraph::new(empty).block(block), area);
        return;
    }
    frame.render_widget(Paragraph::new(rows).block(block), area);
}

/// Why there is no diff, and where to see it.
fn no_diff(diff: &FileDiff) -> Line<'static> {
    let why = match diff {
        FileDiff::Unavailable => {
            "GitHub sent no diff for this file: it is binary, or too large for the API.".to_owned()
        }
        FileDiff::NotLoaded => format!(
            "Not loaded: this pull request's diffs together pass revu's limit of {} lines.",
            thousands(MAX_PULL_REQUEST_PATCH_LINES)
        ),
        // Our own message: the line number and the problem, no patch text.
        FileDiff::Unreadable(error) => format!("revu could not read this diff ({error})."),
        FileDiff::Parsed(_) => String::new(),
    };
    Line::from(vec![
        Span::raw(format!(" {why} ")).yellow(),
        Span::raw("Press o to see it on GitHub.").dark_gray(),
    ])
}

/// `200000` as `200,000`.
pub(super) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The first row to show so that `cursor` is in sight, moving as little as
/// possible from `top`.
fn follow(top: usize, cursor: usize, height: usize) -> usize {
    if height == 0 || cursor < top {
        cursor
    } else if cursor >= top + height {
        cursor + 1 - height
    } else {
        top
    }
}

/// One row of a diff on screen.
enum Row<'a> {
    Header(&'a Hunk),
    Line(&'a DiffLine),
}

/// Each hunk's header, then its lines; the same order as
/// [`PullRequestScreen::diff_rows`] counts them.
fn rows(patch: &Patch) -> impl Iterator<Item = Row<'_>> {
    patch
        .hunks
        .iter()
        .flat_map(|hunk| std::iter::once(Row::Header(hunk)).chain(hunk.lines.iter().map(Row::Line)))
}

fn row_at(patch: &Patch, index: usize) -> Option<Row<'_>> {
    rows(patch).nth(index)
}

/// Columns for line numbers: enough for the largest one in the patch.
fn number_width(patch: &Patch) -> usize {
    let largest = patch
        .hunks
        .iter()
        .map(|h| {
            h.old_start
                .saturating_add(h.old_lines)
                .max(h.new_start.saturating_add(h.new_lines))
        })
        .max()
        .unwrap_or(0);
    largest.to_string().len().max(3)
}

fn header_row(hunk: &Hunk, digits: usize) -> Line<'static> {
    let range = format!(
        "@@ -{},{} +{},{} @@",
        hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
    );
    Line::from(vec![
        Span::raw(" ".repeat(2 * digits + 4)),
        Span::raw(range).fg(ACCENT),
        Span::raw(format!(" {}", plain(&hunk.section))).dark_gray(),
    ])
}

fn line_row(line: &DiffLine, digits: usize) -> Line<'static> {
    let number = |n: Option<u32>| n.map_or(" ".repeat(digits), |n| format!("{n:>digits$}"));
    let (sign, color) = match line.kind {
        LineKind::Context { .. } => (" ", Color::Reset),
        LineKind::Added { .. } => ("+", Color::Green),
        LineKind::Removed { .. } => ("-", Color::Red),
    };
    let mut spans = vec![
        Span::raw(format!(
            "{} {} ",
            number(line.old_line()),
            number(line.new_line())
        ))
        .dark_gray(),
        Span::raw(format!("{sign} ")).fg(color),
        Span::raw(plain(&line.text.replace('\t', "    "))).fg(color),
    ];
    if line.no_newline_at_end {
        spans.push(Span::raw(" ⊘ no newline at end of file").dark_gray());
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;

    use crate::tui::fixtures;
    use crate::tui::msg::Msg;
    use crate::tui::state::{App, PullRequestScreen, PullRequestTab, Screen};
    use crate::tui::update::update;
    use crate::tui::view::draw;

    /// The app on PR #42's Files tab, loaded with `pr`.
    fn app_with(pr: revu_pull_requests::domain::PullRequest) -> App {
        let mut app = App::new();
        let (screen, _) = PullRequestScreen::open(&fixtures::summary(42));
        app.screen = Screen::PullRequest(Box::new(screen));
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(pr)),
            },
        );
        screen_mut(&mut app).tab = PullRequestTab::Files;
        app
    }

    fn screen_mut(app: &mut App) -> &mut PullRequestScreen {
        match &mut app.screen {
            Screen::PullRequest(screen) => screen,
            Screen::Inbox => unreachable!(),
        }
    }

    fn buffer(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn text(app: &App) -> String {
        let buffer = buffer(app, 110, 20);
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn assert_shows(app: &App, expected: &[&str]) {
        let shown = text(app);
        for text in expected {
            assert!(shown.contains(text), "missing {text:?} in:\n{shown}");
        }
    }

    #[test]
    fn shows_the_file_list_and_the_selected_diff() {
        let mut app = app_with(fixtures::with_files(42));
        screen_mut(&mut app).files.cursor = 2;
        assert_shows(
            &app,
            &[
                "1 Summary · 2 Files (3)",
                "┌ Files 3 ─",
                "│ M src/limits.rs          +3 −2│",
                "│ A logo.png ",
                "│ R src/new.rs ",
                "┌ src/limits.rs ─",
                "file 1/3 · old line 13 ┐",
                "@@ -12,3 +12,4 @@ impl Limiter {",
                "│ 12  12       pub fn check(&self) {",
                "│ 13     -         old();",
                "│     13 +         new();",
                "│ 41  42   c ⊘ no newline at end of file",
                "j/k line  n/p file  f file list",
            ],
        );
    }

    #[test]
    fn files_without_a_diff_say_why() {
        let mut app = app_with(fixtures::with_files(42));
        screen_mut(&mut app).select_file(1);
        assert_shows(
            &app,
            &["GitHub sent no diff for this file: it is binary, or too large for the API."],
        );
        screen_mut(&mut app).select_file(2);
        assert_shows(
            &app,
            &[
                "src/new.rs (was src/old.rs)",
                "file 3/3",
                "revu's limit of 200,000",
                "Press o to see it on GitHub.",
            ],
        );
    }

    #[test]
    fn f_gives_the_diff_the_whole_width() {
        let mut app = app_with(fixtures::with_files(42));
        screen_mut(&mut app).files.show_list = false;
        let shown = text(&app);
        assert!(!shown.contains("Files 3"), "{shown}");
        assert!(shown.contains("┌ src/limits.rs"), "{shown}");
    }

    #[test]
    fn the_view_follows_the_cursor_and_the_selection() {
        let mut pr = fixtures::with_files(42);
        let added: String = (1..=500).map(|n| format!("+line {n}\n")).collect();
        pr.files = (0..3_000)
            .map(|n| {
                fixtures::file(
                    &format!("dir/file{n}.rs"),
                    revu_pull_requests::domain::FileStatus::Added,
                    fixtures::parsed(&format!("@@ -0,0 +1,500 @@\n{added}")),
                )
            })
            .collect();
        let mut app = app_with(pr);
        let screen = screen_mut(&mut app);
        screen.select_file(2_999);
        screen.cursor_to_end();
        assert_shows(
            &app,
            &["dir/file2999.rs", "file 3000/3000 · line 500", "line 500"],
        );
    }

    #[test]
    fn long_paths_keep_their_end() {
        let mut pr = fixtures::with_files(42);
        pr.files[0].path = "a/very/deep/directory/tree/that/goes/on/src/limits.rs".into();
        assert_shows(&app_with(pr), &["│ M …goes/on/src/limits.rs +3 −2│"]);
    }

    #[test]
    fn missing_files_are_flagged_where_people_read_code() {
        let mut pr = fixtures::with_files(42);
        pr.incomplete.files = revu_pull_requests::domain::Gap {
            cut: true,
            skipped: 2,
        };
        let mut app = app_with(pr);
        assert_shows(&app, &["2 Files (3+)", "⚠ more on GitHub, 2 unreadable"]);
        // With the list hidden, the diff's border carries it.
        screen_mut(&mut app).files.show_list = false;
        assert_shows(&app, &["⚠ more on GitHub, 2 unreadable"]);
    }

    #[test]
    fn a_refresh_shows_on_the_files_tab() {
        let mut app = app_with(fixtures::with_files(42));
        update(
            &mut app,
            Msg::Key(crossterm::event::KeyEvent::from(
                crossterm::event::KeyCode::Char('r'),
            )),
        );
        assert_shows(&app, &["Files 3 ⠋ refreshing"]);
        screen_mut(&mut app).files.show_list = false;
        assert_shows(&app, &["⠋ refreshing · file 1/3"]);
    }

    #[test]
    fn keep_end_and_thousands() {
        assert_eq!(super::keep_end("src/limits.rs", 20), "src/limits.rs");
        assert_eq!(super::keep_end("src/limits.rs", 7), "…its.rs");
        assert_eq!(super::keep_end("src/limits.rs", 0), "");
        assert_eq!(super::keep_end("日本語.rs", 6), "…語.rs");
        assert_eq!(super::thousands(200_000), "200,000");
        assert_eq!(super::thousands(1_234_567), "1,234,567");
        assert_eq!(super::thousands(999), "999");
    }

    /// Every piece of the PR author's text on the Files tab.
    #[test]
    fn untrusted_text_cannot_inject_terminal_sequences() {
        use revu_pull_requests::domain::FileStatus;

        use crate::tui::view::hostile;

        // A patch line can't hold a line feed; everything else stays,
        // carriage return included.
        let line = |marker: &str| hostile::text(marker).replace('\n', "");
        let patch = format!(
            "@@ -1,2 +1,2 @@ {}\n {}\n-{}\n+{}",
            line("«se»"),
            line("«cx»"),
            line("«rm»"),
            line("«ad»"),
        );
        let mut first = fixtures::file(
            &hostile::text("«pa»"),
            FileStatus::Renamed,
            fixtures::parsed(&patch),
        );
        first.previous_path = Some(hostile::text("«pp»"));
        let mut pr = fixtures::with_files(42);
        pr.files = vec![
            first,
            fixtures::file(
                &hostile::text("«p2»"),
                FileStatus::Added,
                revu_pull_requests::domain::FileDiff::Unavailable,
            ),
        ];
        let app = app_with(pr);
        hostile::assert_safe(
            &buffer(&app, 160, 20),
            &["«pa»", "«pp»", "«se»", "«cx»", "«rm»", "«ad»", "«p2»"],
        );
    }
}
