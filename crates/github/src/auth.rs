//! Credential discovery, modelled as a *chain of responsibility*: each
//! [`TokenSource`] either yields a token or defers to the next one.

use async_trait::async_trait;
use secrecy::SecretString;
use secrecy::zeroize::Zeroizing;

#[async_trait]
pub trait TokenSource: Send + Sync + std::fmt::Debug {
    /// Human readable description, used in error messages.
    fn describe(&self) -> String;
    /// `None` means "I have nothing, ask the next source".
    async fn token(&self) -> Option<SecretString>;
}

/// Reads a token from an environment variable.
#[derive(Debug)]
pub struct EnvTokenSource {
    var: String,
}

impl EnvTokenSource {
    pub fn new(var: impl Into<String>) -> Self {
        Self { var: var.into() }
    }
}

#[async_trait]
impl TokenSource for EnvTokenSource {
    fn describe(&self) -> String {
        format!("${}", self.var)
    }

    async fn token(&self) -> Option<SecretString> {
        let value = Zeroizing::new(std::env::var(&self.var).ok()?);
        let token = value.trim();
        (!token.is_empty()).then(|| SecretString::from(token))
    }
}

/// Asks the GitHub CLI (`gh auth token`) for the token of the logged-in user.
#[derive(Debug)]
pub struct GhCliTokenSource {
    program: String,
}

impl GhCliTokenSource {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
        }
    }
}

impl Default for GhCliTokenSource {
    fn default() -> Self {
        Self::new("gh")
    }
}

#[async_trait]
impl TokenSource for GhCliTokenSource {
    fn describe(&self) -> String {
        format!("`{} auth token`", self.program)
    }

    async fn token(&self) -> Option<SecretString> {
        let output = tokio::process::Command::new(&self.program)
            .args(["auth", "token"])
            .output()
            .await
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = Zeroizing::new(output.stdout);
        let token = std::str::from_utf8(&stdout).ok()?.trim();
        (!token.is_empty()).then(|| SecretString::from(token))
    }
}

/// Tries each source in order and returns the first token found.
#[derive(Debug)]
pub struct ChainTokenSource {
    sources: Vec<Box<dyn TokenSource>>,
}

impl ChainTokenSource {
    pub fn new(sources: Vec<Box<dyn TokenSource>>) -> Self {
        Self { sources }
    }

    /// `$GITHUB_TOKEN`, then `$GH_TOKEN`, then the `gh` CLI.
    pub fn default_chain() -> Self {
        Self::new(vec![
            Box::new(EnvTokenSource::new("GITHUB_TOKEN")),
            Box::new(EnvTokenSource::new("GH_TOKEN")),
            Box::new(GhCliTokenSource::default()),
        ])
    }
}

#[async_trait]
impl TokenSource for ChainTokenSource {
    fn describe(&self) -> String {
        self.sources
            .iter()
            .map(|s| s.describe())
            .collect::<Vec<_>>()
            .join(", ")
    }

    async fn token(&self) -> Option<SecretString> {
        for source in &self.sources {
            if let Some(token) = source.token().await {
                tracing::debug!(source = %source.describe(), "using GitHub token");
                return Some(token);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret;

    use super::*;

    #[derive(Debug)]
    struct Fixed(Option<&'static str>);

    #[async_trait]
    impl TokenSource for Fixed {
        fn describe(&self) -> String {
            "fixed".into()
        }
        async fn token(&self) -> Option<SecretString> {
            self.0.map(SecretString::from)
        }
    }

    #[tokio::test]
    async fn chain_returns_first_available_token() {
        let chain = ChainTokenSource::new(vec![
            Box::new(Fixed(None)),
            Box::new(Fixed(Some("second"))),
            Box::new(Fixed(Some("third"))),
        ]);
        let token = chain.token().await.unwrap();
        assert_eq!(token.expose_secret(), "second");
    }

    #[tokio::test]
    async fn empty_chain_yields_nothing() {
        assert!(ChainTokenSource::new(vec![]).token().await.is_none());
    }
}
