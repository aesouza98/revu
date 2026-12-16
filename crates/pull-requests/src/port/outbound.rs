//! What this feature needs from the outside world (driven side).

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{
    ChangedFile, Comment, InboxFilter, InboxPage, PullRequestDetails, PullRequestError, Review,
    ReviewComment,
};

/// Searches a code host for open pull requests matching a filter.
#[async_trait]
pub trait PullRequestFinder: Send + Sync {
    async fn find(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError>;
}

/// Part of a list, when the host has more than was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded<T> {
    pub items: Vec<T>,
    /// `false` when the host has more than `items`.
    pub complete: bool,
}

/// Reads one pull request from a code host. Each list is loaded up to a
/// limit, so a huge discussion can't make the screen wait without end.
#[async_trait]
pub trait PullRequestReader: Send + Sync {
    async fn details(&self, id: &PullRequestRef) -> Result<PullRequestDetails, PullRequestError>;
    async fn files(&self, id: &PullRequestRef) -> Result<Loaded<ChangedFile>, PullRequestError>;
    async fn reviews(&self, id: &PullRequestRef) -> Result<Loaded<Review>, PullRequestError>;
    /// Comments on the conversation tab.
    async fn conversation(&self, id: &PullRequestRef) -> Result<Loaded<Comment>, PullRequestError>;
    /// Inline comments on the diff.
    async fn review_comments(
        &self,
        id: &PullRequestRef,
    ) -> Result<Loaded<ReviewComment>, PullRequestError>;
}
