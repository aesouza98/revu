//! Drawing the compose window, over the pull request.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use revu_editor::{EditorView, reveal};
use revu_review::domain::{ReviewDraft, Verdict};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{Compose, Look, NoticeKind, Purpose, ReplyTo, ReviewContext};
use crate::tui::app::App;
use crate::tui::view::format::plain;
use crate::tui::view::{ACCENT, centered, spinner};

pub fn draw(frame: &mut Frame, area: Rect, app: &App, compose: &Compose) {
    let width = area.width.saturating_sub(4).clamp(20, 100).min(area.width);
    let height = (area.height * 2 / 3).max(8).min(area.height);
    let window = centered(area, width, height);
    // The target names the repository and number, so Ctrl+S says where
    // it goes. Both are validated: no free text there. A draft's path comes
    // from the pull request, so it is cleaned.
    let target = &compose.target;
    let title = match &compose.purpose {
        Purpose::Draft(line) if line.editing.is_some() => {
            format!(" Your draft on {} ", plain(&line.anchor.to_string()))
        }
        Purpose::Draft(line) => format!(" Comment on {} ", plain(&line.anchor.to_string())),
        Purpose::Conversation => format!(" Comment on {target} "),
        Purpose::Review(context) => match context.verdict {
            Verdict::Approve => format!(" Approve {target} "),
            Verdict::RequestChanges => format!(" Request changes on {target} "),
            Verdict::Comment => format!(" Review {target}: comment "),
        },
        Purpose::Reply(to) => format!(" Reply to {} on {} ", plain(&to.author), plain(&to.place)),
    };
    let missing = compose
        .unclear
        .as_ref()
        .is_some_and(|u| matches!(u.look, Look::Missing(_)));
    let keys = match &compose.purpose {
        _ if compose.posting => format!(" {} sending… ", spinner(app)),
        // The notice that explains it goes at the first key typed: the keys
        // stay.
        Purpose::Review(_) if missing => {
            " Ctrl+S look again, then send · Esc close (kept) ".to_owned()
        }
        _ if missing => " Ctrl+S look again, then post · Esc close (kept) ".to_owned(),
        Purpose::Review(_) if compose.unclear.is_some() => {
            " Ctrl+Y it arrived · Ctrl+S send again · Esc close (kept) ".to_owned()
        }
        _ if compose.unclear.is_some() => {
            " Ctrl+Y it arrived · Ctrl+S post again · Esc close (kept) ".to_owned()
        }
        Purpose::Draft(line) if line.editing.is_some() => {
            " Ctrl+S save changes (not sent yet) · Esc cancel ".to_owned()
        }
        Purpose::Draft(_) => " Ctrl+S save draft (not sent yet) · Esc cancel ".to_owned(),
        Purpose::Conversation => {
            format!(" Ctrl+S post to {target} · Esc close (kept) · Ctrl+D discard ")
        }
        Purpose::Review(_) => {
            format!(" Ctrl+S send to {target} · Esc close (kept) · Ctrl+D discard ")
        }
        Purpose::Reply(to) if compose.can_switch_thread() => format!(
            " R next thread ({} of {}) · Ctrl+S post reply now · Esc close (kept) ",
            to.index + 1,
            to.of
        ),
        Purpose::Reply(_) => {
            " Ctrl+S post reply now · Esc close (kept) · Ctrl+D discard ".to_owned()
        }
    };
    let block = Block::bordered()
        .title(title.bold())
        .title_bottom(Line::from(keys).right_aligned())
        .border_style(Style::new().fg(ACCENT));
    let inner = block.inner(window);
    frame.render_widget(Clear, window);
    frame.render_widget(block, window);

    // What a review sends with its summary, under the editor.
    let sent = match &compose.purpose {
        Purpose::Review(context) => {
            let room = usize::from(inner.height.saturating_sub(5) / 2).max(2);
            what_is_sent(
                context,
                app.drafts.get(target),
                usize::from(inner.width),
                room,
            )
        }
        Purpose::Reply(to) => answering(to, usize::from(inner.width)),
        _ => Vec::new(),
    };
    // GitHub's answer and the questions can be long: as many rows as the
    // notice wraps to, from two (so the window doesn't jump for a short
    // one) to five.
    let rows = compose.notice.as_ref().map_or(0, |n| {
        wrapped_rows(&plain(&n.text), usize::from(inner.width))
    });
    let [text, below, notice] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(u16::try_from(sent.len()).unwrap_or(u16::MAX)),
        Constraint::Length(u16::try_from(rows.clamp(2, 5)).unwrap_or(5)),
    ])
    .areas(inner);
    let placeholder = match &compose.purpose {
        Purpose::Review(context) => match context.verdict {
            Verdict::RequestChanges => "Say what needs to change. Markdown works.",
            _ => "A summary, if you like. Markdown works.",
        },
        Purpose::Reply(_) => "Write a reply. Markdown works.",
        _ => "Write a comment. Markdown works.",
    };
    let mut editor = EditorView::new(&compose.editor)
        .placeholder(placeholder, Style::new().dark_gray())
        .line_numbers();
    if compose.posting {
        editor = editor.hide_cursor();
    }
    frame.render_widget(editor, text);
    frame.render_widget(Paragraph::new(sent), below);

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

