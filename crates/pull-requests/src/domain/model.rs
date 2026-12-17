use jiff::Timestamp;
use revu_kernel::{PullRequestRef, WebUrl};

/// Which slice of open pull requests the inbox shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InboxFilter {
    /// My review was requested, directly or through a team.
    ReviewRequested,
    /// I'm assigned, mentioned or have commented, and I didn't open it
    /// (GitHub's `involves`). Can overlap with [`Self::ReviewRequested`]
    /// when I've also commented on a pull request that awaits my review.
    Involved,
    /// I opened it.
    Authored,
    /// It's in a repository I own or collaborate on: anyone's pull request,
    /// asked for or not. Of the repositories I collaborate on, only the
    /// most recently pushed count.
    MyRepos,
}

impl InboxFilter {
    /// Every filter, in the order the inbox shows them.
    pub const ALL: [Self; 4] = [
        Self::ReviewRequested,
        Self::Involved,
        Self::Authored,
        Self::MyRepos,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ReviewRequested => "Review requested",
            Self::Involved => "Involved",
            Self::Authored => "Mine",
            Self::MyRepos => "My repos",
        }
    }
}

/// Where a pull request stands with respect to required reviews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewDecision {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

/// The combined result of the checks and commit statuses on a pull
/// request's latest commit, as GitHub's status rollup reports it.
///
/// For display only. The rollup covers every check and status on the commit,
/// not just the repository's required ones, and on a pull request from a fork
/// it can include checks the author controls (e.g. the fork's own workflows).
/// So `Passed` doesn't mean the pull request is safe or ready to merge. Anything
/// that sorts, filters or decides on CI must use required checks (`isRequired`)
/// or `mergeStateStatus` instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiStatus {
    Passed,
    Failed,
    /// Still running, or expected but not reported yet.
    Running,
}

/// What one inbox filter found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InboxPage {
    pub pull_requests: Vec<PullRequestSummary>,
    /// How many pull requests matched the filter. Larger than
    /// `pull_requests.len()` when the list was cut short or some results
    /// couldn't be shown.
    pub total_matches: usize,
    /// Why some results may be missing (e.g. an organization that requires
    /// SSO authorization for the token).
    pub warnings: Vec<String>,
}

impl InboxPage {
    /// Whether every match is in `pull_requests`.
    pub fn is_complete(&self) -> bool {
        self.total_matches <= self.pull_requests.len()
    }
}

/// One row of the inbox.
#[derive(Debug, Clone, PartialEq)]
pub struct PullRequestSummary {
    pub id: PullRequestRef,
    pub title: String,
    pub author: String,
    pub url: WebUrl,
    pub is_draft: bool,
    pub updated_at: Timestamp,
    pub additions: u32,
    pub deletions: u32,
    /// `None` when the repository doesn't require reviews.
    pub review_decision: Option<ReviewDecision>,
    /// `None` when the latest commit has no checks or statuses. Every check,
    /// not just required ones: see [`CiStatus`].
    pub ci: Option<CiStatus>,
}
