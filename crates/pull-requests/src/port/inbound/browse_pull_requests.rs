use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{InboxFilter, InboxPage, PullRequestError, RequiredCiReport};

/// List the open pull requests that need my attention.
#[async_trait]
pub trait BrowsePullRequests: Send + Sync {
    /// The filters to offer, in order: [`InboxFilter::Favourites`] first
    /// when I have favourites, then [`InboxFilter::ALL`].
    fn filters(&self) -> Vec<InboxFilter>;
    async fn inbox(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError>;
    /// The required checks of pull requests from a list, which the CI
    /// column and its sort use. Asked once the list is shown, so it never
    /// holds the list back.
    async fn required_ci(&self, pull_requests: &[PullRequestRef]) -> RequiredCiReport;
}
