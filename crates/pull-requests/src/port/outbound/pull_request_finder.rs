use async_trait::async_trait;

use crate::domain::{Favourites, InboxFilter, InboxPage, PullRequestError};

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
