use std::cell::{Cell, RefCell};

use revu_kernel::{PullRequestRef, WebUrl};
use revu_pull_requests::domain::{ChangedFile, FileDiff, PullRequest, PullRequestSummary};

use super::app::LoadState;
use super::msg::Effect;
use super::view::{DiffLayout, SummaryCache};

/// One pull request, opened from the inbox or the command line.
#[derive(Debug)]
pub struct PullRequestScreen {
    pub id: PullRequestRef,
    pub url: WebUrl,
    /// The title from the inbox, shown until the pull request loads; empty
    /// when it wasn't opened from there.
    pub title: String,
    /// The last load; kept while a reload is in flight.
    pub pull_request: Option<Box<PullRequest>>,
    pub load: LoadState,
    pub tab: PullRequestTab,
    pub files: FilesTab,
    /// First row shown.
    pub scroll: usize,
    /// How far the content can scroll, set by the view each time it draws:
    /// only the view knows how lines wrap at the current width.
    pub max_scroll: Cell<usize>,
    /// The view's laid-out Summary, kept between draws; cleared when a new
    /// load arrives.
    pub summary: RefCell<Option<SummaryCache>>,
}

impl PullRequestScreen {
    /// Open the pull request behind an inbox row and start loading it.
    pub fn open(summary: &PullRequestSummary) -> (Self, Effect) {
        Self::new(
            summary.id.clone(),
            summary.url.clone(),
            summary.title.clone(),
        )
    }

    pub(crate) fn new(id: PullRequestRef, url: WebUrl, title: String) -> (Self, Effect) {
        let screen = Self {
            id,
            url,
            title,
            pull_request: None,
            load: LoadState::Loading,
            tab: PullRequestTab::Summary,
            files: FilesTab::default(),
            scroll: 0,
            max_scroll: Cell::new(0),
            summary: RefCell::new(None),
        };
        let effect = Effect::LoadPullRequest(screen.id.clone());
        (screen, effect)
    }

    pub fn reload(&mut self) -> Vec<Effect> {
        if self.load == LoadState::Loading {
            return Vec::new();
        }
        self.load = LoadState::Loading;
        vec![Effect::LoadPullRequest(self.id.clone())]
    }

    /// Take a load's result. A failed reload keeps what is shown and
    /// returns the error, for the status bar.
    pub fn receive(&mut self, result: Result<Box<PullRequest>, String>) -> Option<String> {
        match result {
            Ok(pull_request) => {
                let shown = self.selected_file().map(|f| f.path.clone());
                self.pull_request = Some(pull_request);
                *self.summary.get_mut() = None;
                *self.files.layout.get_mut() = None;
                // A refresh can change the files: stay on the same file if
                // it is still there, otherwise within the list, at its top.
                let files = self.changed_files();
                match shown.and_then(|path| files.iter().position(|f| f.path == path)) {
                    Some(index) => self.files.selected = index,
                    None => {
                        self.files.selected =
                            self.files.selected.min(files.len().saturating_sub(1));
                        self.files.cursor = 0;
                    }
                }
                self.files.cursor = self.files.cursor.min(self.diff_rows().saturating_sub(1));
                self.load = LoadState::Loaded;
                None
            }
            Err(error) => {
                self.load = LoadState::Failed(error.clone());
                self.pull_request.is_some().then_some(error)
            }
        }
    }

    pub fn scroll_by(&mut self, delta: isize) {
        self.scroll = self
            .scroll
            .saturating_add_signed(delta)
            .min(self.max_scroll.get());
    }

    pub fn scroll_to_end(&mut self) {
        self.scroll = self.max_scroll.get();
    }

    pub fn changed_files(&self) -> &[ChangedFile] {
        self.pull_request.as_ref().map_or(&[], |pr| &pr.files)
    }

    pub fn selected_file(&self) -> Option<&ChangedFile> {
        self.changed_files().get(self.files.selected)
    }

    /// Rows in the selected file's diff: each hunk's header, then its lines.
    pub fn diff_rows(&self) -> usize {
        match self.selected_file().map(|f| &f.diff) {
            Some(FileDiff::Parsed(patch)) => patch.hunks.iter().map(|h| 1 + h.lines.len()).sum(),
            _ => 0,
        }
    }

    /// Show file `index`, from its first line.
    pub fn select_file(&mut self, index: usize) {
        let last = self.changed_files().len().saturating_sub(1);
        let index = index.min(last);
        if index != self.files.selected {
            self.files.selected = index;
            self.files.cursor = 0;
            self.files.top.set(0);
        }
    }

    pub fn next_file(&mut self) {
        self.select_file(self.files.selected.saturating_add(1));
    }

    pub fn previous_file(&mut self) {
        self.select_file(self.files.selected.saturating_sub(1));
    }

    pub fn move_cursor(&mut self, delta: isize) {
        let last = self.diff_rows().saturating_sub(1);
        self.files.cursor = self.files.cursor.saturating_add_signed(delta).min(last);
    }

