use crossterm::event::KeyEvent;
use revu_kernel::{PullRequestRef, WebUrl};
use revu_pull_requests::domain::{InboxFilter, InboxPage, PullRequest};
use revu_review::domain::{CommentText, PostError};

/// Something that happened: input, time passing, or the result of an effect.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    /// Text pasted into the terminal (bracketed paste): text, never keys.
    Paste(String),
    Tick,
    InboxLoaded {
        filter: InboxFilter,
        result: Result<InboxPage, String>,
    },
    PullRequestLoaded {
        id: PullRequestRef,
        result: Result<Box<PullRequest>, String>,
    },
    CommentPosted {
        id: PullRequestRef,
        result: Result<(), PostError>,
    },
    EffectFailed(String),
}

/// Something `update` wants done. Performed by the effect runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    LoadInbox(InboxFilter),
    LoadPullRequest(PullRequestRef),
    OpenUrl(WebUrl),
    /// Post a comment on the pull request's conversation, once.
    PostComment {
        id: PullRequestRef,
        body: CommentText,
    },
}
