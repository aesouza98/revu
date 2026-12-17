//! What this feature needs from the outside world (driven side).

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{
    ChangedFile, Comment, Favourites, Gap, InboxFilter, InboxPage, PullRequestDetails,
    PullRequestError, Review, ReviewComment,
};

/// Searches a code host for open pull requests matching a filter.
#[async_trait]
pub trait PullRequestFinder: Send + Sync {
    /// Every filter but [`InboxFilter::Favourites`], which needs the list.
    async fn find(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError>;
    /// Open pull requests in `favourites`. A favourite the host doesn't
    /// know (a typo, or no access) gets a warning rather than going unseen.
    async fn find_favourites(&self, favourites: &Favourites)
    -> Result<InboxPage, PullRequestError>;
}

/// A list as loaded: possibly cut at its limit, possibly with items skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded<T> {
    pub items: Vec<T>,
    /// What the host has that `items` doesn't.
    pub gap: Gap,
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
