use crossterm::event::KeyEvent;
use revu_kernel::{PullRequestRef, WebUrl};
use revu_pull_requests::domain::{InboxFilter, InboxPage, PullRequest};

/// Something that happened: input, time passing, or the result of an effect.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Tick,
    InboxLoaded {
        filter: InboxFilter,
        result: Result<InboxPage, String>,
    },
    PullRequestLoaded {
        id: PullRequestRef,
        result: Result<Box<PullRequest>, String>,
    },
    EffectFailed(String),
}

/// Something `update` wants done. Performed by the effect runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    LoadInbox(InboxFilter),
    LoadPullRequest(PullRequestRef),
    OpenUrl(WebUrl),
}
