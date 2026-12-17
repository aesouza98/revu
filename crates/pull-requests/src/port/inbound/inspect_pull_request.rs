use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{PullRequest, PullRequestError};

/// Load one pull request with its files and discussion.
#[async_trait]
pub trait InspectPullRequest: Send + Sync {
    async fn open(&self, id: &PullRequestRef) -> Result<PullRequest, PullRequestError>;
}
