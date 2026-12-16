//! Shared kernel.
//!
//! The *only* code shared between feature modules. It holds small, stable value
//! objects that identify things (a repository, a pull request, a line in a diff).
//! Keep it tiny: anything with behaviour belongs to a feature's `domain`.

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KernelError {
    #[error("invalid repository name `{0}` (expected `owner/name`)")]
    InvalidRepoName(String),
    #[error("pull request numbers start at 1")]
    InvalidPullRequestNumber,
    #[error("invalid commit hash `{0}`")]
    InvalidCommitSha(String),
}

/// GitHub's limit for repository names; account names are shorter.
const MAX_NAME_LEN: usize = 100;

/// A safe owner or repository name. These values end up in REST paths, so
/// only GitHub's own alphabet is accepted: no `/`, `%`, `?`, `#`, spaces or
/// dot segments that could change which URL is requested.
fn is_valid_segment(s: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&s.len())
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `owner/name` of a hosted repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoName {
    owner: String,
    name: String,
}

impl RepoName {
    pub fn new(owner: impl Into<String>, name: impl Into<String>) -> Result<Self, KernelError> {
        let (owner, name) = (owner.into(), name.into());
        if is_valid_segment(&owner) && is_valid_segment(&name) {
            Ok(Self { owner, name })
        } else {
            Err(KernelError::InvalidRepoName(format!("{owner}/{name}")))
        }
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl FromStr for RepoName {
    type Err = KernelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (owner, name) = s
            .split_once('/')
            .ok_or_else(|| KernelError::InvalidRepoName(s.to_owned()))?;
        Self::new(owner, name)
    }
}

impl fmt::Display for RepoName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// Identity of a pull request: repository + number (never 0).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PullRequestRef {
    repo: RepoName,
    number: u64,
}

impl PullRequestRef {
    pub fn new(repo: RepoName, number: u64) -> Result<Self, KernelError> {
        if number == 0 {
            return Err(KernelError::InvalidPullRequestNumber);
        }
        Ok(Self { repo, number })
    }

    pub fn repo(&self) -> &RepoName {
        &self.repo
    }

    pub fn number(&self) -> u64 {
        self.number
    }
}

impl fmt::Display for PullRequestRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.repo, self.number)
    }
}

/// A git commit hash (hex; abbreviated or full SHA-1/SHA-256).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitSha(String);

impl CommitSha {
    pub fn new(sha: impl Into<String>) -> Result<Self, KernelError> {
        let sha = sha.into();
        if (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(sha))
        } else {
            Err(KernelError::InvalidCommitSha(sha))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn short(&self) -> &str {
        self.0.get(..7).unwrap_or(&self.0)
    }
}

impl fmt::Display for CommitSha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which side of a diff a line belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffSide {
    /// The base (old) version: removed lines.
    Left,
    /// The head (new) version: added and context lines.
    Right,
}

/// A position in a pull request's diff that a review comment can be attached to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LineAnchor {
    pub path: String,
    pub line: u32,
    pub side: DiffSide,
}

impl fmt::Display for LineAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.side {
            DiffSide::Right => write!(f, "{}:{}", self.path, self.line),
            DiffSide::Left => write!(f, "{}:{} (old)", self.path, self.line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_repo_names() {
        let repo: RepoName = "rust-lang/rust".parse().unwrap();
        assert_eq!(repo.owner(), "rust-lang");
        assert_eq!(repo.name(), "rust");
        assert_eq!(repo.to_string(), "rust-lang/rust");
    }

    #[test]
    fn accepts_githubs_alphabet() {
        for good in ["o/r", "my-org/my_repo.rs", "A1/.github", "x/..x", "o/r..."] {
            assert!(
                good.parse::<RepoName>().is_ok(),
                "{good:?} should be accepted"
            );
        }
    }

    #[test]
    fn rejects_names_that_could_change_the_url() {
        let long = format!("o/{}", "r".repeat(MAX_NAME_LEN + 1));
        for bad in [
            "",
            "rust",
            "/rust",
            "rust-lang/",
            "a/b/c",
            "a b/c",
            " o/r",
            "o/r\n",
            "./r",
            "../r",
            "o/..",
            "o/.",
            "o/r%2F..",
            "o/r?x=1",
            "o/r#1",
            "o\\x/r",
            "o/ré",
            long.as_str(),
        ] {
            assert!(
                bad.parse::<RepoName>().is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn pull_request_number_zero_is_rejected() {
        assert_eq!(
            PullRequestRef::new("o/r".parse().unwrap(), 0),
            Err(KernelError::InvalidPullRequestNumber)
        );
    }

    #[test]
    fn commit_shas_are_hex() {
        assert!(CommitSha::new("abc").is_err());
        assert!(CommitSha::new("../../etc").is_err());
        assert!(CommitSha::new("g123456").is_err());
    }

    #[test]
    fn formats_pull_request_refs_and_shas() {
        let pr = PullRequestRef::new("o/r".parse().unwrap(), 42).unwrap();
        assert_eq!(pr.to_string(), "o/r#42");
        assert_eq!((pr.repo().name(), pr.number()), ("r", 42));
        assert_eq!(
            CommitSha::new("0123456789abcdef").unwrap().short(),
            "0123456"
        );
    }
}
