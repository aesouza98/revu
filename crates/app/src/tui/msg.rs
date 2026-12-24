use crossterm::event::KeyEvent;
use revu_kernel::{LineAnchor, PullRequestRef, WebUrl};
use revu_pull_requests::domain::{
    InboxFilter, InboxPage, InboxSort, PullRequest, RequiredCiReport,
};
use revu_review::domain::{CommentText, PostError, ReviewSubmission, Seen, Verdict};

use super::agent::{Agent, Skill};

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
    /// The required checks of a tab's pull requests, read after the list.
    RequiredCiLoaded {
        filter: InboxFilter,
        report: RequiredCiReport,
    },
    PullRequestLoaded {
        id: PullRequestRef,
        result: Result<Box<PullRequest>, String>,
    },
    CommentPosted {
        id: PullRequestRef,
        result: Result<(), PostError>,
    },
    ReplyPosted {
        id: PullRequestRef,
        result: Result<(), PostError>,
    },
    ReviewSubmitted {
        id: PullRequestRef,
        verdict: Verdict,
        /// The inline comments it carried.
        comments: Vec<(LineAnchor, CommentText)>,
        result: Result<(), PostError>,
    },
    /// The PR list's sort was saved as the default: the file written, or
    /// why it wasn't.
    SortSaved(Result<String, String>),
    /// Text was put on the clipboard: the text, or why it wasn't.
    Copied(Result<String, String>),
    EffectFailed(String),
}

/// Something `update` wants done. Performed by the effect runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    LoadInbox(InboxFilter),
    /// Read the required checks of a tab's pull requests, once it's shown.
    LoadRequiredCi {
        filter: InboxFilter,
        pull_requests: Vec<PullRequestRef>,
    },
    LoadPullRequest(PullRequestRef),
    OpenUrl(WebUrl),
    /// Save the PR list's sort as the default, in the config file.
    SaveSort(InboxSort),
    /// Put text on the system clipboard.
    Copy(String),
    /// Post a comment on the pull request's conversation, once.
    PostComment {
        id: PullRequestRef,
        body: CommentText,
        /// After a look found nothing: look again before posting.
        recheck: Option<Seen>,
    },
    /// Post a reply in an inline thread, once.
    PostReply {
        id: PullRequestRef,
        /// The thread's first comment.
        thread: u64,
        body: CommentText,
        /// After a look found nothing: look again before posting.
        recheck: Option<Seen>,
    },
    /// Send a review, once.
    SubmitReview {
        review: ReviewSubmission,
        /// After a look found nothing: look again before sending.
        recheck: Option<Seen>,
    },
    /// Hand the terminal to a coding agent that runs a skill on the pull request.
    RunAgent {
        agent: Agent,
        skill: Skill,
        id: PullRequestRef,
    },
}
