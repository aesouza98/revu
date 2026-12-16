//! Use cases this feature offers (driving side).

use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{InboxFilter, InboxPage, PullRequest, PullRequestError};

/// List the open pull requests that need my attention.
#[async_trait]
pub trait BrowsePullRequests: Send + Sync {
    async fn inbox(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError>;
}

/// Load one pull request with its files and discussion.
#[async_trait]
pub trait InspectPullRequest: Send + Sync {
    async fn open(&self, id: &PullRequestRef) -> Result<PullRequest, PullRequestError>;
}
