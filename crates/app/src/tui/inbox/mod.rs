//! The PR list (main page): one tab per filter, the sort menu, the open
//! box, the repo and author menus, and the search and filters that narrow
//! every tab.

mod author_menu;
mod open_box;
mod pick;
mod repo_menu;
mod sort_menu;
mod update;
mod view;

use std::collections::HashMap;

use jiff::Timestamp;
use revu_kernel::PullRequestRef;
use revu_pull_requests::domain::inbox;
use revu_pull_requests::domain::{
    CiReading, InboxFilter, InboxPage, InboxSort, PullRequestSummary, RequiredCiReport, SortColumn,
};

use super::app::LoadState;
use super::msg::Effect;
use super::search::{Needle, Search};
use crate::tui::view::format::plain;

pub use author_menu::draw as draw_author_menu;
pub(crate) use author_menu::on_key as on_author_menu_key;
pub use author_menu::{AuthorFilter, AuthorMenu};
pub use open_box::OpenBox;
pub use open_box::draw as draw_open_box;
pub(crate) use open_box::on_key as on_open_box_key;
pub use pick::Pick;
pub use repo_menu::draw as draw_repo_menu;
pub(crate) use repo_menu::on_key as on_repo_menu_key;
pub use repo_menu::{RepoFilter, RepoMenu};
pub use sort_menu::draw as draw_sort_menu;
pub(crate) use update::{on_key, on_search_key, on_sort_menu_key};
pub use view::{HELP, HINTS, SEARCH_HINTS, draw};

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
    /// Narrows every tab, until it's cleared.
    pub search: Option<Search>,
    /// Only pull requests updated in the last two weeks.
    pub recent: bool,
    /// Which repositories every tab shows.
    pub repos: RepoFilter,
    /// Open while the user picks the repositories to show.
    pub repo_menu: Option<RepoMenu>,
    /// Which authors every tab shows.
    pub authors: AuthorFilter,
    /// Open while the user picks the authors to show.
    pub author_menu: Option<AuthorMenu>,
}

/// The filters revu keeps between runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFilters {
    pub repos: RepoFilter,
    pub authors: AuthorFilter,
}

impl Default for SavedFilters {
    fn default() -> Self {
        Self {
            repos: Pick::All,
            authors: Pick::All,
        }
    }
}

/// What narrows the tabs: the search, the recent filter's clock, and the
/// repositories and authors shown.
struct Narrow {
    needle: Option<Needle>,
    recent_at: Option<Timestamp>,
    repos: RepoFilter,
    authors: AuthorFilter,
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
            search: None,
            recent: false,
            repos: RepoFilter::All,
            repo_menu: None,
            authors: AuthorFilter::All,
            author_menu: None,
        }
    }

    /// Whether the search box takes the keys.
    pub fn is_typing_search(&self) -> bool {
        self.search.as_ref().is_some_and(|search| search.editing)
    }

    /// Open the search box: a new search, or the one on, to change it.
    pub fn start_search(&mut self) {
        match &mut self.search {
            Some(search) => search.editing = true,
            None => self.search = Some(Search::new()),
        }
    }

    /// Drop the search: every tab shows all it has.
    pub fn clear_search(&mut self) {
        self.search = None;
        self.refilter();
    }

    /// What every tab is narrowed by, if anything.
    pub fn needle(&self) -> Option<Needle> {
        self.search.as_ref().and_then(Search::needle)
    }

    /// What the tabs are narrowed by now. The only place the clock is read.
    fn narrow(&self) -> Narrow {
        Narrow {
            needle: self.needle(),
            recent_at: self.recent.then(Timestamp::now),
            repos: self.repos.clone(),
            authors: self.authors.clone(),
        }
    }

    /// Narrow every tab by the search as it now is, keeping each tab's
    /// selection where it can.
    pub fn refilter(&mut self) {
        let narrow = self.narrow();
        for tab in &mut self.tabs {
            tab.refilter(&narrow);
        }
    }

    /// Show only the recent pull requests, or every one again.
    pub fn toggle_recent(&mut self) {
        self.recent = !self.recent;
        self.refilter();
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
        let narrow = self.narrow();
        for tab in &mut self.tabs {
            tab.sort(self.sort, &narrow);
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

    /// Show a tab's new results, then read their required checks: the CI
    /// column fills in a moment later, without holding the list back.
    pub fn receive(
        &mut self,
        filter: InboxFilter,
        result: Result<InboxPage, String>,
    ) -> Vec<Effect> {
        let narrow = self.narrow();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.filter == filter) else {
            return Vec::new();
        };
        match result {
            Ok(mut page) => {
                let selected = tab.selected_item().map(|pr| pr.id.clone());
                // CI comes with the checks read next. Until then, a pull
                // request keeps its last reading, rather than the column
                // blinking on a refresh.
                let known: HashMap<PullRequestRef, CiReading> = tab
                    .items()
                    .iter()
                    .map(|pr| {
                        let reading = CiReading {
                            required: pr.required_ci,
                            all: pr.ci,
                        };
                        (pr.id.clone(), reading)
                    })
                    .collect();
                for pr in &mut page.pull_requests {
                    if let Some(last) = known.get(&pr.id) {
                        pr.required_ci = pr.required_ci.or(last.required);
                        pr.ci = pr.ci.or(last.all);
                    }
                }
                tab.page = page;
                inbox::sort(&mut tab.page.pull_requests, self.sort);
                tab.shown = shown(&tab.page.pull_requests, &narrow);
                tab.reselect(selected.as_ref());
                tab.load = LoadState::Loaded;
                // All of them, not only those the search shows.
                let pull_requests: Vec<PullRequestRef> =
                    tab.items().iter().map(|pr| pr.id.clone()).collect();
                if pull_requests.is_empty() {
                    Vec::new()
                } else {
                    vec![Effect::LoadRequiredCi {
                        filter,
                        pull_requests,
                    }]
                }
            }
            Err(error) => {
                tab.load = LoadState::Failed(error);
                Vec::new()
            }
        }
    }

    /// Fill in the CI of a tab's pull requests, required and all checks, and
    /// sort again if the list is sorted by CI. A pull request no longer
    /// listed is skipped; one not in the report keeps what it had.
    pub fn receive_required_ci(&mut self, filter: InboxFilter, report: RequiredCiReport) {
        let narrow = self.narrow();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.filter == filter) else {
            return;
        };
        let results: HashMap<PullRequestRef, CiReading> = report.results.into_iter().collect();
        for pr in &mut tab.page.pull_requests {
            if let Some(reading) = results.get(&pr.id) {
                pr.required_ci = reading.required;
                pr.ci = reading.all;
            }
        }
        for warning in report.warnings {
            if !tab.page.warnings.contains(&warning) {
                tab.page.warnings.push(warning);
            }
        }
        if self.sort.column == SortColumn::Ci {
            tab.sort(self.sort, &narrow);
        }
    }
}

