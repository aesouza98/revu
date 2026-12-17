#[derive(Debug, thiserror::Error)]
pub enum GithubError {
    #[error("no GitHub credentials found (tried {0}); set GITHUB_TOKEN or run `gh auth login`")]
    NoCredentials(String),
    #[error("the GitHub token contains characters that can't be sent in a header")]
    InvalidToken,
    #[error("GitHub rejected the credentials (401); is the token still valid?")]
    Unauthorized,
    #[error("not found or no access: {0}")]
    NotFound(String),
    #[error("{0}")]
    Rejected(String),
    #[error("the GitHub API URL must use https: {0}")]
    InsecureUrl(String),
    #[error("refusing to send GitHub credentials to {0}")]
    ForeignUrl(String),
    #[error("GitHub API rate limit exceeded")]
    RateLimited,
    #[error("GitHub returned HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("GraphQL error: {0}")]
    GraphQl(String),
    #[error("network error: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("could not decode GitHub response: {0}")]
    Decode(String),
}
