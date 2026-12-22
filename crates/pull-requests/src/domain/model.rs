use jiff::Timestamp;
use revu_kernel::{OrgName, PullRequestRef, RepoName, WebUrl};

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
    /// most recently pushed count; repositories I reach through an
    /// organization's teams don't (add the organization to my favourites).
    MyRepos,
    /// It's in one of my [`Favourites`]. Only offered when I have some.
    Favourites,
}

impl InboxFilter {
    /// The filters everyone has, in the order the inbox shows them; see
    /// [`Self::Favourites`] for the one that depends on my config.
    pub const ALL: [Self; 4] = [
        Self::ReviewRequested,
        Self::Involved,
        Self::Authored,
        Self::MyRepos,
    ];

    /// The filters to offer, in order: [`Self::Favourites`] first when I
    /// have favourites, then [`Self::ALL`].
    pub fn offered(favourites: &Favourites) -> Vec<Self> {
        let first = (!favourites.is_empty()).then_some(Self::Favourites);
        first.into_iter().chain(Self::ALL).collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ReviewRequested => "Review requested",
            Self::Involved => "Involved",
            Self::Authored => "Mine",
            Self::MyRepos => "My repos",
            Self::Favourites => "Favourites",
        }
    }
}

/// Repositories and organizations I keep an eye on, from my config: the
/// *Favourites* inbox filter shows their open pull requests. An
/// "organization" can be a user account too: all its repositories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Favourites {
    repos: Vec<RepoName>,
    orgs: Vec<OrgName>,
}

/// Why a list of favourites was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FavouritesError {
    #[error(
        "too many favourites: {count}, at most {max} (repositories and organizations together)"
    )]
    TooMany { count: usize, max: usize },
}

impl Favourites {
    /// Most favourites, repositories and organizations together. They're
    /// all checked and searched on each load; 100 keep both quick.
    pub const MAX: usize = 100;

    /// Each favourite once, in the order given.
    pub fn new(repos: Vec<RepoName>, orgs: Vec<OrgName>) -> Result<Self, FavouritesError> {
        let repos = once_each(repos);
        let orgs = once_each(orgs);
        let count = repos.len() + orgs.len();
        if count > Self::MAX {
            return Err(FavouritesError::TooMany {
                count,
                max: Self::MAX,
            });
        }
        Ok(Self { repos, orgs })
    }

    pub fn repos(&self) -> &[RepoName] {
        &self.repos
    }

    pub fn orgs(&self) -> &[OrgName] {
        &self.orgs
    }

    pub fn is_empty(&self) -> bool {
        self.repos.is_empty() && self.orgs.is_empty()
    }
}

/// `items` without repeats, first occurrence kept. GitHub names are
/// case-insensitive, so `Acme/API` repeats `acme/api`.
fn once_each<T: ToString>(items: Vec<T>) -> Vec<T> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|item| seen.insert(item.to_string().to_ascii_lowercase()))
        .collect()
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
/// that sorts, filters or decides on CI must use [`RequiredCi`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiStatus {
    Passed,
    Failed,
    /// Still running, or expected but not reported yet.
    Running,
}

/// CI as the base branch's required checks see it: the value to sort, filter
/// or decide on, unlike [`CiStatus`]. A check the pull request's author
/// controls doesn't count unless the repository requires it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredCi {
    /// A required check failed.
    Failed,
    /// A required check is still running, or hasn't reported yet.
    Running,
    /// Every required check reported and passed.
    Passed,
    /// The base branch requires no checks.
    NoneRequired,
}

/// What one pull request's checks say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CiReading {
    /// The required checks; `None` when that can't be told: unknown, never
    /// taken as passed.
    pub required: Option<RequiredCi>,
    /// Every check, for display only: see [`CiStatus`].
    pub all: Option<CiStatus>,
}

/// The checks of some pull requests, read after their list: the required
/// ones, and all of them for display.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequiredCiReport {
    /// One entry per pull request whose checks could be read; any other
    /// stays unknown.
    pub results: Vec<(PullRequestRef, CiReading)>,
    /// Why some couldn't be read.
    pub warnings: Vec<String>,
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
    /// `None` when it couldn't be read: unknown, never taken as passed.
    pub required_ci: Option<RequiredCi>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> RepoName {
        name.parse().unwrap()
    }

    fn org(name: &str) -> OrgName {
        name.parse().unwrap()
    }

    #[test]
    fn favourites_keep_each_name_once_in_order() {
        let favourites = Favourites::new(
            vec![repo("acme/api"), repo("acme/web"), repo("Acme/API")],
            vec![org("acme"), org("ACME")],
        )
        .unwrap();
        assert_eq!(favourites.repos(), [repo("acme/api"), repo("acme/web")]);
        assert_eq!(favourites.orgs(), [org("acme")]);
        assert!(!favourites.is_empty());
        assert!(Favourites::default().is_empty());
    }

    #[test]
    fn favourites_are_capped() {
        let repos = |n: usize| (0..n).map(|i| repo(&format!("o/r{i}"))).collect();
        assert!(Favourites::new(repos(99), vec![org("acme")]).is_ok());
        assert_eq!(
            Favourites::new(repos(100), vec![org("acme")]),
            Err(FavouritesError::TooMany {
                count: 101,
                max: 100
            })
        );
        // Repeats don't count.
        let mut twice: Vec<RepoName> = repos(100);
        twice.push(repo("o/r0"));
        assert!(Favourites::new(twice, vec![]).is_ok());
    }
}
