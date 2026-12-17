use async_trait::async_trait;

use crate::domain::{InboxFilter, InboxPage, PullRequestError};

/// List the open pull requests that need my attention.
#[async_trait]
pub trait BrowsePullRequests: Send + Sync {
    /// The filters to offer, in order: [`InboxFilter::Favourites`] first
    /// when I have favourites, then [`InboxFilter::ALL`].
    fn filters(&self) -> Vec<InboxFilter>;
    async fn inbox(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError>;
}
