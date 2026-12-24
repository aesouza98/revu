//! Feature: AI review sessions.
//!
//! - [`domain`]: what is asked ([`domain::Ask`]), the pull request as the
//!   agent sees it ([`domain::ReviewContext`]), how that becomes a prompt
//!   ([`domain::PromptPolicy`]), and the session built from the agent's
//!   events ([`domain::AgentSession`]) (no I/O)
//! - [`application`]: the use-case service behind the inbound port
//! - [`port`]: what the feature offers the UI (`inbound`) and what it needs
//!   from the outside world (`outbound`)
//! - [`adapter`]: implementations of the outbound ports: Claude Code
//!
//! Everything in a pull request is written by people revu doesn't trust,
//! and the agent reads all of it: see ARCHITECTURE §7.1. This crate's part
//! is the prompt. Untrusted text is cleaned before it enters it, and framed
//! as data between tags the text can't forge. That helps, but the real
//! defences limit what the agent can do; they live in the adapter.

pub mod adapter;
pub mod application;
pub mod domain;
pub mod port;
