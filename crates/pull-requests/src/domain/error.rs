/// Everything that can go wrong in this feature, independent of the provider.
#[derive(Debug, thiserror::Error)]
pub enum PullRequestError {
    #[error("not authorized: {0}")]
    Unauthorized(String),
    #[error("not found, or no access: {0}")]
    NotFound(String),
    #[error("rate limited; try again in a few minutes")]
    RateLimited,
    #[error("{0}")]
    Provider(String),
}
