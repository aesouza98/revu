//! GitHub implementation of the outbound ports, one file per port:
//! `gateway` posts reviews and comments, `lookup` reads what you posted.

mod gateway;
mod lookup;

use std::sync::Arc;

use tokio::sync::OnceCell;

use revu_github::{GithubClient, GithubError};
use revu_kernel::PullRequestRef;

use crate::domain::PostError;

#[derive(Debug, Clone)]
pub struct GithubReviews {
    client: GithubClient,
    /// The token's login, once asked.
    viewer: Arc<OnceCell<String>>,
}

impl GithubReviews {
    pub fn new(client: GithubClient) -> Self {
        Self {
            client,
            viewer: Arc::new(OnceCell::new()),
        }
    }
}

/// GitHub's errors, in this feature's terms. Whether the post may have
/// gone through is decided first: a 502 must never read as "refused".
fn to_post_error(error: GithubError) -> PostError {
    if error.outcome_unknown() {
        return PostError::Unknown(error.to_string());
    }
    match error {
        GithubError::NoCredentials(_) | GithubError::InvalidToken | GithubError::Unauthorized => {
            PostError::Unauthorized(error.to_string())
        }
        GithubError::NotFound(what) => PostError::NotFound(what),
        GithubError::Rejected(reason) => PostError::Refused(reason),
        GithubError::RateLimited => PostError::RateLimited,
        other => PostError::Failed(other.to_string()),
    }
}

/// `/repos/{owner}/{name}/{kind}/{number}/{list}`. Owner and name are
/// validated `RepoName` parts and the number is an integer, so nothing in
/// the path comes from free text.
fn path(id: &PullRequestRef, kind: &str, list: &str) -> String {
    let repo = id.repo();
    format!(
        "/repos/{}/{}/{kind}/{}/{list}",
        repo.owner(),
        repo.name(),
        id.number()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_built_from_validated_parts() {
        let id = PullRequestRef::new("o/r".parse().unwrap(), 7).unwrap();
        assert_eq!(path(&id, "pulls", "reviews"), "/repos/o/r/pulls/7/reviews");
        assert_eq!(
            path(&id, "issues", "comments"),
            "/repos/o/r/issues/7/comments"
        );
    }

    #[test]
    fn errors_say_whether_anything_was_posted() {
        let refused = to_post_error(GithubError::Rejected(
            "Unprocessable Entity: Can not approve your own pull request".into(),
        ));
        assert_eq!(
            refused,
            PostError::Refused(
                "Unprocessable Entity: Can not approve your own pull request".into()
            )
        );
        assert!(!refused.may_have_posted());

        let server = to_post_error(GithubError::Http {
            status: 502,
            message: "Bad Gateway".into(),
        });
        assert!(server.may_have_posted(), "{server}");

        let unread = to_post_error(GithubError::Decode("cut short".into()));
        assert!(unread.may_have_posted());

        assert_eq!(
            to_post_error(GithubError::RateLimited),
            PostError::RateLimited
        );
        assert!(matches!(
            to_post_error(GithubError::Unauthorized),
            PostError::Unauthorized(_)
        ));
        assert!(matches!(
            to_post_error(GithubError::NotFound("/repos/o/r/pulls/7/reviews".into())),
            PostError::NotFound(_)
        ));
        let conflict = to_post_error(GithubError::Http {
            status: 409,
            message: "Conflict".into(),
        });
        assert!(matches!(conflict, PostError::Failed(_)));
        assert!(!conflict.may_have_posted());
    }
}
