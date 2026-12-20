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

impl GithubError {
    /// For a request that changes something (a POST): whether GitHub may
    /// have acted on it although an error came back, so a blind retry could
    /// do it twice. True when the request may have reached GitHub and no
    /// clear refusal came back: a timeout or dropped connection, a server
    /// error (5xx), or a success whose body couldn't be read. False when it
    /// was never sent (no connection, bad credentials or URL) or GitHub
    /// refused it.
    pub fn outcome_unknown(&self) -> bool {
        match self {
            Self::Transport(error) => !(error.is_connect() || error.is_builder()),
            Self::Http { status, .. } => *status >= 500,
            // Only a success response's body is decoded.
            Self::Decode(_) => true,
            Self::NoCredentials(_)
            | Self::InvalidToken
            | Self::Unauthorized
            | Self::NotFound(_)
            | Self::Rejected(_)
            | Self::InsecureUrl(_)
            | Self::ForeignUrl(_)
            | Self::RateLimited
            | Self::GraphQl(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_and_unsent_requests_have_a_known_outcome() {
        let known = [
            GithubError::Unauthorized,
            GithubError::RateLimited,
            GithubError::NotFound("/x".into()),
            GithubError::Rejected("Can not approve your own pull request".into()),
            GithubError::ForeignUrl("https://evil.example".into()),
            GithubError::Http {
                status: 409,
                message: String::new(),
            },
        ];
        for error in known {
            assert!(!error.outcome_unknown(), "{error}");
        }
        let unsent = reqwest::Client::new().get("not a url").build().unwrap_err();
        assert!(!GithubError::Transport(unsent).outcome_unknown());
    }

    #[test]
    fn server_errors_and_unread_successes_are_unknown() {
        for status in [500, 502, 504] {
            let error = GithubError::Http {
                status,
                message: String::new(),
            };
            assert!(error.outcome_unknown(), "{status}");
        }
        assert!(GithubError::Decode("cut short".into()).outcome_unknown());
    }

    #[tokio::test]
    async fn a_refused_connection_was_never_sent() {
        // Port 9 (discard) on localhost: nothing listens there on a CI
        // runner, so the connection is refused before anything is sent.
        let error = reqwest::Client::new()
            .post("http://127.0.0.1:9/")
            .send()
            .await
            .unwrap_err();
        assert!(error.is_connect(), "{error:?}");
        assert!(!GithubError::Transport(error).outcome_unknown());
    }
}
