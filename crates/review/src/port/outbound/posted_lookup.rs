use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{PostError, PostedComment, PostedReview};

/// What the code host shows as posted by the person revu acts for: read
/// before sending and after no clear answer, to tell whether an attempt
/// arrived. Read only.
#[async_trait]
pub trait PostedLookup: Send + Sync {
    /// Your reviews on the pull request. An error if the list can't be read
    /// whole: a missing review could be the one looked for.
    async fn my_reviews(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PostedReview>, PostError>;

    /// How many inline comments review `review` has.
    async fn review_comment_count(
        &self,
        pull_request: &PullRequestRef,
        review: u64,
    ) -> Result<usize, PostError>;

    /// Your comments on the pull request's conversation, whole, or an error.
    async fn my_comments(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PostedComment>, PostError>;

    /// Your replies in the inline thread whose first comment is `thread`,
    /// whole, or an error.
    async fn my_replies(
        &self,
        pull_request: &PullRequestRef,
        thread: u64,
    ) -> Result<Vec<PostedComment>, PostError>;
}
