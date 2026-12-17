//! The pull request screen. For now one tab, Summary: status, reviewers,
//! description and conversation.

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use revu_pull_requests::domain::{
    Association, Gap, PullRequest, PullRequestState, Remark, ReviewDecision, ReviewState,
    ReviewerVerdict, Verdict,
};

use super::format::{self, plain};
use super::{ACCENT, spinner};
use crate::tui::state::{App, LoadState, PullRequestScreen};

pub fn draw(frame: &mut Frame, area: Rect, app: &App, screen: &PullRequestScreen) {
    let [header, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
    draw_header(frame, header, screen);

    let title = match (&screen.load, &screen.pull_request) {
        (LoadState::Loading, Some(_)) => format!(" Summary {} refreshing ", spinner(app)),
        _ => " Summary ".to_owned(),
    };
    let mut block = Block::bordered()
        .title(title)
        .border_style(Style::new().dark_gray());
    let lines = match &screen.pull_request {
        Some(pr) => {
            if let Some(note) = more_on_github(pr) {
                block = block.title_bottom(Line::from(note).yellow());
            }
            summary(pr, Timestamp::now())
        }
        None => vec![waiting(screen, app)],
    };

    let inner = block.inner(body);
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total = paragraph.line_count(inner.width);
    let max = u16::try_from(total.saturating_sub(usize::from(inner.height))).unwrap_or(u16::MAX);
    screen.max_scroll.set(max);
    frame.render_widget(
        paragraph.scroll((screen.scroll.min(max), 0)).block(block),
        body,
    );
}

fn draw_header(frame: &mut Frame, area: Rect, screen: &PullRequestScreen) {
    let [brand, rest] = Layout::horizontal([Constraint::Length(7), Constraint::Min(1)]).areas(area);
    frame.render_widget(
        Paragraph::new(" revu ").style(Style::new().fg(Color::Black).bg(ACCENT).bold()),
        brand,
    );
    let title = screen
        .pull_request
        .as_ref()
        .map_or(screen.title.as_str(), |pr| pr.details.title.as_str());
    let line = Line::from(vec![
        Span::raw(" › ").dark_gray(),
        Span::raw(screen.id.to_string()).fg(ACCENT),
        Span::raw("  "),
        Span::raw(plain(title)).bold(),
    ]);
    frame.render_widget(Paragraph::new(line), rest);
}

fn waiting(screen: &PullRequestScreen, app: &App) -> Line<'static> {
    match &screen.load {
        LoadState::Failed(error) => Line::from(vec![
            Span::raw(format!(
                " Could not load the pull request: {}. ",
                plain(error)
            ))
            .red(),
            Span::raw("Press r to retry, q to go back.").dark_gray(),
        ]),
        _ => Line::from(format!(" {} Loading the pull request…", spinner(app))),
    }
}

fn summary(pr: &PullRequest, now: Timestamp) -> Vec<Line<'static>> {
    let details = &pr.details;
    let mut lines = vec![
        status_line(pr),
        Line::from(vec![
            Span::raw(" "),
            Span::raw(plain(&details.author)).bold(),
            Span::raw(format!(" ({})", association(details.author_association))).dark_gray(),
            Span::raw(" · "),
            Span::raw(plain(&details.head_branch)).fg(ACCENT),
            Span::raw(" → "),
            Span::raw(plain(&details.base_branch)).fg(ACCENT),
            Span::raw(format!(" · head {}", details.head_sha.short())).dark_gray(),
        ]),
        Line::from(vec![
            Span::raw(format!(
                " opened {} ago · updated {} ago · {} · ",
                format::age(details.created_at, now),
                format::age(details.updated_at, now),
                count(pr.files.len(), "file", "files"),
            ))
            .dark_gray(),
            Span::raw(format!("+{}", pr.additions())).green(),
            Span::raw(" "),
            Span::raw(format!("−{}", pr.deletions())).red(),
            Span::raw(format!(
                " · {}",
                count(pr.threads.len(), "inline thread", "inline threads")
            ))
            .dark_gray(),
        ]),
        Line::default(),
        heading("Reviewers"),
    ];

    let verdicts = pr.verdicts();
    if verdicts.is_empty() {
        lines.push(Line::from("   No reviews yet.").dark_gray());
    }
    lines.extend(verdicts.iter().map(|v| verdict_line(v, now)));
    if pr.incomplete.verdicts_may_be_wrong() {
        lines.push(
            Line::from(
                "   ⚠ Not every review was loaded, so these may be out of date. \
                 GitHub's decision above is.",
            )
            .yellow(),
        );
    }

    lines.push(Line::default());
    lines.push(heading("Description"));
    if details.body.trim().is_empty() {
        lines.push(Line::from("   No description.").dark_gray());
    }
    lines.extend(text_lines(&details.body, "   "));

    let timeline = pr.timeline();
    lines.push(Line::default());
    lines.push(heading(&format!("Conversation ({})", timeline.len())));
    if timeline.is_empty() {
        lines.push(Line::from("   No comments.").dark_gray());
    }
    for remark in timeline {
        lines.push(remark_header(remark, now));
        let body = match remark {
            Remark::Comment(c) => &c.body,
            Remark::Review(r) => &r.body,
        };
        lines.extend(text_lines(body, "     "));
    }
    lines
}

