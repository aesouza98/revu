//! One pull request, everything the PR screen shows.

use jiff::Timestamp;
use revu_kernel::{CommitSha, PullRequestRef, WebUrl};

use super::discussion::{Association, Comment, Review, ReviewThread, ReviewerVerdict, verdicts};
use super::model::ReviewDecision;
use super::patch::{Patch, PatchError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullRequestState {
    Open,
    Closed,
    Merged,
}

/// What GitHub says about a pull request itself, without its lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestDetails {
    pub id: PullRequestRef,
    pub url: WebUrl,
    pub title: String,
    /// The description; empty when there is none.
    pub body: String,
    pub author: String,
    pub author_association: Association,
    pub state: PullRequestState,
    pub is_draft: bool,
    /// The branch it merges into.
    pub base_branch: String,
    /// The branch it comes from. Named by the PR's author (it can be called
    /// `--output=x`): never pass it to git; use [`Self::head_sha`].
    pub head_branch: String,
    /// The commit reviews and inline comments are written against.
    pub head_sha: CommitSha,
    /// GitHub's overall review status, which counts only approvals from
    /// people with write access. `None` when unknown or not required.
    pub review_decision: Option<ReviewDecision>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Which lists stopped at their page limit: GitHub has more than revu
/// loaded, and the screen says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Incomplete {
    pub files: bool,
    /// Reviews come oldest first, so a cut list misses the newest ones and
    /// the verdicts may be out of date. `review_decision` is still right.
    pub reviews: bool,
    pub conversation: bool,
    pub inline_comments: bool,
}

impl Incomplete {
    pub fn any(self) -> bool {
        self.files || self.reviews || self.conversation || self.inline_comments
    }
}

/// A pull request with its files and discussion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub details: PullRequestDetails,
    pub files: Vec<ChangedFile>,
    pub reviews: Vec<Review>,
    pub conversation: Vec<Comment>,
    pub threads: Vec<ReviewThread>,
    pub incomplete: Incomplete,
}

impl PullRequest {
    /// Each reviewer's current verdict, newest first. Includes reviews that
    /// don't count; see [`ReviewerVerdict::association`] and
    /// [`PullRequestDetails::review_decision`].
    pub fn verdicts(&self) -> Vec<ReviewerVerdict> {
        verdicts(&self.reviews, &self.details.author)
    }

    pub fn additions(&self) -> u64 {
        self.files.iter().map(|f| u64::from(f.additions)).sum()
    }

    pub fn deletions(&self) -> u64 {
        self.files.iter().map(|f| u64::from(f.deletions)).sum()
    }

    /// Threads on one file's lines, in line order.
    pub fn threads_on<'a>(&'a self, path: &'a str) -> impl Iterator<Item = &'a ReviewThread> {
        self.threads
            .iter()
            .filter(move |t| t.anchor.as_ref().is_some_and(|a| a.path == path))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Removed,
    Renamed,
    Copied,
    /// Only the mode or type changed.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Chosen by the PR's author, like `previous_path`: never use it as a
    /// git argument or a filesystem path without checking it first
    /// (ARCHITECTURE §7.1).
    pub path: String,
    /// The old path of a renamed or copied file.
    pub previous_path: Option<String>,
    pub status: FileStatus,
    pub additions: u32,
    pub deletions: u32,
    pub diff: FileDiff,
}

/// A file's diff, or why there is none to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDiff {
    Parsed(Patch),
    /// GitHub sent no diff: a binary file, or one too large for the API.
    Unavailable,
    /// GitHub sent a diff we can't show: malformed, or over the line limit.
    Unreadable(PatchError),
}

impl FileDiff {
    /// Parse GitHub's `patch` field. A file's diff that can't be read is
    /// kept as such, so one bad file doesn't hide the rest of the PR.
    pub fn from_patch(patch: Option<&str>) -> Self {
        match patch.map(Patch::parse) {
            None => Self::Unavailable,
            Some(Ok(patch)) => Self::Parsed(patch),
            Some(Err(error)) => Self::Unreadable(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use revu_kernel::{DiffSide, LineAnchor};

    use super::*;
    use crate::domain::discussion::{ReviewComment, ReviewState, Verdict};
    use crate::domain::patch::Problem;

    fn file(path: &str, additions: u32, deletions: u32) -> ChangedFile {
        ChangedFile {
            path: path.into(),
            previous_path: None,
            status: FileStatus::Modified,
            additions,
            deletions,
            diff: FileDiff::Unavailable,
        }
    }

    fn pull_request() -> PullRequest {
        let id = PullRequestRef::new("o/r".parse().unwrap(), 7).unwrap();
        let at: Timestamp = "2026-12-01T10:00:00Z".parse().unwrap();
        let comment = |id: u64, path: &str| ReviewComment {
            id,
            in_reply_to: None,
            author: "ana".into(),
            association: Association::Member,
            body: "hm".into(),
            created_at: at,
            anchor: Some(LineAnchor {
                path: path.into(),
                line: 3,
                side: DiffSide::Right,
            }),
        };
        PullRequest {
            details: PullRequestDetails {
                url: WebUrl::pull_request("github.com", &id).unwrap(),
                id,
                title: "Add limits".into(),
                body: String::new(),
                author: "octocat".into(),
                author_association: Association::Owner,
                state: PullRequestState::Open,
                is_draft: false,
                base_branch: "main".into(),
                head_branch: "limits".into(),
                head_sha: CommitSha::new("abc1234").unwrap(),
                review_decision: Some(ReviewDecision::Approved),
                created_at: at,
                updated_at: at,
            },
            files: vec![file("a.rs", 10, 2), file("b.rs", u32::MAX, 1)],
            reviews: vec![
                Review {
                    author: "octocat".into(),
                    association: Association::Owner,
                    state: ReviewState::Commented,
                    body: String::new(),
                    submitted_at: Some(at),
                    commit: None,
                },
                Review {
                    author: "ana".into(),
                    association: Association::Member,
                    state: ReviewState::Approved,
                    body: String::new(),
                    submitted_at: Some(at),
                    commit: None,
                },
            ],
            conversation: Vec::new(),
            threads: ReviewThread::group(vec![comment(1, "a.rs"), comment(2, "b.rs")]),
            incomplete: Incomplete::default(),
        }
    }

    #[test]
    fn totals_add_up_without_overflowing() {
        let pr = pull_request();
        assert_eq!(pr.additions(), u64::from(u32::MAX) + 10);
        assert_eq!(pr.deletions(), 3);
    }

    #[test]
    fn verdicts_leave_out_the_author() {
        let verdicts = pull_request().verdicts();
        assert_eq!(verdicts.len(), 1);
        assert_eq!(
            (verdicts[0].reviewer.as_str(), verdicts[0].verdict),
            ("ana", Verdict::Approved)
        );
    }

    #[test]
    fn threads_on_a_file() {
        let pr = pull_request();
        let on_b: Vec<_> = pr.threads_on("b.rs").map(|t| t.comments[0].id).collect();
        assert_eq!(on_b, [2]);
        assert_eq!(pr.threads_on("c.rs").count(), 0);
    }

    #[test]
    fn file_diffs_from_github_patches() {
        assert_eq!(FileDiff::from_patch(None), FileDiff::Unavailable);
        assert!(matches!(
            FileDiff::from_patch(Some("@@ -1 +1 @@\n-a\n+b")),
            FileDiff::Parsed(p) if p.hunks.len() == 1
        ));
        assert!(matches!(
            FileDiff::from_patch(Some("garbage")),
            FileDiff::Unreadable(e) if e.problem == Problem::MissingHunkHeader
        ));
    }
}