    /// One line down (`j`). If a block taller than the screen (a long
    /// comment) sits before the next line, scroll through it first, a page
    /// at a time, so every row of it is drawn on the way.
    pub fn line_down(&mut self) {
        let Some((rows, next)) =
            self.with_layout(|layout, cursor| (layout.rows(), layout.row_of(cursor + 1)))
        else {
            return self.move_cursor(1);
        };
        let (top, height) = (self.files.top.get(), self.files.height.get());
        // Following the cursor to the next line would put the view at
        // `next + 1 - height`; rows between the screen and there would be
        // jumped over. Past the last line, what is left are its comments.
        let skipped = match next {
            Some(next) => (next + 1)
                .saturating_sub(height)
                .saturating_sub(top + height),
            None => rows.saturating_sub(top + height),
        };
        if skipped > 0 {
            self.files.top.set(top + skipped.min(self.page_rows()));
            self.files.free = true;
        } else {
            self.move_cursor(1);
            self.files.free = false;
        }
    }

    /// One line up (`k`), the same way.
    pub fn line_up(&mut self) {
        let Some(previous) =
            self.with_layout(|layout, cursor| cursor.checked_sub(1).map(|p| layout.row_of(p)))
        else {
            return self.move_cursor(-1);
        };
        let (top, height) = (self.files.top.get(), self.files.height.get());
        let skipped = match previous {
            Some(Some(previous)) => top.saturating_sub(previous + height),
            // On the first line: whatever is above it.
            _ => top,
        };
        if skipped > 0 {
            self.files.top.set(top - skipped.min(self.page_rows()));
            self.files.free = true;
        } else {
            self.move_cursor(-1);
            self.files.free = false;
        }
    }

    /// Scroll the view `rows` down (negative: up), then keep the cursor on
    /// screen: on the first line in view going down, the last going up. In
    /// a comment taller than the screen no line is in view, and the cursor
    /// stays. Paging by rows, not lines, so comments between lines are
    /// drawn rather than jumped over.
    pub fn scroll(&mut self, rows: isize) {
        let height = self.files.height.get();
        let moved = self.with_layout(|layout, cursor| {
            let last_top = layout.rows().saturating_sub(height);
            let top = self
                .files
                .top
                .get()
                .saturating_add_signed(rows)
                .min(last_top);
            let row = layout.row_of(cursor).unwrap_or(0);
            let cursor = if row < top {
                layout
                    .first_line_from(top)
                    .filter(|&l| layout.row_of(l) < Some(top + height))
            } else if row >= top + height {
                layout
                    .last_line_before(top + height)
                    .filter(|&l| layout.row_of(l) >= Some(top))
            } else {
                None
            };
            (top, cursor)
        });
        match moved {
            Some((top, cursor)) => {
                self.files.top.set(top);
                if let Some(cursor) = cursor {
                    self.files.cursor = cursor;
                }
                self.files.free = true;
            }
            None => self.move_cursor(rows),
        }
    }

    /// Ask the view's layout of the selected file, if it has one for it:
    /// where each line was drawn. `None` before the first draw.
    fn with_layout<T>(&self, ask: impl FnOnce(&DiffLayout, usize) -> T) -> Option<T> {
        let layout = self.files.layout.borrow();
        let layout = layout
            .as_ref()
            .filter(|l| l.file() == self.files.selected)?;
        Some(ask(layout, self.files.cursor))
    }

    /// A screen less one row: what a page scroll moves, so each page
    /// overlaps the last by a row.
    pub fn page_rows(&self) -> usize {
        self.files.height.get().saturating_sub(1).max(1)
    }

    pub fn cursor_to_end(&mut self) {
        self.files.cursor = self.diff_rows().saturating_sub(1);
    }

    /// Half the diff's height, at least one row, for Ctrl+d / Ctrl+u.
    pub fn half_page(&self) -> isize {
        isize::try_from(self.files.height.get() / 2)
            .unwrap_or(1)
            .max(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullRequestTab {
    Summary,
    Files,
}

/// The Files tab: a file list and the selected file's diff.
#[derive(Debug)]
pub struct FilesTab {
    pub selected: usize,
    /// The diff row under the cursor.
    pub cursor: usize,
    pub show_list: bool,
    pub show_comments: bool,
    /// The view's laid-out diff, kept between draws.
    pub layout: RefCell<Option<DiffLayout>>,
    /// First diff row shown, moved by the view to keep the cursor in sight.
    pub top: Cell<usize>,
    /// The keys placed the view (a page scroll, or rows the cursor can't
    /// stop on, such as a tall comment): the view stays at `top` instead of
    /// following the cursor, until the cursor moves on its own again.
    pub free: bool,
    /// Rows the diff has on screen, set by the view each time it draws.
    pub height: Cell<usize>,
    /// First file shown in the list, moved by the view to keep the
    /// selection in sight.
    pub list_top: Cell<usize>,
}

impl Default for FilesTab {
    fn default() -> Self {
        Self {
            selected: 0,
            cursor: 0,
            show_list: true,
            show_comments: true,
            layout: RefCell::new(None),
            top: Cell::new(0),
            free: false,
            height: Cell::new(0),
            list_top: Cell::new(0),
        }
    }
}
