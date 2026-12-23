//! How the inbox is ordered.

use std::cmp::Ordering;
use std::collections::HashSet;

use jiff::{SignedDuration, Timestamp};
use revu_kernel::text::visible;

use super::{PullRequestSummary, RequiredCi, ReviewDecision};

/// A column the inbox can be sorted by, in the order the inbox shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortColumn {
    /// Repository, then number.
    PullRequest,
    /// As drawn: hidden characters and case are ignored.
    Title,
    /// As drawn: hidden characters and case are ignored.
    Author,
    /// Lines added plus lines deleted.
    Changes,
    /// Required checks only ([`RequiredCi`]): failed, running, passed, none
    /// required, then unknown.
    Ci,
    /// Changes requested, then pending, approved, and no review required.
    Review,
    /// Time since the last update: youngest first when ascending.
    Age,
}

impl SortColumn {
    /// Every column, in the order the inbox shows them.
    pub const ALL: [Self; 7] = [
        Self::PullRequest,
        Self::Title,
        Self::Author,
        Self::Changes,
        Self::Ci,
        Self::Review,
        Self::Age,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PullRequest => "Pull request",
            Self::Title => "Title",
            Self::Author => "Author",
            Self::Changes => "Changes",
            Self::Ci => "CI",
            Self::Review => "Review",
            Self::Age => "Age",
        }
    }

    fn compare(self, a: &PullRequestSummary, b: &PullRequestSummary) -> Ordering {
        match self {
            Self::PullRequest => a.id.cmp(&b.id),
            Self::Title => caseless(&a.title, &b.title),
            Self::Author => caseless(&a.author, &b.author),
            Self::Changes => changes(a).cmp(&changes(b)),
            Self::Ci => ci_rank(a.required_ci).cmp(&ci_rank(b.required_ci)),
            Self::Review => review_rank(a.review_decision).cmp(&review_rank(b.review_decision)),
            Self::Age => b.updated_at.cmp(&a.updated_at),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortDirection {
    Ascending,
    Descending,
}

impl SortDirection {
    pub fn reversed(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// How the inbox is sorted. The default, youngest first, puts the most
/// recently updated pull requests at the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InboxSort {
    pub column: SortColumn,
    pub direction: SortDirection,
}

impl Default for InboxSort {
    fn default() -> Self {
        Self {
            column: SortColumn::Age,
            direction: SortDirection::Ascending,
        }
    }
}

impl InboxSort {
    /// Sort by `column`: ascending when it's a new column, reversed when it
    /// is already the one sorted by.
    pub fn pick(self, column: SortColumn) -> Self {
        let direction = if column == self.column {
            self.direction.reversed()
        } else {
            SortDirection::Ascending
        };
        Self { column, direction }
    }
}

/// Inbox policy:
/// - one entry per pull request (search providers can return duplicates);
/// - ordered as [`sort`] does with the default [`InboxSort`].
pub fn organize(mut prs: Vec<PullRequestSummary>) -> Vec<PullRequestSummary> {
    let mut seen = HashSet::new();
    prs.retain(|pr| seen.insert(pr.id.clone()));
    sort(&mut prs, InboxSort::default());
    prs
}

/// Order pull requests by `order`:
/// - pull requests ready for review come before drafts, whatever the order;
/// - ties are broken youngest first, then by pull request, so the result
///   doesn't depend on the order they came in.
pub fn sort(prs: &mut [PullRequestSummary], order: InboxSort) {
    prs.sort_by(|a, b| {
        let by_column = order.column.compare(a, b);
        let by_column = match order.direction {
            SortDirection::Ascending => by_column,
            SortDirection::Descending => by_column.reverse(),
        };
        a.is_draft
            .cmp(&b.is_draft)
            .then(by_column)
            .then_with(|| SortColumn::Age.compare(a, b))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// How far back the recent filter reaches.
pub const RECENT: SignedDuration = SignedDuration::from_hours(14 * 24);

/// Whether `pr` was updated in the two weeks before `now`.
pub fn is_recent(pr: &PullRequestSummary, now: Timestamp) -> bool {
    now.duration_since(pr.updated_at) <= RECENT
}

/// Compare other people's text as it is drawn: without the characters
/// [`plain`](revu_kernel::text::plain) hides, and ignoring case.
fn caseless(a: &str, b: &str) -> Ordering {
    visible(a)
        .flat_map(char::to_lowercase)
        .cmp(visible(b).flat_map(char::to_lowercase))
}

fn changes(pr: &PullRequestSummary) -> u64 {
    u64::from(pr.additions) + u64::from(pr.deletions)
}

/// Failed first: what needs attention. Unknown last, after "none
/// required", so a pull request whose checks couldn't be read never sorts
/// with those that passed.
fn ci_rank(ci: Option<RequiredCi>) -> u8 {
    match ci {
        Some(RequiredCi::Failed) => 0,
        Some(RequiredCi::Running) => 1,
        Some(RequiredCi::Passed) => 2,
        Some(RequiredCi::NoneRequired) => 3,
        None => 4,
    }
}

fn review_rank(decision: Option<ReviewDecision>) -> u8 {
    match decision {
        Some(ReviewDecision::ChangesRequested) => 0,
        Some(ReviewDecision::ReviewRequired) => 1,
        Some(ReviewDecision::Approved) => 2,
        None => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::CiStatus;
    use crate::domain::fixtures::summary as pr;

    fn numbers(prs: &[PullRequestSummary]) -> Vec<u64> {
        prs.iter().map(|pr| pr.id.number()).collect()
    }

    /// The order by `column`, ascending then descending.
    fn sorted(mut prs: Vec<PullRequestSummary>, column: SortColumn) -> [Vec<u64>; 2] {
        [SortDirection::Ascending, SortDirection::Descending].map(|direction| {
            sort(&mut prs, InboxSort { column, direction });
            numbers(&prs)
        })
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

    #[test]
    fn picking_a_column_starts_ascending_and_picking_it_again_reverses() {
        let by_title = InboxSort::default().pick(SortColumn::Title);
        assert_eq!(by_title.column, SortColumn::Title);
        assert_eq!(by_title.direction, SortDirection::Ascending);
        assert_eq!(
            by_title.pick(SortColumn::Title).direction,
            SortDirection::Descending
        );
        assert_eq!(
            InboxSort::default().pick(SortColumn::Age).direction,
            SortDirection::Descending
        );
    }

    #[test]
    fn by_pull_request_compares_repository_then_number() {
        let mut other_repo = pr(1, 0, false);
        other_repo.id = revu_kernel::PullRequestRef::new("a/z".parse().unwrap(), 1).unwrap();
        let mut prs = vec![pr(10, 0, false), other_repo, pr(9, 0, false)];
        sort(&mut prs, InboxSort::default().pick(SortColumn::PullRequest));
        let ids: Vec<String> = prs.iter().map(|pr| pr.id.to_string()).collect();
        assert_eq!(ids, ["a/z#1", "o/r#9", "o/r#10"]);
    }

    #[test]
    fn by_title_ignores_case() {
        let titled = |number, title: &str| {
            let mut pr = pr(number, 0, false);
            pr.title = title.into();
            pr
        };
        let prs = vec![titled(1, "beta"), titled(2, "Gamma"), titled(3, "Alpha")];
        assert_eq!(sorted(prs, SortColumn::Title), [[3, 1, 2], [2, 1, 3]]);
    }

    #[test]
    fn by_title_ignores_hidden_characters() {
        let titled = |number, title: &str| {
            let mut pr = pr(number, 0, false);
            pr.title = title.into();
            pr
        };
        // Drawn as "Zed", "beta" and "Alpha".
        let prs = vec![
            titled(1, "\u{200B}Zed"),
            titled(2, "\u{E0061}beta"),
            titled(3, "\u{202E}Alpha"),
        ];
        assert_eq!(sorted(prs, SortColumn::Title), [[3, 2, 1], [1, 2, 3]]);
    }

    #[test]
    fn by_author_ignores_case_and_hidden_characters() {
        let by = |number, author: &str| {
            let mut pr = pr(number, 0, false);
            pr.author = author.into();
            pr
        };
        let prs = vec![by(1, "zoe"), by(2, "\u{2060}Ana"), by(3, "bob")];
        assert_eq!(sorted(prs, SortColumn::Author), [[2, 3, 1], [1, 3, 2]]);
    }

    #[test]
    fn by_changes_adds_additions_and_deletions() {
        let sized = |number, additions, deletions| {
            let mut pr = pr(number, 0, false);
            pr.additions = additions;
            pr.deletions = deletions;
            pr
        };
        let prs = vec![sized(1, 5, 5), sized(2, 0, 30), sized(3, 2, 0)];
        assert_eq!(sorted(prs, SortColumn::Changes), [[3, 1, 2], [2, 1, 3]]);
    }

    #[test]
    fn by_review_puts_changes_requested_first() {
        let reviewed = |number, decision| {
            let mut pr = pr(number, 0, false);
            pr.review_decision = decision;
            pr
        };
        let prs = vec![
            reviewed(1, None),
            reviewed(2, Some(ReviewDecision::Approved)),
            reviewed(3, Some(ReviewDecision::ChangesRequested)),
            reviewed(4, Some(ReviewDecision::ReviewRequired)),
        ];
        assert_eq!(
            sorted(prs, SortColumn::Review),
            [[3, 4, 2, 1], [1, 2, 4, 3]]
        );
    }

    #[test]
    fn by_ci_uses_required_checks_failed_first_and_unknown_last() {
        let checked = |number, required, all| {
            let mut pr = pr(number, 0, false);
            pr.required_ci = required;
            pr.ci = all;
            pr
        };
        let prs = vec![
            checked(1, None, Some(CiStatus::Passed)),
            checked(2, Some(RequiredCi::Passed), None),
            checked(3, Some(RequiredCi::NoneRequired), Some(CiStatus::Passed)),
            checked(4, Some(RequiredCi::Failed), Some(CiStatus::Failed)),
            checked(5, Some(RequiredCi::Running), Some(CiStatus::Passed)),
        ];
        // Every check passed on 1, 3 and 5: that doesn't move them up.
        assert_eq!(
            sorted(prs, SortColumn::Ci),
            [[4, 5, 2, 3, 1], [1, 3, 2, 5, 4]]
        );
    }

    #[test]
    fn by_age_is_youngest_first_when_ascending() {
        let prs = vec![pr(1, 8, false), pr(2, 12, false), pr(3, 10, false)];
        assert_eq!(sorted(prs, SortColumn::Age), [[2, 3, 1], [1, 3, 2]]);
    }

    #[test]
    fn drafts_stay_last_in_either_direction() {
        let prs = vec![pr(1, 8, true), pr(2, 12, false), pr(3, 10, false)];
        assert_eq!(sorted(prs, SortColumn::Age), [[2, 3, 1], [3, 2, 1]]);
    }

    #[test]
    fn ties_are_youngest_first_then_by_pull_request() {
        // Same title; 2 and 3 were also updated at the same time.
        let prs = vec![pr(3, 9, false), pr(1, 8, false), pr(2, 9, false)];
        let mut prs = prs
            .into_iter()
            .map(|mut pr| {
                pr.title = "same".into();
                pr
            })
            .collect::<Vec<_>>();
        sort(&mut prs, InboxSort::default().pick(SortColumn::Title));
        assert_eq!(numbers(&prs), [2, 3, 1]);
    }

    fn updated_at(updated_at: Timestamp) -> PullRequestSummary {
        let mut pr = pr(1, 0, false);
        pr.updated_at = updated_at;
        pr
    }

    #[test]
    fn exactly_two_weeks_old_is_recent() {
        let now: Timestamp = "2026-12-23T12:00:00Z".parse().unwrap();
        assert!(is_recent(&updated_at(now - RECENT), now));
    }

    #[test]
    fn a_second_older_than_two_weeks_is_not_recent() {
        let now: Timestamp = "2026-12-23T12:00:00Z".parse().unwrap();
        let older = now - RECENT - SignedDuration::from_secs(1);
        assert!(!is_recent(&updated_at(older), now));
    }

    #[test]
    fn an_update_in_the_future_is_recent() {
        let now: Timestamp = "2026-12-23T12:00:00Z".parse().unwrap();
        assert!(is_recent(
            &updated_at(now + SignedDuration::from_hours(1)),
            now
        ));
    }
}