/// What a reply answers, under the editor: the thread, and its last
/// comment's first line. Other people's text, cleaned.
fn answering(to: &ReplyTo, width: usize) -> Vec<Line<'static>> {
    let comments = if to.comments == 1 {
        "1 comment".to_owned()
    } else {
        format!("{} comments", to.comments)
    };
    let (last_author, last) = &to.last;
    vec![
        Line::from(cut(
            &format!("Thread by {}, {comments}. Last:", plain(&to.author)),
            width,
        ))
        .dark_gray(),
        Line::from(cut(
            &format!("{}: {}", plain(last_author), plain(last)),
            width,
        ))
        .dark_gray(),
    ]
}

/// How many rows `text` takes wrapped at word breaks to `width` columns, as
/// the notice's paragraph wraps it. A word wider than a row is cut.
fn wrapped_rows(text: &str, width: usize) -> usize {
    let width = width.max(1);
    let mut rows = 1;
    let mut used = 0;
    for word in text.split_whitespace() {
        let w = word.width();
        let need = if used == 0 { w } else { used + 1 + w };
        if need <= width {
            used = need;
        } else {
            rows += 1;
            used = w;
            while used > width {
                rows += 1;
                used -= width;
            }
        }
    }
    rows
}

/// The review's verdict and commit, then each draft it sends: where, and
/// its first line as it will be sent (hidden characters as `⟨U+XXXX⟩`), in
/// at most `room` rows.
fn what_is_sent(
    context: &ReviewContext,
    draft: Option<&ReviewDraft>,
    width: usize,
    room: usize,
) -> Vec<Line<'static>> {
    let verdict = match context.verdict {
        Verdict::Approve => "an approval",
        Verdict::RequestChanges => "a request for changes",
        Verdict::Comment => "a comment review",
    };
    let mut first = vec![Span::raw(format!("Sends {verdict}")).bold()];
    match (draft, &context.older) {
        (_, Some(commit)) => first.push(
            Span::raw(format!(
                ", for commit {}: newer commits came since",
                commit.short()
            ))
            .yellow(),
        ),
        (Some(draft), None) => {
            first.push(Span::raw(format!(", for commit {}", draft.commit().short())).dark_gray());
        }
        (None, None) => {}
    }
    let mut lines = vec![Line::from(first)];
    let comments = draft.map_or(&[][..], ReviewDraft::comments);
    if comments.is_empty() {
        lines.push(Line::from("No draft comments.").dark_gray());
        return lines;
    }
    lines.push(Line::from(match comments.len() {
        1 => "With your draft comment:".to_owned(),
        n => format!("With your {n} draft comments:"),
    }));
    let shown = if comments.len() > room {
        room - 1
    } else {
        comments.len()
    };
    for comment in &comments[..shown] {
        let place = plain(&comment.anchor.to_string());
        let text = reveal(comment.body.as_str(), revu_kernel::text::is_hidden);
        let first_line = text.lines().next().unwrap_or("").replace('\t', " ");
        let more = if text.lines().nth(1).is_some() {
            " …"
        } else {
            ""
        };
        lines.push(Line::from(vec![
            Span::raw(format!("  {place}  ")).fg(ACCENT),
            Span::raw(cut(
                &format!("{first_line}{more}"),
                width.saturating_sub(place.width() + 4),
            )),
        ]));
    }
    if shown < comments.len() {
        lines.push(
            Line::from(format!(
                "  … and {} more, as shown in the Files tab",
                comments.len() - shown
            ))
            .dark_gray(),
        );
    }
    lines
}

