//! Draft comments on lines of the diff: starting one, and saving it. Drafts
//! are kept by the app, per pull request, and nothing here sends them.
//!
//! A review holds comments on one commit, so every draft of a pull request
//! is on the commit its first one was written on.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use revu_kernel::PullRequestRef;
use revu_review::domain::{CommentText, ReviewDraft};

use super::PullRequestScreen;
use crate::tui::compose::{Compose, DraftLine};

/// `c`: open the draft window on the line under the cursor. `Err` says
/// why not, for the status bar.
pub fn start(screen: &mut PullRequestScreen, draft: Option<&ReviewDraft>) -> Result<(), String> {
    let Some(pr) = &screen.pull_request else {
        return Err("The pull request is still loading.".into());
    };
    let anchor = screen.cursor_anchor()?;
    let head = &pr.details.head_sha;
    if let Some(draft) = draft {
        if draft.is_behind(head) {
            return Err(format!(
                "Your drafts are on commit {}, and this diff is a newer one: a review \
                 comments on one commit.",
                draft.commit().short()
            ));
        }
        if draft.comments().iter().any(|c| c.anchor == anchor) {
            return Err("This line has your draft already.".into());
        }
    }
    screen.draft_window = Some(Compose::draft(
        screen.id.clone(),
        DraftLine {
            commit: head.clone(),
            anchor,
        },
    ));
    Ok(())
}

