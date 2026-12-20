//! The state every screen shares, and which screen is shown.

use revu_kernel::{PullRequestRef, WebUrl};
use revu_pull_requests::domain::InboxFilter;

use super::inbox::Inbox;
use super::msg::Effect;
use super::pull_request::PullRequestScreen;

/// The whole UI state.
#[derive(Debug)]
pub struct App {
    pub screen: Screen,
    /// Kept while a pull request is open, so going back is instant.
    pub inbox: Inbox,
    pub show_help: bool,
    pub status: Option<Status>,
    pub spinner: usize,
    pub should_quit: bool,
    /// Ctrl+C asked whether to quit with a comment unsent: a second one
    /// quits.
    pub quit_armed: bool,
}

impl App {
    /// The app with the filters everyone has.
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_filters(InboxFilter::ALL.to_vec())
    }

    /// The app with one inbox tab per filter, in this order; it opens on
    /// the first.
    pub fn with_filters(filters: Vec<InboxFilter>) -> Self {
        Self {
            screen: Screen::Inbox,
            inbox: Inbox::new(filters),
            show_help: false,
            status: None,
            spinner: 0,
            should_quit: false,
            quit_armed: false,
        }
    }

    /// Effects to run at startup.
    pub fn start(&mut self) -> Vec<Effect> {
        self.inbox.activate(0)
    }

    /// Whether quitting now would lose a comment being written.
    pub fn has_unsent(&self) -> bool {
        matches!(&self.screen, Screen::PullRequest(screen)
            if screen.compose.as_ref().is_some_and(|c| c.has_text()))
    }

    /// Show a pull request that was named rather than picked from the
    /// inbox. Its title is unknown until it loads.
    pub fn open(&mut self, id: PullRequestRef, url: WebUrl) -> Vec<Effect> {
        let (screen, effect) = PullRequestScreen::new(id, url, String::new());
        self.screen = Screen::PullRequest(Box::new(screen));
        vec![effect]
    }
}

/// What fills the screen.
#[derive(Debug)]
pub enum Screen {
    Inbox,
    PullRequest(Box<PullRequestScreen>),
}

/// A one-line message in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub is_error: bool,
}

impl Status {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    NotLoaded,
    Loading,
    Loaded,
    Failed(String),
}
