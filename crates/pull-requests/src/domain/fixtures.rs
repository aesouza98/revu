//! Test data shared by the domain's unit tests.

use revu_kernel::{PullRequestRef, WebUrl};

use super::PullRequestSummary;

/// A pull request in `o/r`, updated on 2026-12-01 at `hour`:00 UTC.
pub fn summary(number: u64, hour: u32, is_draft: bool) -> PullRequestSummary {
    let id = PullRequestRef::new("o/r".parse().unwrap(), number).unwrap();
    let url = WebUrl::pull_request("github.com", &id).unwrap();
    PullRequestSummary {
        id,
        url,
        title: format!("PR {number}"),
        author: "someone".into(),
        is_draft,
        updated_at: format!("2026-12-01T{hour:02}:00:00Z").parse().unwrap(),
        additions: 0,
        deletions: 0,
        review_decision: None,
        ci: None,
        required_ci: None,
    }
}