/// `Ctrl+S` in the draft window: keep the draft. `Ok` says what happened,
/// `Err` why it wasn't kept, with the text left in the window.
pub fn save(
    drafts: &mut HashMap<PullRequestRef, ReviewDraft>,
    id: &PullRequestRef,
    line: DraftLine,
    body: CommentText,
) -> Result<String, String> {
    let draft = match drafts.entry(id.clone()) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry
            .insert(ReviewDraft::new(id.clone(), line.commit.clone()).map_err(|e| e.to_string())?),
    };
    // `start` checked both; they can only fail if a draft was saved while
    // this window was open.
    if draft.commit() != &line.commit {
        return Err(format!(
            "Your other drafts are on commit {}: a review comments on one commit.",
            draft.commit().short()
        ));
    }
    if draft.comments().iter().any(|c| c.anchor == line.anchor) {
        return Err("This line has your draft already.".into());
    }
    let saved = format!(
        "Draft saved on {}, not sent yet.",
        revu_kernel::text::plain(&line.anchor.to_string())
    );
    draft.add(line.anchor, body);
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use revu_kernel::{CommitSha, DiffSide, LineAnchor};

    use crate::tui::app::{App, Screen};
    use crate::tui::fixtures::{self, files_app, pr_screen, press};
    use crate::tui::msg::{Effect, Msg};
    use crate::tui::update::update;

    fn ctrl(app: &mut App, c: char) -> Vec<Effect> {
        update(
            app,
            Msg::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)),
        )
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    /// The Files tab, the cursor on diff row `row`.
    fn on_row(row: usize) -> App {
        let mut app = files_app();
        for _ in 0..row {
            press(&mut app, KeyCode::Char('j'));
        }
        app
    }

    /// A draft saved on row `row`, with `text`.
    fn saved(row: usize, text: &str) -> App {
        let mut app = on_row(row);
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, text);
        assert_eq!(ctrl(&mut app, 's'), [], "saving sends nothing");
        app
    }

    fn anchors(app: &App) -> Vec<LineAnchor> {
        app.drafts.get(&fixtures::id(42)).map_or(Vec::new(), |d| {
            d.comments().iter().map(|c| c.anchor.clone()).collect()
        })
    }

    fn status(app: &App) -> String {
        app.status
            .as_ref()
            .map_or(String::new(), |s| s.text.clone())
    }

    fn anchor(line: u32, side: DiffSide) -> LineAnchor {
        LineAnchor {
            path: "src/limits.rs".into(),
            line,
            side,
        }
    }

    #[test]
    fn c_opens_a_draft_on_the_line_and_ctrl_s_saves_it_without_sending() {
        let mut app = saved(3, "nit: q");
        assert_eq!(anchors(&app), [anchor(13, DiffSide::Right)]);
        let draft = &app.drafts[&fixtures::id(42)];
        assert_eq!(draft.comments()[0].body.as_str(), "nit: q");
        assert_eq!(draft.commit(), &fixtures::with_files(42).details.head_sha);
        assert!(pr_screen(&mut app).draft_window.is_none());
        assert_eq!(
            status(&app),
            "Draft saved on src/limits.rs:13, not sent yet."
        );
    }

    #[test]
    fn a_removed_line_takes_its_draft_on_the_old_side() {
        let app = saved(2, "why?");
        assert_eq!(anchors(&app), [anchor(13, DiffSide::Left)]);
    }

    #[test]
    fn a_hunk_header_has_no_line_to_comment_on() {
        let mut app = on_row(0);
        press(&mut app, KeyCode::Char('c'));
        assert!(pr_screen(&mut app).draft_window.is_none());
        assert!(status(&app).contains("hunk's header"), "{}", status(&app));
    }

    #[test]
    fn a_line_takes_one_draft() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('c'));
        assert!(pr_screen(&mut app).draft_window.is_none());
        assert_eq!(status(&app), "This line has your draft already.");
        // Another line is fine.
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "two");
        ctrl(&mut app, 's');
        assert_eq!(anchors(&app).len(), 2);
    }

    #[test]
    fn esc_asks_before_dropping_a_draft_being_written() {
        let mut app = on_row(3);
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Esc);
        assert!(
            pr_screen(&mut app).draft_window.is_none(),
            "empty: closes at once"
        );

        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "half");
        press(&mut app, KeyCode::Esc);
        assert!(pr_screen(&mut app).draft_window.is_some());
        press(&mut app, KeyCode::Esc);
        assert!(pr_screen(&mut app).draft_window.is_none());
        assert!(app.drafts.is_empty());
    }

    #[test]
    fn hidden_characters_are_saved_only_when_confirmed() {
        let mut app = on_row(3);
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "ok");
        update(&mut app, Msg::Paste("\u{202E}".into()));
        ctrl(&mut app, 's');
        assert!(app.drafts.is_empty());
        ctrl(&mut app, 's');
        assert_eq!(
            app.drafts[&fixtures::id(42)].comments()[0].body.as_str(),
            "ok\u{202E}"
        );
    }

    #[test]
    fn drafts_stay_when_leaving_the_pull_request() {
        let mut app = saved(3, "nit");
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.screen, Screen::Inbox), "drafts don't hold you");
        press(&mut app, KeyCode::Enter);
        assert_eq!(anchors(&app).len(), 1);
    }

    #[test]
    fn quitting_with_drafts_asks_first() {
        let mut app = saved(3, "nit");
        ctrl(&mut app, 'c');
        assert!(!app.should_quit);
        assert_eq!(
            status(&app),
            "Your draft comment isn't sent: Ctrl+C again to quit anyway."
        );
        ctrl(&mut app, 'c');
        assert!(app.should_quit);

        // From the list: q, and another key in between takes it back.
        let mut app = saved(3, "nit");
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Char('q'));
        assert!(!app.should_quit);
        assert!(status(&app).contains("q again to quit"), "{}", status(&app));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('q'));
        assert!(!app.should_quit);
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn after_a_newer_commit_new_drafts_wait() {
        let mut app = saved(3, "nit");
        press(&mut app, KeyCode::Char('r'));
        let mut newer = fixtures::with_files(42);
        newer.details.head_sha =
            CommitSha::new("fedcba9876543210fedcba9876543210fedcba98").unwrap();
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(newer)),
            },
        );
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('c'));
        assert!(pr_screen(&mut app).draft_window.is_none());
        assert!(
            status(&app).contains("on commit 0123456"),
            "{}",
            status(&app)
        );
        assert_eq!(anchors(&app).len(), 1, "the draft is kept");
    }

    #[test]
    fn a_paste_goes_to_the_draft_window() {
        let mut app = on_row(3);
        press(&mut app, KeyCode::Char('c'));
        update(&mut app, Msg::Paste("a\nq".into()));
        let window = pr_screen(&mut app).draft_window.as_ref().unwrap();
        assert_eq!(window.editor.text(), "a\nq");
    }

    #[test]
    fn a_saved_draft_shows_on_a_diff_drawn_before() {
        let shown = |app: &App| {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 30)).unwrap();
            terminal
                .draw(|frame| crate::tui::view::draw(frame, app))
                .unwrap();
            let buffer = terminal.backend().buffer();
            buffer
                .content()
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
        };
        let mut app = on_row(3);
        assert!(!shown(&app).contains("your draft"));
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "nit");
        ctrl(&mut app, 's');
        assert!(shown(&app).contains("your draft · not sent yet"));
    }
}
