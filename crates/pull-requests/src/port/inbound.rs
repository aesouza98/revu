//! Use cases this feature offers (driving side).

use async_trait::async_trait;

use crate::domain::{InboxFilter, PullRequestError, PullRequestSummary};

/// List the open pull requests that need my attention.
#[async_trait]
pub trait BrowsePullRequests: Send + Sync {
    async fn inbox(&self, filter: InboxFilter)
    -> Result<Vec<PullRequestSummary>, PullRequestError>;
}
