//! Why something couldn't be posted.

/// A failed attempt to post a review or a comment. Each case says whether
/// anything may have been posted: only [`PostError::Unknown`] leaves that
/// open, and then the screen must reload and look before offering a retry,
/// or the review could be posted twice.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostError {
    /// Missing or rejected credentials. Nothing was posted.
    #[error("not authorized: {0}")]
    Unauthorized(String),
    /// The pull request doesn't exist, or the token can't see it. Nothing
    /// was posted.
    #[error("not found, or your token can't see it: {0}")]
    NotFound(String),
    /// The code host refused, with its reason (e.g. "Can not approve your
    /// own pull request"). Nothing was posted.
    #[error("GitHub refused: {0}")]
    Refused(String),
    #[error("rate limited; nothing was posted, try again in a few minutes")]
    RateLimited,
    /// No clear answer (a timeout, a dropped connection, a server error):
    /// it may have been posted.
    #[error(
        "no clear answer from GitHub ({0}); it may have been posted, so reload and check before trying again"
    )]
    Unknown(String),
    /// It failed before reaching the code host. Nothing was posted.
    #[error("{0}")]
    Failed(String),
}

impl PostError {
    /// Whether it may have been posted after all.
    pub fn may_have_posted(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }
}
