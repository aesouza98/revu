//! What this feature needs from the outside world (driven side).

use async_trait::async_trait;

use crate::domain::{InboxFilter, PullRequestError, PullRequestSummary};

/// Searches a code host for open pull requests matching a filter.
#[async_trait]
pub trait PullRequestFinder: Send + Sync {
    async fn find(&self, filter: InboxFilter) -> Result<Vec<PullRequestSummary>, PullRequestError>;
}
