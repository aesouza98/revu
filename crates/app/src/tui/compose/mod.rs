//! The compose window: writing a comment and posting it once, saving a
//! draft on a line of the diff, or writing a review's summary and sending
//! the review once.
//!
//! A comment on the conversation: `Esc` closes the window and keeps the
//! comment, so the pull request can be read (or checked, after no clear
//! answer from GitHub) and `C` brings the comment back; `Ctrl+D` discards it.
//!
//! A draft on a line, new or being edited: `Ctrl+S` saves it, and nothing
//! is sent. `Esc` closes the window, asking first if that would drop text
//! or changes.
//!
//! A review: like a comment on the conversation, `Esc` keeps the summary
//! and `Ctrl+D` discards it; `a`, `x` or `s` brings it back.
//!
//! Its own keys (`Ctrl+S`, `Esc`, `Ctrl+D`) are checked before the editor sees a key,
//! and a paste arrives as text ([`Compose::paste`]), never as keys, so a
//! pasted line break can't act as a key. Hidden characters are drawn as
//! `⟨U+XXXX⟩` and posted only after a second `Ctrl+S`: what you see is what
//! gets posted.

mod view;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use revu_editor::Editor;
use revu_kernel::{CommitSha, LineAnchor, PullRequestRef};
use revu_review::domain::{CommentText, DraftId, MAX_COMMENT_CHARS, PostError, TextError, Verdict};

use super::msg::Effect;
use super::view::format::thousands;

pub use view::draw;

/// A comment being written for a pull request's conversation.
#[derive(Debug)]
pub struct Compose {
    pub target: PullRequestRef,
    pub purpose: Purpose,
    pub editor: Editor,
    /// Shown over the pull request. Closed, it keeps the comment until `C`.
    pub open: bool,
    /// Sent, and waiting for GitHub's answer: nothing can be edited or sent.
    pub posting: bool,
    /// An earlier attempt got no clear answer, so it may be on GitHub.
    pub uncertain: bool,
    pub notice: Option<Notice>,
    /// The text as it was when the window opened: closing loses nothing
    /// while it's unchanged.
    original: String,
    /// What the last key asked to confirm: the same key again goes ahead.
    armed: Option<Ask>,
    /// What this run of `Ctrl+S` presses has confirmed.
    confirmed: Vec<Ask>,
}

/// What the window writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// A comment on the pull request's conversation, posted at once.
    Conversation,
    /// A draft on a line of the diff, saved and not sent.
    Draft(DraftLine),
    /// A review's summary, sent with the pull request's drafts.
    Review(ReviewContext),
}

/// What a review window needs to know beyond its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewContext {
    pub verdict: Verdict,
    /// The drafts' commit, when the pull request has newer ones: the review
    /// goes for this one. Kept current by the screen.
    pub older: Option<CommitSha>,
}

/// Where a draft goes: a line, on the diff of one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftLine {
    /// The pull request's head when the window opened: the diff the line
    /// was picked on.
    pub commit: CommitSha,
    pub anchor: LineAnchor,
    /// The draft being edited; `None` for a new one.
    pub editing: Option<DraftId>,
}

/// A line under the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub kind: NoticeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// Asks before going ahead.
    Ask,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    Discard,
    PostAgain,
    /// Post, or save, hidden characters.
    PostHidden,
    /// Send a review for an older commit than the head.
    SendOlder,
}

/// What the screen does after a key.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Stay,
    /// Close the window, keeping the comment.
    Hide,
    /// Close the window and drop the comment.
    Discard,
    Post(Effect),
    /// Save the draft; nothing is sent.
    Save {
        line: DraftLine,
        body: CommentText,
    },
    /// Send the review, if the drafts make one GitHub takes. The screen
    /// checks, then marks the window [`Compose::posting`].
    Submit {
        verdict: Verdict,
        body: Option<CommentText>,
    },
}

