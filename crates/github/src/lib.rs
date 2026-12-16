//! Shared GitHub infrastructure.
//!
//! This crate is *not* a feature: it holds no business rules. It is the
//! technical plumbing (auth, HTTP, pagination, error mapping) that each
//! feature's GitHub **adapter** builds on, so adapters stay small and focused on
//! translating GitHub payloads into their own domain models.

mod auth;
mod client;
mod error;

pub use auth::{ChainTokenSource, EnvTokenSource, GhCliTokenSource, TokenSource};
pub use client::{GithubClient, GraphQlResponse, List, MAX_PAGES, WEB_HOST};
pub use error::GithubError;
/// Tokens are wrapped so `Debug` and logs can't print them.
///
/// Zeroizing is best effort: our own copies are wiped when dropped, but
/// others are not. The `Authorization` header (reqwest keeps it for the
/// client's lifetime), the process environment for `$GITHUB_TOKEN`, and
/// buffers inside std and the OS all keep theirs.
pub use secrecy::{ExposeSecret, SecretString};