fn status_line(pr: &PullRequest) -> Line<'static> {
    let state = match (pr.details.state, pr.details.is_draft) {
        (PullRequestState::Open, true) => Span::raw("Draft").dark_gray().bold(),
        (PullRequestState::Open, false) => Span::raw("Open").green().bold(),
        (PullRequestState::Merged, _) => Span::raw("Merged").magenta().bold(),
        (PullRequestState::Closed, _) => Span::raw("Closed").red().bold(),
    };
    let decision = match pr.details.review_decision {
        Some(ReviewDecision::Approved) => Span::raw("✓ approved").green(),
        Some(ReviewDecision::ChangesRequested) => Span::raw("✗ changes requested").red(),
        Some(ReviewDecision::ReviewRequired) => Span::raw("● review required").yellow(),
        None => Span::raw("no review required").dark_gray(),
    };
    Line::from(vec![Span::raw(" "), state, Span::raw(" · "), decision])
}

fn verdict_line(verdict: &ReviewerVerdict, now: Timestamp) -> Line<'static> {
    let (symbol, label, color) = match verdict.verdict {
        Verdict::Approved => ("✓", "approved", Color::Green),
        Verdict::ChangesRequested => ("✗", "requested changes", Color::Red),
        Verdict::Dismissed => ("–", "dismissed", Color::DarkGray),
        Verdict::Commented => ("·", "commented", Color::DarkGray),
    };
    let mut spans = vec![
        Span::raw(format!("   {symbol} {label:<18}")).fg(color),
        Span::raw(plain(&verdict.reviewer)).bold(),
        Span::raw(format!(" ({})", association(verdict.association))).dark_gray(),
        Span::raw(format!(" · {} ago", format::age(verdict.at, now))).dark_gray(),
    ];
    // GitHub's decision only counts reviewers with write access.
    let decides = matches!(
        verdict.verdict,
        Verdict::Approved | Verdict::ChangesRequested
    );
    if decides && !verdict.association.may_have_write_access() {
        spans.push(Span::raw(" · may not count").yellow());
    }
    Line::from(spans)
}

fn remark_header(remark: Remark<'_>, now: Timestamp) -> Line<'static> {
    let (assoc, at, action) = match remark {
        Remark::Comment(c) => (c.association, Some(c.created_at), None),
        Remark::Review(r) => {
            let action = match r.state {
                ReviewState::Approved => Span::raw(" approved").green(),
                ReviewState::ChangesRequested => Span::raw(" requested changes").red(),
                ReviewState::Dismissed => Span::raw(" reviewed (dismissed)").dark_gray(),
                ReviewState::Commented | ReviewState::Pending => Span::raw(" reviewed"),
            };
            (r.association, r.submitted_at, Some(action))
        }
    };
    let mut spans = vec![
        Span::raw("   "),
        Span::raw(plain(remark.author())).bold(),
        Span::raw(format!(" ({})", association(assoc))).dark_gray(),
    ];
    spans.extend(action);
    if let Some(at) = at {
        spans.push(Span::raw(format!(" · {} ago", format::age(at, now))).dark_gray());
    }
    Line::from(spans)
}

fn heading(text: &str) -> Line<'static> {
    Line::from(format!(" {text}")).fg(ACCENT).bold()
}

