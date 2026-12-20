//! Feature: drafting and submitting reviews.
//!
//! - [`domain`]: drafts, verdicts and the rules a review must meet before
//!   it can be sent (no I/O)
//! - [`application`]: the use-case service behind the inbound port
//! - [`port`]: what the feature offers the UI (`inbound`) and what it needs
//!   from the outside world (`outbound`)
//! - [`adapter`]: implementations of the outbound ports

pub mod adapter;
pub mod application;
pub mod domain;
pub mod port;