impl Compose {
    /// A comment on the pull request's conversation.
    pub fn new(target: PullRequestRef) -> Self {
        Self {
            target,
            purpose: Purpose::Conversation,
            // The kernel's list, so the editor shows exactly what the rest
            // of revu treats as hidden.
            editor: Editor::new()
                .with_invisible(revu_kernel::text::is_hidden)
                .with_max_chars(MAX_COMMENT_CHARS),
            open: true,
            posting: false,
            uncertain: false,
            notice: None,
            original: String::new(),
            armed: None,
            confirmed: Vec::new(),
        }
    }

    /// A draft on a line of the diff, new or (with [`DraftLine::editing`])
    /// to edit, starting from `text`.
    pub fn draft(target: PullRequestRef, line: DraftLine, text: &str) -> Self {
        let mut compose = Self {
            purpose: Purpose::Draft(line),
            ..Self::new(target)
        };
        compose.editor.set_text(text);
        compose.original = compose.editor.text().to_owned();
        compose
    }

    /// A review's summary.
    pub fn review(target: PullRequestRef, context: ReviewContext) -> Self {
        Self {
            purpose: Purpose::Review(context),
            ..Self::new(target)
        }
    }

    pub fn is_draft(&self) -> bool {
        matches!(self.purpose, Purpose::Draft(_))
    }

    /// Whether the text differs from what the window opened with.
    pub fn is_changed(&self) -> bool {
        self.editor.text() != self.original
    }

