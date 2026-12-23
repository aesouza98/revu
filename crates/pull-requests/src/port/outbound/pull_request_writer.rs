use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::{ChangeError, ChangeOptions, Close, DraftChange, Merge, PullRequestError};

/// Changes a pull request on a code host. Each write is sent once.
#[async_trait]
pub trait PullRequestWriter: Send + Sync {
    async fn change_options(&self, id: &PullRequestRef) -> Result<ChangeOptions, PullRequestError>;
    async fn set_draft(&self, change: &DraftChange) -> Result<(), ChangeError>;
    async fn merge(&self, merge: &Merge) -> Result<(), ChangeError>;
    async fn close(&self, close: &Close) -> Result<(), ChangeError>;
}
