use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{ChangeError, ChangeOptions, Close, DraftChange, Merge, PullRequestError};

/// Change a pull request: merge it, close it, or change its draft state.
/// Each write is sent once, never retried.
#[async_trait]
pub trait ManagePullRequest: Send + Sync {
    /// What GitHub says now, before a change.
    async fn options(&self, id: &PullRequestRef) -> Result<ChangeOptions, PullRequestError>;
    async fn set_draft(&self, change: DraftChange) -> Result<(), ChangeError>;
    async fn merge(&self, merge: Merge) -> Result<(), ChangeError>;
    async fn close(&self, close: Close) -> Result<(), ChangeError>;
}
