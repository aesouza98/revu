use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{CommentText, PostError, ReviewSubmission};

/// Posting to a pull request: a review, or a comment on its conversation.
/// Each call posts at most once and never retries on its own; see
/// [`PostError`] for what a failure leaves behind.
#[async_trait]
pub trait ReviewCommands: Send + Sync {
    /// Submit a review: its verdict, body and inline comments, all or
    /// nothing.
    async fn submit(&self, review: ReviewSubmission) -> Result<(), PostError>;

    /// Post a comment on the pull request's conversation.
    async fn comment(
        &self,
        pull_request: PullRequestRef,
        body: CommentText,
    ) -> Result<(), PostError>;
}