/// `text` cut to `width` columns, with "…" when cut.
fn cut(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use revu_review::domain::{Arrival, PostError, Seen};

    use super::*;
    use crate::tui::compose::ReviewContext;
    use crate::tui::fixtures;
    use crate::tui::view::hostile;

    fn render(compose: &Compose) -> Buffer {
        render_in(&App::new(), compose)
    }

    fn render_in(app: &App, compose: &Compose) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| draw(frame, frame.area(), app, compose))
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
        compose.failed(&PostError::Refused(hostile::text("«reason»")), Vec::new());
        hostile::assert_safe(&render(&compose), &["«reason»"]);
    }

    #[test]
    fn what_a_look_found_is_shown_whole_and_cleaned() {
        for arrival in [
            Arrival::Found,
            Arrival::NotFound(Seen::default()),
            Arrival::Unchecked(
                "rate limited; nothing was posted, try again in a few minutes".into(),
            ),
        ] {
            let mut compose = review(Verdict::Approve, None);
            // Typical reasons, one of them hostile: the same cleaning
            // covers the whole notice.
            let error = PostError::Unclear {
                reason: hostile::text("«reason»"),
                arrival: arrival.clone(),
            };
            compose.failed(&error, Vec::new());
            // A narrow window: the notice takes the rows it needs.
            let mut terminal = Terminal::new(TestBackend::new(60, 24)).unwrap();
            terminal
                .draw(|frame| draw(frame, frame.area(), &App::new(), &compose))
                .unwrap();
            let buffer = terminal.backend().buffer().clone();
            hostile::assert_safe(&buffer, &["«reason»"]);
            let keys = if matches!(arrival, Arrival::NotFound(_)) {
                "Ctrl+S look again, then send"
            } else {
                "Ctrl+Y it arrived · Ctrl+S send again"
            };
            let wide = screen(&render(&compose));
            assert!(wide.contains(keys), "{arrival:?}: {wide}");
            let shown: String = screen(&buffer)
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '│')
                .collect();
            let last = match arrival {
                Arrival::NotFound(_) => "onlyifitstillisn'tthere.",
                Arrival::Found => "senditagainanyway.",
                Arrival::Unchecked(_) => "Ctrl+Stwicetosenditagain.",
            };
            assert!(shown.contains(last), "{arrival:?}: {shown}");
        }
    }

    fn reply_to(of: usize) -> crate::tui::compose::ReplyTo {
        crate::tui::compose::ReplyTo {
            thread: 41,
            place: hostile::text("«place»"),
            author: hostile::text("«author»"),
            last: (hostile::text("«last»"), hostile::text("«said»")),
            comments: 3,
            index: 0,
            of,
        }
    }

    #[test]
    fn a_reply_window_names_the_thread_and_cleans_others_text() {
        let compose = Compose::reply(fixtures::id(7), reply_to(1));
        let buffer = render(&compose);
        hostile::assert_safe(&buffer, &["«author»", "«place»", "«last»", "«said»"]);
        let shown = screen(&buffer);
        assert!(shown.contains("Reply to"), "{shown}");
        assert!(shown.contains("3 comments. Last:"), "{shown}");
        assert!(shown.contains("Ctrl+S post reply now"), "{shown}");
        assert!(shown.contains("Write a reply."), "{shown}");
    }

    #[test]
    fn a_reply_on_a_line_with_threads_offers_the_next() {
        let mut compose = Compose::reply(fixtures::id(7), reply_to(2));
        let shown = screen(&render(&compose));
        assert!(shown.contains("R next thread (1 of 2)"), "{shown}");
        compose.paste("ok");
        let shown = screen(&render(&compose));
        assert!(!shown.contains("next thread"), "{shown}");
    }

    #[test]
    fn wrapped_rows_counts_word_wrapped_rows() {
        assert_eq!(wrapped_rows("", 10), 1);
        assert_eq!(wrapped_rows("aaaa bbbb", 9), 1);
        assert_eq!(wrapped_rows("aaaa bbbb", 8), 2);
        assert_eq!(wrapped_rows("aaaa bbbbbbbbbbbbbbbbbbbb", 8), 4);
    }

    #[test]
    fn a_draft_window_names_its_line_and_says_nothing_is_sent() {
        let line = crate::tui::compose::DraftLine {
            commit: revu_kernel::CommitSha::new("0123456789abcdef0123456789abcdef01234567")
                .unwrap(),
            anchor: revu_kernel::LineAnchor {
                path: format!("src/{}.rs", hostile::text("«path»")),
                line: 13,
                side: revu_kernel::DiffSide::Left,
            },
            editing: None,
        };
        let compose = Compose::draft(fixtures::id(7), line, "");
        let buffer = render(&compose);
        hostile::assert_safe(&buffer, &["«path»"]);
        let shown = screen(&buffer);
        assert!(shown.contains(":13 (old)"), "{shown}");
        assert!(
            shown.contains("Ctrl+S save draft (not sent yet)"),
            "{shown}"
        );
    }

    #[test]
    fn an_edit_window_says_it_edits_your_draft() {
        use revu_review::domain::{CommentText, ReviewDraft};

        let commit = revu_kernel::CommitSha::new("0123456789abcdef0123456789abcdef01234567");
        let anchor = revu_kernel::LineAnchor {
            path: "src/limits.rs".into(),
            line: 13,
            side: revu_kernel::DiffSide::Right,
        };
        let mut draft = ReviewDraft::new(fixtures::id(7), commit.clone().unwrap()).unwrap();
        let id = draft.add(anchor.clone(), CommentText::parse("Use a const?").unwrap());
        let line = crate::tui::compose::DraftLine {
            commit: commit.unwrap(),
            anchor,
            editing: Some(id),
        };
        let shown = screen(&render(&Compose::draft(
            fixtures::id(7),
            line,
            "Use a const?",
        )));
        assert!(shown.contains("Your draft on src/limits.rs:13"), "{shown}");
        assert!(shown.contains("Use a const?"), "{shown}");
        assert!(
            shown.contains("Ctrl+S save changes (not sent yet)"),
            "{shown}"
        );
    }

    /// An app whose PR #7 has `n` drafts on src/limits.rs, written on HEAD.
    fn app_with_drafts(n: u32, body: &str, path: &str) -> App {
        use revu_review::domain::CommentText;

        let mut app = App::new();
        let mut draft =
            ReviewDraft::new(fixtures::id(7), revu_kernel::CommitSha::new(HEAD).unwrap()).unwrap();
        for line in 1..=n {
            let anchor = revu_kernel::LineAnchor {
                path: path.into(),
                line,
                side: revu_kernel::DiffSide::Right,
            };
            draft.add(anchor, CommentText::parse(body).unwrap());
        }
        app.drafts.insert(fixtures::id(7), draft);
        app
    }

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    fn review(verdict: Verdict, older: Option<&str>) -> Compose {
        Compose::review(
            fixtures::id(7),
            ReviewContext {
                verdict,
                older: older.map(|c| revu_kernel::CommitSha::new(c).unwrap()),
            },
        )
    }

    #[test]
    fn a_review_window_says_what_it_sends() {
        let app = app_with_drafts(2, "Use a const?\nIt reads better.", "src/limits.rs");
        let shown = screen(&render_in(&app, &review(Verdict::Approve, None)));
        assert!(shown.contains("Approve acme/api#7"), "{shown}");
        assert!(shown.contains("Ctrl+S send to acme/api#7"), "{shown}");
        assert!(
            shown.contains("Sends an approval, for commit 0123456"),
            "{shown}"
        );
        assert!(shown.contains("With your 2 draft comments:"), "{shown}");
        assert!(shown.contains("src/limits.rs:2  Use a const? …"), "{shown}");

        let shown = screen(&render(&review(Verdict::RequestChanges, None)));
        assert!(shown.contains("Request changes on acme/api#7"), "{shown}");
        assert!(shown.contains("No draft comments."), "{shown}");
        assert!(shown.contains("Say what needs to change."), "{shown}");
    }

    #[test]
    fn a_review_for_an_older_commit_says_so() {
        let app = app_with_drafts(1, "nit", "src/limits.rs");
        let older = review(
            Verdict::Comment,
            Some("fedcba9876543210fedcba9876543210fedcba98"),
        );
        let shown = screen(&render_in(&app, &older));
        assert!(
            shown.contains("for commit fedcba9: newer commits came since"),
            "{shown}"
        );
    }

    #[test]
    fn a_long_list_of_drafts_says_how_many_more() {
        let app = app_with_drafts(30, "nit", "src/limits.rs");
        let shown = screen(&render_in(&app, &review(Verdict::Comment, None)));
        assert!(shown.contains("With your 30 draft comments:"), "{shown}");
        assert!(shown.contains("more, as shown in the Files tab"), "{shown}");
    }

    #[test]
    fn drafts_in_a_review_show_their_hidden_characters() {
        let app = app_with_drafts(1, &hostile::text("«body»"), &hostile::text("«path»"));
        let buffer = render_in(&app, &review(Verdict::Comment, None));
        hostile::assert_safe(&buffer, &["«path»", "⟨U+202E⟩"]);
    }
}
