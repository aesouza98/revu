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
pub use client::{GithubClient, GraphQlResponse, WEB_HOST};
pub use error::GithubError;
/// Tokens are wrapped so they can't be printed by `Debug` or logged.
pub use secrecy::{ExposeSecret, SecretString};
