//! Feature: discovering and inspecting pull requests.
//!
//! - [`domain`]: models and rules (no I/O)
//! - [`port`]: use cases offered to the UI (`inbound`) and what the feature
//!   needs from the outside world (`outbound`)
//! - [`adapter`]: implementations of the outbound ports

pub mod adapter;
pub mod domain;
pub mod port;
