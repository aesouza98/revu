//! Why something couldn't be posted.

use super::posted::Arrival;

/// A failed attempt to post a review or a comment. Each case says whether
/// anything may have been posted: [`PostError::Unknown`] and
/// [`PostError::Unclear`] leave that open, and then the person must see
/// what is on the pull request before sending again, or it could be posted
/// twice.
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
    /// No clear answer, and then a look at the pull request: what it
    /// found. The service turns the gateway's [`PostError::Unknown`] into
    /// this.
    #[error("no clear answer from GitHub ({reason}), {arrival}")]
    Unclear { reason: String, arrival: Arrival },
    /// It failed before reaching the code host. Nothing was posted.
    #[error("{0}")]
    Failed(String),
}

impl PostError {
    /// Whether it may have been posted after all.
    pub fn may_have_posted(&self) -> bool {
        matches!(self, Self::Unknown(_) | Self::Unclear { .. })
    }
}
