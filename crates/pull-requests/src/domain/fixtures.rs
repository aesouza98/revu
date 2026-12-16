//! Test data shared by the domain's unit tests.

use revu_kernel::{PullRequestRef, WebUrl};

use super::PullRequestSummary;

/// A pull request in `o/r`, updated on 2026-12-01 at `hour`:00 UTC.
pub fn summary(number: u64, hour: u32, is_draft: bool) -> PullRequestSummary {
    PullRequestSummary {
        id: PullRequestRef::new("o/r".parse().unwrap(), number).unwrap(),
        title: format!("PR {number}"),
        author: "someone".into(),
        url: WebUrl::parse(
            &format!("https://github.com/o/r/pull/{number}"),
            "github.com",
        )
        .unwrap(),
        is_draft,
        updated_at: format!("2026-12-01T{hour:02}:00:00Z").parse().unwrap(),
        additions: 0,
        deletions: 0,
        review_decision: None,
    }
}