/// Other people's text, one screen line per line of it. `plain` drops line
/// breaks with every other control character, so lines are split first;
/// tabs become spaces rather than vanish.
fn text_lines(text: &str, indent: &'static str) -> impl Iterator<Item = Line<'static>> {
    text.lines()
        .map(move |line| Line::from(format!("{indent}{}", plain(&line.replace('\t', "    ")))))
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn association(association: Association) -> &'static str {
    match association {
        Association::Owner => "owner",
        Association::Member => "member",
        Association::Collaborator => "collaborator",
        Association::Contributor => "contributor",
        Association::FirstTimeContributor => "first-time contributor",
        Association::FirstTimer => "new to GitHub",
        Association::Mannequin => "placeholder account",
        Association::Unaffiliated => "no affiliation",
    }
}

/// What revu didn't load, for the border: GitHub has the rest.
fn more_on_github(pr: &PullRequest) -> Option<String> {
    let incomplete = pr.incomplete;
    let gaps: Vec<String> = [
        ("files", incomplete.files),
        ("reviews", incomplete.reviews),
        ("comments", incomplete.conversation),
        ("inline comments", incomplete.inline_comments),
    ]
    .into_iter()
    .filter_map(|(what, gap)| describe(what, gap))
    .collect();
    (!gaps.is_empty()).then(|| {
        format!(
            " ⚠ {}; press o to see everything on GitHub ",
            gaps.join(", ")
        )
    })
}

fn describe(what: &str, gap: Gap) -> Option<String> {
    match (gap.cut, gap.skipped) {
        (false, 0) => None,
        (true, 0) => Some(format!("not all {what} loaded")),
        (false, n) => Some(format!("{n} {what} unreadable")),
        (true, n) => Some(format!("not all {what} loaded, {n} unreadable")),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use revu_pull_requests::domain::Comment;

    use super::*;
    use crate::tui::fixtures::{self, review};
    use crate::tui::msg::{Effect, Msg};
    use crate::tui::state::{Screen, Status};
    use crate::tui::update::update;
    use crate::tui::view::{draw as draw_app, hostile};

    /// The app with PR #42 open, loaded with `pr` (or still loading).
    fn app_with(pr: Option<PullRequest>) -> App {
        let mut app = App::new();
        let (screen, effect) = PullRequestScreen::open(&fixtures::summary(42));
        assert_eq!(effect, Effect::LoadPullRequest(fixtures::id(42)));
        app.screen = Screen::PullRequest(Box::new(screen));
        if let Some(pr) = pr {
            update(
                &mut app,
                Msg::PullRequestLoaded {
                    id: fixtures::id(42),
                    result: Ok(Box::new(pr)),
                },
            );
        }
        app
    }

    fn buffer(app: &App) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| draw_app(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn screen(app: &App) -> String {
        let buffer = buffer(app);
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
        let screen = screen(app);
        for text in expected {
            assert!(screen.contains(text), "missing {text:?} in:\n{screen}");
        }
    }

    #[test]
    fn summary_shows_status_people_and_conversation() {
        let app = app_with(Some(fixtures::pull_request(42)));
        assert_shows(
            &app,
            &[
                "› acme/api#42  Add per-token rate limiting",
                " Summary ",
                "Open · ● review required",
                "octocat (first-time contributor) · rate-limit → main · head 0123456",
                "opened 3d ago · updated 2h ago · 2 files · +180 −22 · 0 inline threads",
                "✓ approved",
                "mona (member) · 2h ago",
                "Why:",
                "       bursts hit the API.",
                "Conversation (2)",
                "bo (contributor) · 5h ago",
                "Does this cover webhooks?",
                "mona (member) approved · 2h ago",
                "Ship it",
                "j/k scroll",
                "q back",
            ],
        );
        assert!(!screen(&app).contains("may not count"));
    }

    #[test]
    fn approvals_that_may_not_count_are_marked() {
        let mut pr = fixtures::pull_request(42);
        pr.reviews.push(review(
            "drive-by",
            Association::Unaffiliated,
            ReviewState::Approved,
            "",
        ));
        assert_shows(
            &app_with(Some(pr)),
            &["drive-by (no affiliation) · 2h ago · may not count"],
        );
    }

    #[test]
    fn missing_reviews_and_lists_are_flagged() {
        let mut pr = fixtures::pull_request(42);
        pr.incomplete.reviews = Gap {
            cut: false,
            skipped: 1,
        };
        pr.incomplete.files = Gap {
            cut: true,
            skipped: 0,
        };
        assert_shows(
            &app_with(Some(pr)),
            &[
                "⚠ Not every review was loaded, so these may be out of date.",
                "⚠ not all files loaded, 1 reviews unreadable; press o to see everything on GitHub",
            ],
        );
    }

    #[test]
    fn empty_pull_request_says_so() {
        let mut pr = fixtures::pull_request(42);
        pr.details.body = " \n".into();
        pr.reviews.clear();
        pr.conversation.clear();
        pr.details.is_draft = true;
        pr.details.review_decision = None;
        assert_shows(
            &app_with(Some(pr)),
            &[
                "Draft · no review required",
                "No reviews yet.",
                "No description.",
                "Conversation (0)",
                "No comments.",
            ],
        );
    }

    #[test]
    fn loading_and_failure_have_their_own_message() {
        let mut app = app_with(None);
        assert_shows(&app, &["› acme/api#42  PR 42", "Loading the pull request…"]);
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Err("not found, or no access".into()),
            },
        );
        assert_shows(
            &app,
            &[
                "Could not load the pull request: not found, or no access. Press r to retry, q to go back.",
            ],
        );
    }

    #[test]
    fn scrolling_moves_the_content_and_stops_at_the_end() {
        let mut pr = fixtures::pull_request(42);
        pr.details.body = (1..=100).map(|n| format!("line {n}\n")).collect();
        let mut app = app_with(Some(pr));
        screen(&app); // a draw tells the screen how far it can scroll
        let Screen::PullRequest(pr_screen) = &mut app.screen else {
            unreachable!()
        };
        pr_screen.scroll_to_end();
        let shown = screen(&app);
        assert!(
            shown.contains("No comments") || shown.contains("Ship it"),
            "{shown}"
        );
        assert!(!shown.contains("Reviewers"), "{shown}");
    }

    /// Every piece of other people's text on the Summary.
    #[test]
    fn untrusted_text_cannot_inject_terminal_sequences() {
        let mut pr = fixtures::pull_request(42);
        pr.details.title = hostile::text("«ti»");
        pr.details.body = format!("{}\n{}", hostile::text("«b1»"), hostile::text("«b2»"));
        pr.details.author = hostile::text("«au»");
        pr.details.head_branch = hostile::text("«he»");
        pr.details.base_branch = hostile::text("«ba»");
        pr.reviews = vec![review(
            &hostile::text("«rv»"),
            Association::Member,
            ReviewState::ChangesRequested,
            &hostile::text("«rb»"),
        )];
        pr.conversation = vec![Comment {
            author: hostile::text("«ca»"),
            association: Association::Contributor,
            body: hostile::text("«cb»"),
            created_at: fixtures::hours_ago(1),
        }];
        let mut app = app_with(Some(pr));
        app.status = Some(Status::error(hostile::text("«st»")));
        hostile::assert_safe(
            &buffer(&app),
            &[
                "«ti»", "«b1»", "«b2»", "«au»", "«he»", "«ba»", "«rv»", "«rb»", "«ca»", "«cb»",
                "«st»",
            ],
        );

        // Before loading: the inbox's title; after a failure: the error.
        let mut summary = fixtures::summary(42);
        summary.title = hostile::text("«it»");
        let mut app = App::new();
        app.screen = Screen::PullRequest(Box::new(PullRequestScreen::open(&summary).0));
        hostile::assert_safe(&buffer(&app), &["«it»"]);
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Err(hostile::text("«er»")),
            },
        );
        hostile::assert_safe(&buffer(&app), &["«er»"]);
    }
}
