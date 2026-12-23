//! Sending a review: the summary window (`a`, `x`, `s`), and the review it
//! sends, made of the pull request's drafts. Sent once; the drafts go only
//! when GitHub has taken it.

use revu_review::domain::{CommentText, ReviewDraft, ReviewError, Verdict};

use super::PullRequestScreen;
use crate::tui::compose::{Compose, Purpose, ReviewContext};
use crate::tui::msg::Effect;

/// `a`, `x` or `s`: open the review window with `verdict`, bringing back a
/// kept summary. `Err` says why not, for the status bar.
pub fn open(
    screen: &mut PullRequestScreen,
    draft: Option<&ReviewDraft>,
    verdict: Verdict,
) -> Result<(), String> {
    let context = context(screen, draft, verdict)?;
    match &mut screen.review {
        Some(window) => {
            window.purpose = Purpose::Review(context);
            window.open = true;
        }
        None => screen.review = Some(Compose::review(screen.id.clone(), context)),
    }
    Ok(())
}

fn context(
    screen: &PullRequestScreen,
    draft: Option<&ReviewDraft>,
    verdict: Verdict,
) -> Result<ReviewContext, String> {
    let Some(pr) = &screen.pull_request else {
        return Err("The pull request is still loading.".into());
    };
    let older = draft
        .filter(|d| d.is_behind(&pr.details.head_sha))
        .map(|d| d.commit().clone());
    Ok(ReviewContext { verdict, older })
}

/// After a load: the head may have moved past the drafts' commit, so the
/// review window's question about it must follow.
pub fn refresh(screen: &mut PullRequestScreen, draft: Option<&ReviewDraft>) {
    let verdict = match screen.review.as_ref().map(|w| &w.purpose) {
        Some(Purpose::Review(context)) => context.verdict,
        _ => return,
    };
    if let Ok(context) = context(screen, draft, verdict)
        && let Some(window) = &mut screen.review
    {
        window.purpose = Purpose::Review(context);
    }
}

/// `Ctrl+S` in the review window, its own questions answered: make the
/// review from the drafts (none is fine for some verdicts) and send it, or
/// say in the window why GitHub wouldn't take it.
pub fn submit(
    screen: &mut PullRequestScreen,
    draft: Option<&ReviewDraft>,
    verdict: Verdict,
    body: Option<CommentText>,
    recheck: Option<revu_review::domain::Seen>,
) -> Vec<Effect> {
    let prepared = match (draft, &screen.pull_request) {
        (Some(draft), _) => draft.prepare(verdict, body).map_err(explain),
        (None, Some(pr)) => ReviewDraft::new(screen.id.clone(), pr.details.head_sha.clone())
            .map_err(|e| e.to_string())
            .and_then(|draft| draft.prepare(verdict, body).map_err(explain)),
        (None, None) => Err("The pull request is still loading.".into()),
    };
    let Some(window) = &mut screen.review else {
        return Vec::new();
    };
    match prepared {
        Ok(review) => {
            window.posting = true;
            vec![Effect::SubmitReview { review, recheck }]
        }
        Err(why) => {
            window.refused(why);
            Vec::new()
        }
    }
}

fn explain(error: ReviewError) -> String {
    match error {
        ReviewError::ChangesNeedAnExplanation => {
            "Requesting changes needs a summary: say what needs to change.".into()
        }
        ReviewError::NothingToSay => {
            "A comment review needs a summary, or a draft comment on a line.".into()
        }
    }
}