    /// Whether closing would lose something.
    pub fn has_text(&self) -> bool {
        !self.editor.is_empty()
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Next {
        let armed = self.armed.take();
        if self.posting {
            return Next::Stay;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('s') if ctrl => return self.post(armed),
            KeyCode::Esc if self.is_draft() => {
                if !self.is_changed() || armed == Some(Ask::Discard) {
                    return Next::Discard;
                }
                self.confirmed.clear();
                let what = if self.original.is_empty() {
                    "Esc again to drop this draft."
                } else {
                    "Esc again to drop your changes; the draft stays as it was."
                };
                self.ask(Ask::Discard, what.into());
                return Next::Stay;
            }
            KeyCode::Esc => {
                self.confirmed.clear();
                return if self.has_text() {
                    self.open = false;
                    Next::Hide
                } else {
                    Next::Discard
                };
            }
            KeyCode::Char('d') if ctrl && !self.is_draft() => {
                if !self.has_text() || armed == Some(Ask::Discard) {
                    return Next::Discard;
                }
                self.confirmed.clear();
                let what = match self.purpose {
                    Purpose::Review(_) => "Ctrl+D again to discard this summary; your drafts stay.",
                    _ => "Ctrl+D again to discard this comment.",
                };
                self.ask(Ask::Discard, what.into());
                return Next::Stay;
            }
            _ => {}
        }
        self.confirmed.clear();
        if self.editor.handle_key(key) {
            self.notice = None;
        }
        Next::Stay
    }

    /// Pasted text, inserted as text: its line breaks are line breaks.
    pub fn paste(&mut self, text: &str) {
        if self.posting {
            return;
        }
        self.armed = None;
        self.confirmed.clear();
        let dropped = self.editor.insert_str(text);
        self.notice = (dropped > 0).then(|| Notice {
            text: format!(
                "{dropped} characters were left out: a comment holds at most {}.",
                thousands(MAX_COMMENT_CHARS)
            ),
            kind: NoticeKind::Error,
        });
    }

    /// `Ctrl+S`: post, save a draft, or send a review, unless something
    /// needs confirming first. Each such question needs its own second
    /// `Ctrl+S`.
    fn post(&mut self, armed: Option<Ask>) -> Next {
        if let Some(ask) = armed.filter(|&a| a != Ask::Discard) {
            self.confirmed.push(ask);
        }
        let verb = match self.purpose {
            Purpose::Conversation => "post",
            Purpose::Draft(_) => "save",
            Purpose::Review(_) => "send",
        };
        let body = match self.body() {
            Ok(body) => body,
            Err(why) => {
                self.confirmed.clear();
                self.refused(why);
                return Next::Stay;
            }
        };
        if self.uncertain && !self.confirmed.contains(&Ask::PostAgain) {
            let text = match self.purpose {
                Purpose::Review(_) => {
                    "It may already be sent: Esc to check the pull request (a, x or s brings \
                     this back), or Ctrl+S again to send it anyway."
                }
                _ => {
                    "It may already be posted: Esc to check the conversation (C brings \
                     this back), or Ctrl+S again to post it anyway."
                }
            };
            self.ask(Ask::PostAgain, text.into());
            return Next::Stay;
        }
        if let Purpose::Review(ReviewContext {
            older: Some(commit),
            ..
        }) = &self.purpose
            && !self.confirmed.contains(&Ask::SendOlder)
        {
            let text = format!(
                "Your drafts are on commit {0}, and newer commits came since: the review goes \
                 for {0}, and GitHub marks a comment outdated where its line changed. Ctrl+S \
                 again to send.",
                commit.short()
            );
            self.ask(Ask::SendOlder, text);
            return Next::Stay;
        }
        let hidden = self.editor.token_count();
        if hidden > 0 && !self.confirmed.contains(&Ask::PostHidden) {
            let what = if hidden == 1 {
                "1 hidden character".to_owned()
            } else {
                format!("{hidden} hidden characters")
            };
            self.ask(
                Ask::PostHidden,
                format!(
                    "{what}, shown as ⟨U+…⟩, would be posted as they are. \
                     Ctrl+S again to {verb} anyway, or delete them."
                ),
            );
            return Next::Stay;
        }
        self.confirmed.clear();
        self.notice = None;
        match (&self.purpose, body) {
            (Purpose::Review(context), body) => Next::Submit {
                verdict: context.verdict,
                body,
            },
            (_, None) => unreachable!("only a review's summary may be empty"),
            (Purpose::Draft(line), Some(body)) => Next::Save {
                line: line.clone(),
                body,
            },
            (Purpose::Conversation, Some(body)) => {
                self.posting = true;
                Next::Post(Effect::PostComment {
                    id: self.target.clone(),
                    body,
                })
            }
        }
    }

    /// The text, checked. A review's summary may be left empty (`None`);
    /// every other text must have something visible.
    fn body(&self) -> Result<Option<CommentText>, String> {
        let text = self.editor.text();
        let review = matches!(self.purpose, Purpose::Review(_));
        if review && text.trim().is_empty() {
            return Ok(None);
        }
        CommentText::parse(text)
            .map(Some)
            .map_err(|error| match error {
                TextError::Blank if review => {
                    "The summary has nothing visible: delete what's there, or write something."
                        .into()
                }
                TextError::Blank if self.is_draft() => {
                    "Nothing to save: the comment has no visible text. To delete a draft, d on \
                 its line."
                        .into()
                }
                TextError::Blank => "Nothing to post: the comment has no visible text.".into(),
                TextError::TooLong { chars, max } => format!(
                    "Too long: {} characters, GitHub takes at most {}.",
                    thousands(chars),
                    thousands(max)
                ),
            })
    }

    /// It couldn't be saved or sent: say why, and keep the text.
    pub fn refused(&mut self, why: String) {
        self.notice = Some(Notice {
            text: why,
            kind: NoticeKind::Error,
        });
    }

    fn ask(&mut self, ask: Ask, text: String) {
        self.armed = Some(ask);
        self.notice = Some(Notice {
            text,
            kind: NoticeKind::Ask,
        });
    }

    /// GitHub didn't take it: say why, and let the text be edited or sent
    /// again. After no clear answer, sending again first asks.
    pub fn failed(&mut self, error: &PostError) {
        self.posting = false;
        let text = match (error.may_have_posted(), &self.purpose) {
            (true, Purpose::Review(_)) => format!(
                "{error}. Esc closes this window to check the pull request (just \
                 refreshed); a, x or s brings your summary back."
            ),
            (true, _) => format!(
                "{error}. Esc closes this window to check the conversation (just \
                 refreshed); C brings your text back."
            ),
            (false, Purpose::Review(_)) => format!("Not sent: {error}"),
            (false, _) => format!("Not posted: {error}"),
        };
        self.uncertain |= error.may_have_posted();
        self.notice = Some(Notice {
            text,
            kind: NoticeKind::Error,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::fixtures;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl_s() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)
    }

    fn ctrl_d() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)
    }

