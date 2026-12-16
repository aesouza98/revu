//! Use cases this feature offers (driving side).

use async_trait::async_trait;

use crate::domain::{InboxFilter, InboxPage, PullRequestError};

/// List the open pull requests that need my attention.
#[async_trait]
pub trait BrowsePullRequests: Send + Sync {
    async fn inbox(&self, filter: InboxFilter) -> Result<InboxPage, PullRequestError>;
}