/// What the status bar says once GitHub has taken it.
pub fn sent(id: &revu_kernel::PullRequestRef, verdict: Verdict, comments: usize) -> String {
    let what = match verdict {
        Verdict::Approve => "approved",
        Verdict::RequestChanges => "changes requested",
        Verdict::Comment => "commented",
    };
    match comments {
        0 => format!("Review sent on {id}: {what}."),
        1 => format!("Review sent on {id}: {what}, with 1 comment."),
        n => format!("Review sent on {id}: {what}, with {n} comments."),
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use revu_kernel::CommitSha;
    use revu_review::domain::{PostError, ReviewSubmission, Verdict};

    use revu_review::domain::{Arrival, Seen};

    use crate::tui::app::{App, Screen};
    use crate::tui::fixtures::{self, files_app, pr_screen, press};
    use crate::tui::msg::{Effect, Msg};
    use crate::tui::update::update;

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    const NEWER: &str = "fedcba9876543210fedcba9876543210fedcba98";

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

    /// PR #42's Files tab with a draft on line 13.
    fn with_draft() -> App {
        let mut app = files_app();
        for _ in 0..3 {
            press(&mut app, KeyCode::Char('j'));
        }
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "nit");
        ctrl(&mut app, 's');
        app
    }

    fn sent(effects: Vec<Effect>) -> ReviewSubmission {
        match <[Effect; 1]>::try_from(effects) {
            Ok([Effect::SubmitReview { review, .. }]) => review,
            other => panic!("not one review sent: {other:?}"),
        }
    }

    /// GitHub's answer to the review just sent, with the drafts it carried:
    /// all of them, as they are now.
    fn answer(app: &mut App, result: Result<(), PostError>) -> Vec<Effect> {
        let comments = app.drafts.get(&fixtures::id(42)).map_or(Vec::new(), |d| {
            d.comments()
                .iter()
                .map(|c| (c.anchor.clone(), c.body.clone()))
                .collect()
        });
        update(
            app,
            Msg::ReviewSubmitted {
                id: fixtures::id(42),
                verdict: Verdict::Approve,
                comments,
                result,
            },
        )
    }

    fn unclear(arrival: Arrival) -> Result<(), PostError> {
        Err(PostError::Unclear {
            reason: "timed out".into(),
            arrival,
        })
    }

    fn notice(app: &mut App) -> String {
        let window = pr_screen(app).review.as_ref().expect("the review window");
        window
            .notice
            .as_ref()
            .map_or(String::new(), |n| n.text.clone())
    }

    fn status(app: &App) -> String {
        app.status
            .as_ref()
            .map_or(String::new(), |s| s.text.clone())
    }

    #[test]
    fn a_approves_with_the_drafts_on_their_commit() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        let review = sent(ctrl(&mut app, 's'));
        assert_eq!(review.verdict(), Verdict::Approve);
        assert_eq!(review.commit().as_str(), HEAD);
        assert_eq!(review.body(), None);
        assert_eq!(review.comments().len(), 1);
        assert_eq!(review.comments()[0].1.as_str(), "nit");
        assert!(pr_screen(&mut app).review.as_ref().unwrap().posting);
        // Locked while GitHub answers: no second review.
        assert_eq!(ctrl(&mut app, 's'), []);
    }

    #[test]
    fn an_approval_without_drafts_is_bare() {
        let mut app = files_app();
        press(&mut app, KeyCode::Char('1'));
        press(&mut app, KeyCode::Char('a'));
        let review = sent(ctrl(&mut app, 's'));
        assert_eq!(review.commit().as_str(), HEAD);
        assert!(review.comments().is_empty());
    }

    #[test]
    fn requesting_changes_needs_a_summary() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(ctrl(&mut app, 's'), []);
        assert!(
            notice(&mut app).contains("needs a summary"),
            "{}",
            notice(&mut app)
        );
        type_text(&mut app, "Handle the error.");
        let review = sent(ctrl(&mut app, 's'));
        assert_eq!(review.verdict(), Verdict::RequestChanges);
        assert_eq!(review.body().unwrap().as_str(), "Handle the error.");
    }

    #[test]
    fn a_comment_review_needs_something_to_say() {
        let mut app = files_app();
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(ctrl(&mut app, 's'), []);
        assert!(notice(&mut app).contains("needs a summary, or a draft"));
        type_text(&mut app, "Looks fine.");
        assert_eq!(sent(ctrl(&mut app, 's')).verdict(), Verdict::Comment);
    }

    #[test]
    fn once_sent_the_drafts_go_and_the_pull_request_reloads() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        assert_eq!(
            answer(&mut app, Ok(())),
            [
                Effect::LoadPullRequest(fixtures::id(42)),
                Effect::CatchUpList { round: 1 }
            ]
        );
        assert!(app.drafts.is_empty());
        assert!(pr_screen(&mut app).review.is_none());
        assert_eq!(
            status(&app),
            "Review sent on acme/api#42: approved, with 1 comment."
        );
        ctrl(&mut app, 'c');
        assert!(app.should_quit, "nothing left unsent");
    }

    #[test]
    fn a_refusal_keeps_everything() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        let refused = PostError::Refused("Can not approve your own pull request".into());
        assert_eq!(answer(&mut app, Err(refused)), []);
        assert_eq!(app.drafts.len(), 1);
        assert!(notice(&mut app).contains("Can not approve your own"));
        // Another verdict, at once.
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('s'));
        assert_eq!(sent(ctrl(&mut app, 's')).verdict(), Verdict::Comment);
    }

    #[test]
    fn found_after_no_clear_answer_you_decide_and_ctrl_y_clears_what_it_carried() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        assert_eq!(
            answer(&mut app, unclear(Arrival::Found)),
            [
                Effect::LoadPullRequest(fixtures::id(42)),
                Effect::CatchUpList { round: 1 }
            ]
        );
        assert_eq!(app.drafts.len(), 1, "nothing is decided for you");
        assert!(
            notice(&mut app).starts_with("Your review is on the pull request"),
            "{}",
            notice(&mut app)
        );

        // The reload it asked for arrives.
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(fixtures::with_files(42))),
            },
        );

        // A draft written after the attempt didn't go with it.
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('c'));
        type_text(&mut app, "later");
        ctrl(&mut app, 's');
        assert_eq!(app.drafts[&fixtures::id(42)].comments().len(), 2);

        press(&mut app, KeyCode::Char('a'));
        assert_eq!(
            ctrl(&mut app, 'y'),
            [
                Effect::LoadPullRequest(fixtures::id(42)),
                Effect::CatchUpList { round: 2 }
            ]
        );
        assert!(pr_screen(&mut app).review.is_none());
        let left = app.drafts[&fixtures::id(42)].comments();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].body.as_str(), "later");
        assert_eq!(
            status(&app),
            "Taken as sent: the review on acme/api#42 is closed, and the draft it carried is \
             cleared."
        );
    }

    #[test]
    fn found_after_no_clear_answer_sending_again_asks_first() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        answer(&mut app, unclear(Arrival::Found));
        assert_eq!(ctrl(&mut app, 's'), []);
        assert!(notice(&mut app).contains("sends it a second time"));
        sent(ctrl(&mut app, 's'));
    }

    #[test]
    fn not_found_yet_one_ctrl_s_looks_again_then_sends() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        answer(&mut app, unclear(Arrival::NotFound(Seen::default())));
        assert!(
            notice(&mut app).starts_with("Your review isn't on the pull request yet"),
            "{}",
            notice(&mut app)
        );
        assert_eq!(ctrl(&mut app, 'y'), [], "nothing to take as sent");
        assert_eq!(app.drafts.len(), 1);
        let effects = ctrl(&mut app, 's');
        assert!(
            matches!(
                effects[..],
                [Effect::SubmitReview {
                    recheck: Some(_),
                    ..
                }]
            ),
            "{effects:?}"
        );

        // It arrived after the first look: the second look finds it, and
        // nothing is sent; you decide, as for any found one.
        answer(
            &mut app,
            Err(PostError::Unclear {
                reason: "the first attempt arrived after the look".into(),
                arrival: Arrival::Found,
            }),
        );
        assert!(
            notice(&mut app).starts_with("Your review is on the pull request"),
            "{}",
            notice(&mut app)
        );
        assert_eq!(ctrl(&mut app, 's'), [], "sending again asks first");
    }

    #[test]
    fn a_bare_approval_with_an_unclear_answer_is_kept_and_still_asks() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        answer(&mut app, unclear(Arrival::Found));
        // No summary, but Esc keeps the window: dropping it would forget
        // that the review may be on GitHub already.
        press(&mut app, KeyCode::Esc);
        assert!(pr_screen(&mut app).review.is_some());
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(ctrl(&mut app, 's'), []);
        assert!(notice(&mut app).contains("sends it a second time"));

        // Leaving asks, and says what would be forgotten.
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.screen, Screen::PullRequest(_)));
        assert!(
            status(&app).contains("no clear answer from GitHub"),
            "{}",
            status(&app)
        );
    }

    #[test]
    fn unchecked_after_no_clear_answer_keeps_everything_and_asks_before_sending_again() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        ctrl(&mut app, 's');
        assert_eq!(
            answer(&mut app, unclear(Arrival::Unchecked("rate limited".into()))),
            [
                Effect::LoadPullRequest(fixtures::id(42)),
                Effect::CatchUpList { round: 1 }
            ]
        );
        assert_eq!(app.drafts.len(), 1);
        assert!(notice(&mut app).contains("The check: rate limited"));
        assert_eq!(ctrl(&mut app, 's'), []);
        assert!(notice(&mut app).contains("may already be sent"));
        sent(ctrl(&mut app, 's'));
    }

    #[test]
    fn drafts_on_an_older_commit_need_a_second_ctrl_s() {
        let mut app = with_draft();
        // The review window is open when the newer commit arrives.
        press(&mut app, KeyCode::Char('a'));
        let mut newer = fixtures::with_files(42);
        newer.details.head_sha = CommitSha::new(NEWER).unwrap();
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(newer)),
            },
        );
        assert_eq!(ctrl(&mut app, 's'), []);
        assert!(
            notice(&mut app).contains("on commit 0123456"),
            "{}",
            notice(&mut app)
        );
        let review = sent(ctrl(&mut app, 's'));
        assert_eq!(review.commit().as_str(), HEAD, "for the drafts' commit");
    }

    #[test]
    fn esc_keeps_the_summary_and_a_verdict_key_brings_it_back() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('x'));
        type_text(&mut app, "Handle the error.");
        press(&mut app, KeyCode::Esc);
        assert!(
            status(&app).contains("a, x or s to go back"),
            "{}",
            status(&app)
        );
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            pr_screen(&mut app).files.cursor,
            4,
            "keys are the tab's again"
        );
        press(&mut app, KeyCode::Char('s'));
        let review = sent(ctrl(&mut app, 's'));
        assert_eq!(review.verdict(), Verdict::Comment);
        assert_eq!(review.body().unwrap().as_str(), "Handle the error.");
    }

    #[test]
    fn leaving_with_a_kept_summary_asks_and_says_what() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "Nice.");
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.screen, Screen::PullRequest(_)));
        assert!(
            status(&app).contains("review summary isn't sent"),
            "{}",
            status(&app)
        );
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.screen, Screen::Inbox));
        assert_eq!(app.drafts.len(), 1, "the drafts stay");
    }

    #[test]
    fn an_answer_off_screen_still_clears_the_drafts() {
        let mut app = with_draft();
        press(&mut app, KeyCode::Char('q'));
        answer(&mut app, Ok(()));
        assert!(app.drafts.is_empty());
        assert_eq!(
            status(&app),
            "Review sent on acme/api#42: approved, with 1 comment."
        );
    }
}
