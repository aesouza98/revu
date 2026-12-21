//! What the code host shows as posted by you, and how to tell whether an
//! attempt that got no clear answer arrived.
//!
//! GitHub's review and comment endpoints take no idempotency key, so the
//! only way to know is to look: note the ids of yours before sending, and
//! after no clear answer, look for a new one that is the same as what was
//! sent. Ids, not times: the local clock and GitHub's can differ.

use std::collections::HashSet;
use std::fmt;

use revu_kernel::CommitSha;

use super::submission::{ReviewSubmission, Verdict};
use super::text::CommentText;

/// One of your reviews on a pull request, as the host lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedReview {
    pub id: u64,
    pub commit: Option<CommitSha>,
    /// `None` for states revu never sends (pending, dismissed).
    pub verdict: Option<Verdict>,
    /// Empty when the review has no summary.
    pub body: String,
}

/// One of your comments on a pull request's conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedComment {
    pub id: u64,
    pub body: String,
}

/// The ids of yours that were there before the first attempt: what a later
/// look compares against. Opaque: it is only handed back. The default, an
/// empty list, errs on the safe side: everything of yours counts as new,
/// so a look finds rather than misses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen(pub(crate) Vec<u64>);

/// What looking found, after no clear answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrival {
    /// It's there: a new one of yours, the same as what was sent.
    Found,
    /// Not there yet. It may still arrive (GitHub can finish after the
    /// client gave up), so sending again first looks once more against
    /// what was there before the first attempt.
    NotFound(Seen),
    /// Couldn't look, and why: it may have arrived.
    Unchecked(String),
}

impl fmt::Display for Arrival {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Found => f.write_str("but it is on the pull request"),
            Self::NotFound(_) => f.write_str("and it isn't on the pull request yet"),
            Self::Unchecked(why) => write!(
                f,
                "and the pull request couldn't be checked ({why}): it may have arrived"
            ),
        }
    }
}

impl ReviewSubmission {
    /// Whether `posted`, which has `comments` inline comments, is this
    /// review: the same commit, verdict and summary (empty for none), and as
    /// many inline comments.
    pub fn is_posted_as(&self, posted: &PostedReview, comments: usize) -> bool {
        posted.commit.as_ref() == Some(self.commit())
            && posted.verdict == Some(self.verdict())
            && posted.body == self.body().map_or("", CommentText::as_str)
            && comments == self.comments().len()
    }
}

impl CommentText {
    /// Whether `posted` is this comment: the same text.
    pub fn is_posted_as(&self, posted: &PostedComment) -> bool {
        posted.body == self.as_str()
    }
}

/// The ids in `after` that weren't in `before`: what was posted since.
pub fn new_ids(before: &[u64], after: impl IntoIterator<Item = u64>) -> Vec<u64> {
    let before: HashSet<u64> = before.iter().copied().collect();
    after
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use revu_kernel::{DiffSide, LineAnchor, PullRequestRef};

    use super::*;
    use crate::domain::ReviewDraft;

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    fn review(verdict: Verdict, body: Option<&str>, comments: u32) -> ReviewSubmission {
        let pr = PullRequestRef::new("acme/api".parse().unwrap(), 7).unwrap();
        let mut draft = ReviewDraft::new(pr, CommitSha::new(HEAD).unwrap()).unwrap();
        for line in 1..=comments {
            let anchor = LineAnchor {
                path: "src/a.rs".into(),
                line,
                side: DiffSide::Right,
            };
            draft.add(anchor, CommentText::parse("nit").unwrap());
        }
        draft
            .prepare(verdict, body.map(|b| CommentText::parse(b).unwrap()))
            .unwrap()
    }

    fn posted(verdict: Verdict, body: &str) -> PostedReview {
        PostedReview {
            id: 9,
            commit: Some(CommitSha::new(HEAD).unwrap()),
            verdict: Some(verdict),
            body: body.into(),
        }
    }

    #[test]
    fn a_review_is_recognised_by_commit_verdict_summary_and_comment_count() {
        let sent = review(Verdict::Comment, Some("LGTM"), 2);
        assert!(sent.is_posted_as(&posted(Verdict::Comment, "LGTM"), 2));
        assert!(!sent.is_posted_as(&posted(Verdict::Comment, "LGTM"), 1));
        assert!(!sent.is_posted_as(&posted(Verdict::Approve, "LGTM"), 2));
        assert!(!sent.is_posted_as(&posted(Verdict::Comment, "LGTM!"), 2));
        let mut other_commit = posted(Verdict::Comment, "LGTM");
        other_commit.commit =
            Some(CommitSha::new("fedcba9876543210fedcba9876543210fedcba98").unwrap());
        assert!(!sent.is_posted_as(&other_commit, 2));
        let mut dismissed = posted(Verdict::Comment, "LGTM");
        dismissed.verdict = None;
        assert!(!sent.is_posted_as(&dismissed, 2));
    }

    #[test]
    fn a_bare_approval_has_an_empty_summary() {
        let sent = review(Verdict::Approve, None, 0);
        assert!(sent.is_posted_as(&posted(Verdict::Approve, ""), 0));
        assert!(!sent.is_posted_as(&posted(Verdict::Approve, "LGTM"), 0));
    }

    #[test]
    fn a_comment_is_recognised_by_its_text() {
        let text = CommentText::parse("Thanks!\nMerging.").unwrap();
        let posted = |body: &str| PostedComment {
            id: 1,
            body: body.into(),
        };
        assert!(text.is_posted_as(&posted("Thanks!\nMerging.")));
        assert!(!text.is_posted_as(&posted("Thanks!")));
    }

    #[test]
    fn new_ids_are_the_ones_not_seen_before() {
        assert_eq!(new_ids(&[1, 2], [1, 2, 5, 7]), [5, 7]);
        assert_eq!(new_ids(&[], [3]), [3]);
        assert!(new_ids(&[1, 2], [2, 1]).is_empty());
    }
}