#[derive(Debug)]
pub struct InboxTab {
    pub filter: InboxFilter,
    /// The last page loaded; kept while a reload is in flight.
    pub page: InboxPage,
    /// Where the rows shown are in the page: those the search matches,
    /// in order.
    shown: Vec<usize>,
    /// The row selected, among those shown.
    pub selected: usize,
    pub load: LoadState,
}

impl InboxTab {
    fn new(filter: InboxFilter) -> Self {
        Self {
            filter,
            page: InboxPage::default(),
            shown: Vec::new(),
            selected: 0,
            load: LoadState::NotLoaded,
        }
    }

    /// Every pull request loaded, searched or not.
    pub fn items(&self) -> &[PullRequestSummary] {
        &self.page.pull_requests
    }

    /// The pull requests shown: those the search, the recent filter and the repo and author filters keep.
    pub fn shown(&self) -> impl Iterator<Item = &PullRequestSummary> {
        self.shown.iter().map(|&at| &self.page.pull_requests[at])
    }

    pub fn shown_len(&self) -> usize {
        self.shown.len()
    }

    pub fn selected_item(&self) -> Option<&PullRequestSummary> {
        let at = *self.shown.get(self.selected)?;
        self.page.pull_requests.get(at)
    }

    /// Move the selection by `delta`, staying within the list.
    pub fn move_selection(&mut self, delta: isize) {
        let last = self.shown.len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    pub fn select_last(&mut self) {
        self.selected = self.shown.len().saturating_sub(1);
    }

    /// The next row (`1`) or the previous one (`-1`), going around the
    /// ends: for a search's matches.
    pub fn step_match(&mut self, step: isize) {
        let Some(last) = self.shown.len().checked_sub(1) else {
            return;
        };
        self.selected = match step {
            1.. if self.selected >= last => 0,
            1.. => self.selected + 1,
            _ if self.selected == 0 => last,
            _ => self.selected - 1,
        };
    }

    /// Reorder the list, keeping the same pull request selected.
    fn sort(&mut self, order: InboxSort, narrow: &Narrow) {
        let selected = self.selected_item().map(|pr| pr.id.clone());
        inbox::sort(&mut self.page.pull_requests, order);
        self.shown = shown(&self.page.pull_requests, narrow);
        self.reselect(selected.as_ref());
    }

    /// Show what `narrow` keeps, keeping the same pull request selected
    /// if it's still shown.
    fn refilter(&mut self, narrow: &Narrow) {
        let selected = self.selected_item().map(|pr| pr.id.clone());
        self.shown = shown(&self.page.pull_requests, narrow);
        self.reselect(selected.as_ref());
    }

    /// Select `id` if it's shown; otherwise keep the row index, within the
    /// list.
    fn reselect(&mut self, id: Option<&PullRequestRef>) {
        let found = id.and_then(|id| self.shown().position(|pr| &pr.id == id));
        self.selected = found.unwrap_or(self.selected.min(self.shown.len().saturating_sub(1)));
    }
}

/// Where in `all` the pull requests `narrow` keeps are: all of them with
/// nothing to narrow by.
fn shown(all: &[PullRequestSummary], narrow: &Narrow) -> Vec<usize> {
    (0..all.len())
        .filter(|&at| {
            let pr = &all[at];
            narrow
                .needle
                .as_ref()
                .is_none_or(|needle| matches(pr, needle))
                && narrow.recent_at.is_none_or(|now| inbox::is_recent(pr, now))
                && narrow.repos.keeps(pr.id.repo())
                && narrow.authors.keeps(&pr.author)
        })
        .collect()
}

/// Whether the search finds `pr` by what the list shows of it: its name
/// (`owner/repo#123`), title or author, as drawn.
fn matches(pr: &PullRequestSummary, needle: &Needle) -> bool {
    needle.is_in(&pr.id.to_string())
        || needle.is_in(&plain(&pr.title))
        || needle.is_in(&plain(&pr.author))
}
