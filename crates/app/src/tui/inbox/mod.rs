//! The PR list (main page): one tab per filter, the sort menu and the open
//! box.

mod open_box;
mod sort_menu;
mod update;
mod view;

use revu_kernel::PullRequestRef;
use revu_pull_requests::domain::inbox;
use revu_pull_requests::domain::{
    InboxFilter, InboxPage, InboxSort, PullRequestSummary, SortColumn,
};

use super::app::LoadState;
use super::msg::Effect;

pub use open_box::OpenBox;
pub use open_box::draw as draw_open_box;
pub(crate) use open_box::on_key as on_open_box_key;
pub use sort_menu::draw as draw_sort_menu;
pub(crate) use update::{on_key, on_sort_menu_key};
pub use view::{HELP, HINTS, draw};

/// The inbox: one tab per filter.
#[derive(Debug)]
pub struct Inbox {
    pub tabs: Vec<InboxTab>,
    pub active: usize,
    /// How every tab is sorted.
    pub sort: InboxSort,
    /// Open while the user picks a column to sort by.
    pub sort_menu: Option<SortMenu>,
    /// Open while the user names a pull request to open.
    pub open_box: Option<OpenBox>,
}

/// The sort menu: one entry per column, in [`SortColumn::ALL`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortMenu {
    /// The entry Enter would pick.
    pub cursor: usize,
}

impl SortMenu {
    pub fn column(self) -> SortColumn {
        SortColumn::ALL[self.cursor]
    }

    /// Move the cursor by `delta`, staying within the menu.
    pub fn move_cursor(&mut self, delta: isize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(SortColumn::ALL.len() - 1);
    }
}

impl Inbox {
    pub(crate) fn new(filters: Vec<InboxFilter>) -> Self {
        assert!(!filters.is_empty(), "the inbox needs a filter");
        Self {
            tabs: filters.into_iter().map(InboxTab::new).collect(),
            active: 0,
            sort: InboxSort::default(),
            sort_menu: None,
            open_box: None,
        }
    }

    /// Open the sort menu on the column the inbox is sorted by.
    pub fn open_sort_menu(&mut self) {
        let cursor = SortColumn::ALL
            .iter()
            .position(|&column| column == self.sort.column)
            .unwrap_or(0);
        self.sort_menu = Some(SortMenu { cursor });
    }

    /// Sort every tab by `column`, or reverse the order if it already is,
    /// and close the sort menu. Nothing is fetched again.
    pub fn sort_by(&mut self, column: SortColumn) {
        self.sort = self.sort.pick(column);
        self.sort_menu = None;
        for tab in &mut self.tabs {
            tab.sort(self.sort);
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

    /// Start loading every tab not loaded yet, so switching to one shows it
    /// at once. Called when the first results arrive, so the first tab never
    /// waits behind the others.
    pub fn load_the_rest(&mut self) -> Vec<Effect> {
        self.tabs
            .iter_mut()
            .filter(|tab| tab.load == LoadState::NotLoaded)
            .map(|tab| {
                tab.load = LoadState::Loading;
                Effect::LoadInbox(tab.filter)
            })
            .collect()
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
                let selected = tab.selected_item().map(|pr| pr.id.clone());
                tab.page = page;
                inbox::sort(&mut tab.page.pull_requests, self.sort);
                tab.reselect(selected.as_ref());
                tab.load = LoadState::Loaded;
            }
            Err(error) => tab.load = LoadState::Failed(error),
        }
    }
}

#[derive(Debug)]
pub struct InboxTab {
    pub filter: InboxFilter,
    /// The last page loaded; kept while a reload is in flight.
    pub page: InboxPage,
    pub selected: usize,
    pub load: LoadState,
}

impl InboxTab {
    fn new(filter: InboxFilter) -> Self {
        Self {
            filter,
            page: InboxPage::default(),
            selected: 0,
            load: LoadState::NotLoaded,
        }
    }

    pub fn items(&self) -> &[PullRequestSummary] {
        &self.page.pull_requests
    }

    pub fn selected_item(&self) -> Option<&PullRequestSummary> {
        self.items().get(self.selected)
    }

    /// Move the selection by `delta`, staying within the list.
    pub fn move_selection(&mut self, delta: isize) {
        let last = self.items().len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    pub fn select_last(&mut self) {
        self.selected = self.items().len().saturating_sub(1);
    }

    /// Reorder the list, keeping the same pull request selected.
    fn sort(&mut self, order: InboxSort) {
        let selected = self.selected_item().map(|pr| pr.id.clone());
        inbox::sort(&mut self.page.pull_requests, order);
        self.reselect(selected.as_ref());
    }

    /// Select `id` if it's in the list; otherwise keep the row index,
    /// within the list.
    fn reselect(&mut self, id: Option<&PullRequestRef>) {
        let found = id.and_then(|id| self.items().iter().position(|pr| &pr.id == id));
        self.selected = found.unwrap_or(self.selected.min(self.items().len().saturating_sub(1)));
    }
}
