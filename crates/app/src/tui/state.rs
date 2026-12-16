use revu_pull_requests::domain::{InboxFilter, InboxPage, PullRequestSummary};

use super::msg::Effect;

/// The whole UI state.
#[derive(Debug)]
pub struct App {
    pub inbox: Inbox,
    pub show_help: bool,
    pub status: Option<Status>,
    pub spinner: usize,
    pub should_quit: bool,
}

impl App {
    pub fn new() -> Self {
        Self {
            inbox: Inbox::new(),
            show_help: false,
            status: None,
            spinner: 0,
            should_quit: false,
        }
    }

    /// Effects to run at startup.
    pub fn start(&mut self) -> Vec<Effect> {
        self.inbox.activate(0)
    }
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

/// The inbox: one tab per filter.
#[derive(Debug)]
pub struct Inbox {
    pub tabs: Vec<InboxTab>,
    pub active: usize,
}

impl Inbox {
    fn new() -> Self {
        Self {
            tabs: InboxFilter::ALL.into_iter().map(InboxTab::new).collect(),
            active: 0,
        }
    }

    pub fn active(&self) -> &InboxTab {
        &self.tabs[self.active]
    }

    pub fn active_mut(&mut self) -> &mut InboxTab {
        &mut self.tabs[self.active]
    }

    /// Show tab `index`, loading it the first time it's shown.
    pub fn activate(&mut self, index: usize) -> Vec<Effect> {
        if index >= self.tabs.len() {
            return Vec::new();
        }
        self.active = index;
        let tab = self.active_mut();
        if tab.load == LoadState::NotLoaded {
            tab.load = LoadState::Loading;
            vec![Effect::LoadInbox(tab.filter)]
        } else {
            Vec::new()
        }
    }

    pub fn next(&mut self) -> Vec<Effect> {
        self.activate((self.active + 1) % self.tabs.len())
    }

    pub fn previous(&mut self) -> Vec<Effect> {
        self.activate((self.active + self.tabs.len() - 1) % self.tabs.len())
    }

    /// Fetch the active tab again, keeping what's shown until results arrive.
    pub fn reload(&mut self) -> Vec<Effect> {
        let tab = self.active_mut();
        if tab.load == LoadState::Loading {
            return Vec::new();
        }
        tab.load = LoadState::Loading;
        vec![Effect::LoadInbox(tab.filter)]
    }

    pub fn receive(&mut self, filter: InboxFilter, result: Result<InboxPage, String>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.filter == filter) else {
            return;
        };
        match result {
            Ok(page) => {
                tab.items = page.pull_requests;
                tab.total_matches = page.total_matches;
                tab.warnings = page.warnings;
                tab.selected = tab.selected.min(tab.items.len().saturating_sub(1));
                tab.load = LoadState::Loaded;
            }
            Err(error) => tab.load = LoadState::Failed(error),
        }
    }
}

#[derive(Debug)]
pub struct InboxTab {
    pub filter: InboxFilter,
    pub items: Vec<PullRequestSummary>,
    /// Matches on the server; more than `items.len()` when the list is incomplete.
    pub total_matches: usize,
    /// Why some results may be missing.
    pub warnings: Vec<String>,
    pub selected: usize,
    pub load: LoadState,
}

impl InboxTab {
    fn new(filter: InboxFilter) -> Self {
        Self {
            filter,
            items: Vec::new(),
            total_matches: 0,
            warnings: Vec::new(),
            selected: 0,
            load: LoadState::NotLoaded,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.total_matches <= self.items.len()
    }

    pub fn selected_item(&self) -> Option<&PullRequestSummary> {
        self.items.get(self.selected)
    }

    /// Move the selection by `delta`, staying within the list.
    pub fn move_selection(&mut self, delta: isize) {
        let last = self.items.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    pub fn select_last(&mut self) {
        self.selected = self.items.len().saturating_sub(1);
    }
}
