//! Feature: discovering and inspecting pull requests.
//!
//! - [`domain`]: models and rules (no I/O, no async)
//! - [`application`]: use cases: implements the inbound ports by orchestrating
//!   the domain and the outbound ports
//! - [`port`]: use cases offered to the UI (`inbound`) and what the feature
//!   needs from the outside world (`outbound`)
//! - [`adapter`]: implementations of the outbound ports

pub mod adapter;
pub mod application;
pub mod domain;
pub mod port;
