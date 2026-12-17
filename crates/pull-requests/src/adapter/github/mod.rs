//! GitHub implementation of the outbound ports, one file per port:
//! [`finder`] searches for pull requests, [`reader`] loads one.

mod finder;
mod reader;

use revu_github::{GithubClient, GithubError};

use crate::domain::{PullRequestError, ReviewDecision};

#[derive(Debug, Clone)]
pub struct GithubPullRequests {
    client: GithubClient,
}

impl GithubPullRequests {
    pub fn new(client: GithubClient) -> Self {
        Self { client }
    }
}

/// GitHub's errors, in this feature's terms.
fn to_domain_error(error: GithubError) -> PullRequestError {
    match error {
        GithubError::NoCredentials(_) | GithubError::InvalidToken | GithubError::Unauthorized => {
            PullRequestError::Unauthorized(error.to_string())
        }
        GithubError::RateLimited => PullRequestError::RateLimited,
        GithubError::NotFound(what) => PullRequestError::NotFound(what),
        other => PullRequestError::Provider(other.to_string()),
    }
}

/// GitHub's `PullRequestReviewDecision`; an unknown value is no decision.
fn review_decision(value: &str) -> Option<ReviewDecision> {
    match value {
        "APPROVED" => Some(ReviewDecision::Approved),
        "CHANGES_REQUESTED" => Some(ReviewDecision::ChangesRequested),
        "REVIEW_REQUIRED" => Some(ReviewDecision::ReviewRequired),
        _ => None,
    }
}
