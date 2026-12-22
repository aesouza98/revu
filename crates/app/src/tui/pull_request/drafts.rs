//! Draft comments on lines of the diff: writing, editing and deleting them.
//! Drafts are kept by the app, per pull request, and nothing here sends
//! them.
//!
//! A review holds comments on one commit, so every draft of a pull request
//! is on the commit its first one was written on.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use revu_kernel::PullRequestRef;
use revu_review::domain::{CommentText, DraftComment, ReviewDraft};

use super::PullRequestScreen;
use crate::tui::compose::{Compose, DraftLine};

/// `c`: open the draft window on the line under the cursor, with the
/// line's draft if it has one. `Err` says why not, for the status bar.
pub fn start(screen: &mut PullRequestScreen, draft: Option<&ReviewDraft>) -> Result<(), String> {
    let (anchor, existing) = at_cursor(screen, draft)?;
    let Some(pr) = &screen.pull_request else {
        return Err("The pull request is still loading.".into());
    };
    let line = DraftLine {
        commit: pr.details.head_sha.clone(),
        anchor,
        editing: existing.map(|c| c.id),
    };
    let text = existing.map_or("", |c| c.body.as_str());
    screen.draft_window = Some(Compose::draft(screen.id.clone(), line, text));
    Ok(())
}

/// The line under the cursor, and your draft on it if there is one. `Err`
/// when there is no line, or when your drafts are on an older commit: then
/// the lines on screen aren't the ones they were written on.
fn at_cursor<'a>(
    screen: &PullRequestScreen,
    draft: Option<&'a ReviewDraft>,
) -> Result<(revu_kernel::LineAnchor, Option<&'a DraftComment>), String> {
    let Some(pr) = &screen.pull_request else {
        return Err("The pull request is still loading.".into());
    };
    let anchor = screen.cursor_anchor()?;
    let Some(draft) = draft else {
        return Ok((anchor, None));
    };
    if draft.is_behind(&pr.details.head_sha) {
        return Err(format!(
            "Your drafts are on commit {}, older than this diff: a review comments on one \
             commit. D deletes them.",
            draft.commit().short()
        ));
    }
    let existing = draft.comments().iter().find(|c| c.anchor == anchor);
    Ok((anchor, existing))
}

/// `d`: your draft on the cursor's line, to delete: its id and where it is,
/// for the question. `Err` says why there's none.
pub fn to_delete(
    screen: &PullRequestScreen,
    draft: Option<&ReviewDraft>,
) -> Result<(revu_review::domain::DraftId, String), String> {
    match at_cursor(screen, draft)? {
        (anchor, Some(comment)) => Ok((comment.id, revu_kernel::text::plain(&anchor.to_string()))),
        (_, None) => Err("No draft of yours on this line.".into()),
    }
}

/// Delete one draft. A pull request left without drafts has no draft
/// review at all, so the next draft starts on the head of that moment.
pub fn remove(
    drafts: &mut HashMap<PullRequestRef, ReviewDraft>,
    id: &PullRequestRef,
    comment: revu_review::domain::DraftId,
) {
    if let Some(draft) = drafts.get_mut(id) {
        draft.remove(comment);
        if draft.is_empty() {
            drafts.remove(id);
        }
    }
}

/// Delete the drafts a review carried, as they were when it was sent: a
/// draft changed since keeps its change, which isn't on GitHub.
pub fn remove_carried(
    drafts: &mut HashMap<PullRequestRef, ReviewDraft>,
    id: &PullRequestRef,
    carried: &[(revu_kernel::LineAnchor, revu_review::domain::CommentText)],
) -> usize {
    let Some(draft) = drafts.get(id) else {
        return 0;
    };
    let gone: Vec<_> = draft
        .comments()
        .iter()
        .filter(|c| carried.iter().any(|(a, b)| *a == c.anchor && *b == c.body))
        .map(|c| c.id)
        .collect();
    for comment in &gone {
        remove(drafts, id, *comment);
    }
    gone.len()
}

