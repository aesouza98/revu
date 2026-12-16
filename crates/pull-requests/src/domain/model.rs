use chrono::{DateTime, Utc};
use revu_kernel::PullRequestRef;

/// Which slice of open pull requests the inbox shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InboxFilter {
    /// My review was requested, directly or through a team.
    ReviewRequested,
    /// I take part (assigned, mentioned, commented, reviewed) but didn't open it.
    Involved,
    /// I opened it.
    Authored,
}

impl InboxFilter {
    /// Every filter, in the order the inbox shows them.
    pub const ALL: [Self; 3] = [Self::ReviewRequested, Self::Involved, Self::Authored];

    pub fn label(self) -> &'static str {
        match self {
            Self::ReviewRequested => "Review requested",
            Self::Involved => "Involved",
            Self::Authored => "Mine",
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

/// One row of the inbox.
#[derive(Debug, Clone, PartialEq)]
pub struct PullRequestSummary {
    pub id: PullRequestRef,
    pub title: String,
    pub author: String,
    pub url: String,
    pub is_draft: bool,
    pub updated_at: DateTime<Utc>,
    pub additions: u32,
    pub deletions: u32,
    /// `None` when the repository doesn't require reviews.
    pub review_decision: Option<ReviewDecision>,
    pub comment_count: u32,
}