    fn typed(text: &str) -> Compose {
        let mut compose = Compose::new(fixtures::id(7));
        for c in text.chars() {
            compose.on_key(key(KeyCode::Char(c)));
        }
        compose
    }

    fn posts(compose: &mut Compose, body: &str) {
        assert_eq!(
            compose.on_key(ctrl_s()),
            Next::Post(Effect::PostComment {
                id: fixtures::id(7),
                body: CommentText::parse(body).unwrap(),
            })
        );
        assert!(compose.posting);
    }

    fn asks(compose: &mut Compose, about: &str) {
        assert_eq!(compose.on_key(ctrl_s()), Next::Stay);
        let notice = compose.notice.clone().expect("a question");
        assert_eq!(notice.kind, NoticeKind::Ask);
        assert!(notice.text.contains(about), "{notice:?}");
    }

    #[test]
    fn ctrl_s_posts_once() {
        let mut compose = typed("LGTM");
        posts(&mut compose, "LGTM");
        // Nothing moves while GitHub answers: no edits, no second post.
        assert_eq!(compose.on_key(ctrl_s()), Next::Stay);
        assert_eq!(compose.on_key(key(KeyCode::Char('x'))), Next::Stay);
        assert_eq!(compose.on_key(key(KeyCode::Esc)), Next::Stay);
        assert_eq!(compose.on_key(ctrl_d()), Next::Stay);
        compose.paste("more");
        assert_eq!(compose.editor.text(), "LGTM");
    }

    #[test]
    fn nothing_visible_is_not_posted() {
        let mut compose = Compose::new(fixtures::id(7));
        compose.paste("\u{200B}\n ");
        assert_eq!(compose.on_key(ctrl_s()), Next::Stay);
        let notice = compose.notice.clone().unwrap();
        assert_eq!(notice.kind, NoticeKind::Error);
        assert!(notice.text.contains("no visible text"), "{notice:?}");
    }

    #[test]
    fn esc_closes_and_keeps_the_text() {
        assert_eq!(
            Compose::new(fixtures::id(7)).on_key(key(KeyCode::Esc)),
            Next::Discard,
            "an empty window has nothing to keep"
        );
        let mut compose = typed("half a thought");
        assert_eq!(compose.on_key(key(KeyCode::Esc)), Next::Hide);
        assert!(!compose.open);
        assert_eq!(compose.editor.text(), "half a thought");
    }

    #[test]
    fn ctrl_d_asks_before_discarding() {
        assert_eq!(
            Compose::new(fixtures::id(7)).on_key(ctrl_d()),
            Next::Discard
        );
        let mut compose = typed("half a thought");
        assert_eq!(compose.on_key(ctrl_d()), Next::Stay);
        // Any other key takes the question back.
        compose.on_key(key(KeyCode::Left));
        assert_eq!(compose.on_key(ctrl_d()), Next::Stay);
        assert_eq!(compose.on_key(ctrl_d()), Next::Discard);
    }

    #[test]
    fn hidden_characters_are_posted_only_when_confirmed() {
        let mut compose = typed("ok");
        compose.paste("\u{202E}");
        asks(&mut compose, "1 hidden character");
        posts(&mut compose, "ok\u{202E}");

        // Deleting them instead posts with a single Ctrl+S.
        let mut compose = typed("ok");
        compose.paste("\u{202E}");
        asks(&mut compose, "hidden");
        compose.on_key(key(KeyCode::Backspace));
        posts(&mut compose, "ok");
    }

    #[test]
    fn a_paste_is_text_and_its_line_breaks_are_not_enter() {
        let mut compose = typed("a");
        compose.paste("b\r\nc\n");
        assert_eq!(compose.editor.text(), "ab\nc\n");
        assert_eq!(compose.notice, None);
    }

    #[test]
    fn a_paste_past_the_limit_says_what_was_left_out() {
        let mut compose = Compose::new(fixtures::id(7));
        compose.paste(&"x".repeat(MAX_COMMENT_CHARS + 10));
        assert_eq!(compose.editor.text().len(), MAX_COMMENT_CHARS);
        assert!(
            compose
                .notice
                .unwrap()
                .text
                .starts_with("10 characters were left out")
        );
    }

