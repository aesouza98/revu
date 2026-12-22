use async_trait::async_trait;
use revu_kernel::PullRequestRef;

use crate::domain::RequiredCiReport;

/// Reads which checks a code host requires on pull requests, and how they
/// went. Asked after a list is shown, as it takes one more round trip.
#[async_trait]
pub trait RequiredChecksReader: Send + Sync {
    /// The required checks of `pull_requests`. Never fails as a whole: what
    /// can't be read is left out of the report, with a warning.
    async fn required_ci(&self, pull_requests: &[PullRequestRef]) -> RequiredCiReport;
}
