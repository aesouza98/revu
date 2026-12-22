use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{CommentText, PostError, ReviewSubmission, Seen};

/// Posting to a pull request: a review, or a comment on its conversation.
/// Each call posts at most once and never retries on its own; see
/// [`PostError`] for what a failure leaves behind.
///
/// `recheck`: sending again after a look found nothing
/// ([`crate::domain::Arrival::NotFound`]). The first attempt may have
/// arrived since, so it looks again first; if it's there now, nothing is
/// sent and the answer says it was found.
#[async_trait]
pub trait ReviewCommands: Send + Sync {
    /// Submit a review: its verdict, body and inline comments, all or
    /// nothing.
    async fn submit(
        &self,
        review: ReviewSubmission,
        recheck: Option<Seen>,
    ) -> Result<(), PostError>;

    /// Post a comment on the pull request's conversation.
    async fn comment(
        &self,
        pull_request: PullRequestRef,
        body: CommentText,
        recheck: Option<Seen>,
    ) -> Result<(), PostError>;

    /// Reply in the inline thread whose first comment is `thread`. Posted
    /// at once, like a comment on the conversation.
    async fn reply(
        &self,
        pull_request: PullRequestRef,
        thread: u64,
        body: CommentText,
        recheck: Option<Seen>,
    ) -> Result<(), PostError>;
}