    #[test]
    fn a_refusal_keeps_the_text_and_a_retry_is_one_key() {
        let mut compose = typed("LGTM");
        posts(&mut compose, "LGTM");
        compose.failed(&PostError::Refused("Unprocessable Entity: locked".into()));
        assert!(!compose.posting && !compose.uncertain);
        assert_eq!(compose.editor.text(), "LGTM");
        assert!(compose.notice.clone().unwrap().text.contains("locked"));
        posts(&mut compose, "LGTM");
    }

    #[test]
    fn after_no_clear_answer_posting_again_asks_first() {
        let mut compose = typed("LGTM");
        compose.paste("\u{200B}");
        compose.on_key(ctrl_s());
        posts(&mut compose, "LGTM\u{200B}");
        compose.failed(&PostError::Unknown("timed out".into()));
        assert!(compose.uncertain);
        // Each question needs its own second Ctrl+S.
        asks(&mut compose, "may already be posted");
        asks(&mut compose, "hidden");
        posts(&mut compose, "LGTM\u{200B}");
    }

    // --- A review's summary ---

    fn reviewing(verdict: Verdict, older: Option<&str>) -> Compose {
        Compose::review(
            fixtures::id(7),
            ReviewContext {
                verdict,
                older: older.map(|c| CommitSha::new(c).unwrap()),
            },
        )
    }

    #[test]
    fn an_empty_summary_is_no_summary() {
        let mut compose = reviewing(Verdict::Approve, None);
        compose.paste("  \n ");
        assert_eq!(
            compose.on_key(ctrl_s()),
            Next::Submit {
                verdict: Verdict::Approve,
                body: None
            }
        );
        assert!(
            !compose.posting,
            "the screen marks it, once the review is made"
        );
    }

    #[test]
    fn a_summary_of_only_hidden_characters_is_refused() {
        let mut compose = reviewing(Verdict::Comment, None);
        compose.paste("\u{200B}");
        assert_eq!(compose.on_key(ctrl_s()), Next::Stay);
        assert!(compose.notice.unwrap().text.contains("nothing visible"));
    }

    #[test]
    fn a_review_for_an_older_commit_asks_first() {
        let older = "fedcba9876543210fedcba9876543210fedcba98";
        let mut compose = reviewing(Verdict::Approve, Some(older));
        assert_eq!(compose.on_key(ctrl_s()), Next::Stay);
        let notice = compose.notice.clone().unwrap();
        assert_eq!(notice.kind, NoticeKind::Ask);
        assert!(notice.text.contains("commit fedcba9"), "{notice:?}");
        assert!(matches!(compose.on_key(ctrl_s()), Next::Submit { .. }));
    }

    #[test]
    fn after_no_clear_answer_a_review_asks_before_each_question() {
        let older = "fedcba9876543210fedcba9876543210fedcba98";
        let mut compose = reviewing(Verdict::Approve, Some(older));
        compose.paste("ok\u{202E}");
        compose.failed(&PostError::Unknown("timed out".into()));
        assert!(
            compose
                .notice
                .clone()
                .unwrap()
                .text
                .contains("a, x or s brings")
        );
        asks(&mut compose, "may already be sent");
        asks(&mut compose, "newer commits");
        asks(&mut compose, "hidden");
        assert!(matches!(compose.on_key(ctrl_s()), Next::Submit { .. }));
    }

    #[test]
    fn esc_keeps_a_summary_and_ctrl_d_says_drafts_stay() {
        let mut compose = reviewing(Verdict::Comment, None);
        compose.paste("LGTM");
        assert_eq!(compose.on_key(key(KeyCode::Esc)), Next::Hide);
        compose.open = true;
        assert_eq!(compose.on_key(ctrl_d()), Next::Stay);
        assert!(
            compose
                .notice
                .clone()
                .unwrap()
                .text
                .contains("your drafts stay")
        );
        assert_eq!(compose.on_key(ctrl_d()), Next::Discard);
    }
}
