//! The pull request as the agent sees it. The app maps its own pull
//! request into this (an anti-corruption layer), so this feature never
//! depends on another.

use revu_kernel::{CommitSha, PullRequestRef};

/// What the agent is told about a pull request. Every text field is
/// written by other people, as it came from GitHub: the prompt policy
/// cleans it, not the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewContext {
    pub id: PullRequestRef,
    pub title: String,
    pub author: String,
    pub base_branch: String,
    pub head_branch: String,
    pub head: CommitSha,
    pub description: String,
    pub files: Vec<ContextFile>,
}

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextFile {
    pub path: String,
    /// The path before a rename.
    pub previous_path: Option<String>,
    /// How it changed, in words: "modified", "added", "renamed"…
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// The unified diff, without the `diff --git` header; `None` when
    /// GitHub gave none (a binary file, or one too large).
    pub patch: Option<String>,
}
