use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{CommentText, PostError, ReviewSubmission};

/// Where reviews and comments are posted: a code host. One request per
/// call, and no retries: after a failure only the caller can tell whether
/// trying again is safe ([`PostError::may_have_posted`]).
#[async_trait]
pub trait ReviewGateway: Send + Sync {
    /// Submit `review` in one request, so the host takes all of it or none.
    async fn submit(&self, review: &ReviewSubmission) -> Result<(), PostError>;

    /// Post `body` on the pull request's conversation.
    async fn comment(
        &self,
        pull_request: &PullRequestRef,
        body: &CommentText,
    ) -> Result<(), PostError>;

    /// Post `body` as a reply in the inline thread whose first comment is
    /// `thread`. It goes out at once: a review can't carry replies to
    /// existing threads.
    async fn reply(
        &self,
        pull_request: &PullRequestRef,
        thread: u64,
        body: &CommentText,
    ) -> Result<(), PostError>;
}