/// `Ctrl+S` in the draft window: keep the draft. `Ok` says what happened,
/// `Err` why it wasn't kept, with the text left in the window.
pub fn save(
    drafts: &mut HashMap<PullRequestRef, ReviewDraft>,
    id: &PullRequestRef,
    line: DraftLine,
    body: CommentText,
) -> Result<String, String> {
    let place = revu_kernel::text::plain(&line.anchor.to_string());
    if let Some(editing) = line.editing {
        let edited = drafts.get_mut(id).is_some_and(|d| d.edit(editing, body));
        return if edited {
            Ok(format!("Draft on {place} saved, not sent yet."))
        } else {
            Err("This draft was deleted meanwhile.".into())
        };
    }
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
    draft.add(line.anchor, body);
    Ok(format!("Draft saved on {place}, not sent yet."))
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
    fn c_on_a_line_with_a_draft_edits_it() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('c'));
        let window = pr_screen(&mut app).draft_window.as_ref().unwrap();
        assert_eq!(window.editor.text(), "one");
        type_text(&mut app, " more");
        assert_eq!(ctrl(&mut app, 's'), []);
        let draft = &app.drafts[&fixtures::id(42)];
        assert_eq!(draft.comments().len(), 1);
        assert_eq!(draft.comments()[0].body.as_str(), "one more");
        assert_eq!(
            status(&app),
            "Draft on src/limits.rs:13 saved, not sent yet."
        );
    }

    #[test]
    fn esc_asks_only_when_an_edit_changed_something() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Esc);
        assert!(
            pr_screen(&mut app).draft_window.is_none(),
            "unchanged: closes"
        );

        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "!");
        press(&mut app, KeyCode::Esc);
        let notice = pr_screen(&mut app)
            .draft_window
            .as_ref()
            .unwrap()
            .notice
            .clone();
        assert!(notice.unwrap().text.contains("drop your changes"));
        press(&mut app, KeyCode::Esc);
        assert!(pr_screen(&mut app).draft_window.is_none());
        assert_eq!(
            app.drafts[&fixtures::id(42)].comments()[0].body.as_str(),
            "one"
        );
    }

    #[test]
    fn emptying_a_draft_points_to_d() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        ctrl(&mut app, 's');
        let notice = pr_screen(&mut app)
            .draft_window
            .as_ref()
            .unwrap()
            .notice
            .clone();
        assert!(notice.unwrap().text.contains("d on its line"));
        assert_eq!(
            app.drafts[&fixtures::id(42)].comments()[0].body.as_str(),
            "one"
        );
    }

    #[test]
    fn d_deletes_the_lines_draft_after_asking() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "two");
        ctrl(&mut app, 's');

        press(&mut app, KeyCode::Char('d'));
        assert_eq!(
            status(&app),
            "d again to delete your draft on src/limits.rs:14."
        );
        // Another key takes the question back.
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(
            status(&app),
            "d again to delete your draft on src/limits.rs:13."
        );
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(status(&app), "Draft on src/limits.rs:13 deleted.");
        assert_eq!(anchors(&app), [anchor(14, DiffSide::Right)]);

        press(&mut app, KeyCode::Char('d'));
        assert_eq!(status(&app), "No draft of yours on this line.");
    }

    #[test]
    fn deleting_the_last_draft_leaves_nothing_to_lose() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('d'));
        assert!(app.drafts.is_empty(), "no empty draft review is kept");
        ctrl(&mut app, 'c');
        assert!(app.should_quit, "nothing to ask about");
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
    fn with_drafts_esc_on_the_list_clears_a_search_without_asking() {
        let mut app = saved(3, "nit");
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.screen, Screen::Inbox));
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('x'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        assert!(app.inbox.search.is_none());
        assert!(app.status.is_none(), "{}", status(&app));
        // Then Esc asks, as q does.
        press(&mut app, KeyCode::Esc);
        assert!(status(&app).contains("q again to quit"), "{}", status(&app));
        assert!(!app.should_quit);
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
    fn after_a_newer_commit_new_drafts_wait_until_d_clears_the_old() {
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
        assert!(status(&app).contains("D deletes them"), "{}", status(&app));
        // d can't reach it: the line on screen isn't the one it's on.
        press(&mut app, KeyCode::Char('d'));
        assert!(
            status(&app).contains("on commit 0123456"),
            "{}",
            status(&app)
        );
        assert_eq!(anchors(&app).len(), 1, "the draft is kept");

        press(&mut app, KeyCode::Char('D'));
        assert_eq!(
            status(&app),
            "D again to delete your draft on this pull request."
        );
        press(&mut app, KeyCode::Char('D'));
        assert!(app.drafts.is_empty());
        // Now a draft starts on the new head.
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "fresh");
        ctrl(&mut app, 's');
        assert_eq!(
            app.drafts[&fixtures::id(42)].commit().as_str(),
            "fedcba9876543210fedcba9876543210fedcba98"
        );
    }

    #[test]
    fn capital_d_asks_and_names_how_many() {
        let mut app = saved(3, "one");
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "two");
        ctrl(&mut app, 's');
        press(&mut app, KeyCode::Char('D'));
        assert_eq!(
            status(&app),
            "D again to delete all 2 of your drafts on this pull request."
        );
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('D'));
        assert_eq!(anchors(&app).len(), 2, "taken back by j");
        press(&mut app, KeyCode::Char('D'));
        assert!(app.drafts.is_empty());
        press(&mut app, KeyCode::Char('D'));
        assert_eq!(status(&app), "No drafts of yours on this pull request.");
    }

    #[test]
    fn ctrl_d_still_scrolls_half_a_page() {
        let mut app = saved(3, "one");
        pr_screen(&mut app).files.height.set(4);
        ctrl(&mut app, 'd');
        assert_eq!(anchors(&app).len(), 1);
        assert_eq!(pr_screen(&mut app).files.cursor, 5);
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
        // And goes when deleted.
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('d'));
        assert!(!shown(&app).contains("your draft"));
    }
}
