//! How the inbox is ordered.

use std::collections::HashSet;

use super::PullRequestSummary;

/// Inbox policy:
/// - one entry per pull request (search providers can return duplicates);
/// - pull requests ready for review come before drafts;
/// - within each group, the most recently updated come first.
pub fn organize(mut prs: Vec<PullRequestSummary>) -> Vec<PullRequestSummary> {
    let mut seen = HashSet::new();
    prs.retain(|pr| seen.insert(pr.id.clone()));
    prs.sort_by(|a, b| {
        a.is_draft
            .cmp(&b.is_draft)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    prs
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use revu_kernel::PullRequestRef;

    use super::*;

    fn pr(number: u64, hour: u32, is_draft: bool) -> PullRequestSummary {
        PullRequestSummary {
            id: PullRequestRef::new("o/r".parse().unwrap(), number),
            title: format!("PR {number}"),
            author: "someone".into(),
            url: String::new(),
            is_draft,
            updated_at: Utc.with_ymd_and_hms(2026, 12, 1, hour, 0, 0).unwrap(),
            additions: 0,
            deletions: 0,
            review_decision: None,
            comment_count: 0,
        }
    }

    fn numbers(prs: &[PullRequestSummary]) -> Vec<u64> {
        prs.iter().map(|pr| pr.id.number).collect()
    }

    #[test]
    fn most_recently_updated_first() {
        let ordered = organize(vec![pr(1, 8, false), pr(2, 12, false), pr(3, 10, false)]);
        assert_eq!(numbers(&ordered), [2, 3, 1]);
    }

    #[test]
    fn drafts_after_ready_for_review() {
        let ordered = organize(vec![pr(1, 23, true), pr(2, 1, false), pr(3, 22, true)]);
        assert_eq!(numbers(&ordered), [2, 1, 3]);
    }

    #[test]
    fn duplicates_are_removed() {
        let ordered = organize(vec![pr(1, 8, false), pr(1, 8, false), pr(2, 9, false)]);
        assert_eq!(numbers(&ordered), [2, 1]);
    }
}
