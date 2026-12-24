//! The filter menu: a popup over the PR list with two panes, the repositories
//! and the authors every tab shows, and the filters they set.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};

use super::Inbox;
use super::author_menu::{AuthorFilter, AuthorMenu};
use super::pick::{self, Outcome};
use super::repo_menu::{RepoFilter, RepoMenu};
use crate::tui::app::{App, Status};
use crate::tui::msg::Effect;
use crate::tui::view::format::plain;

/// Which list of the filter menu is shown and takes the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterPane {
    Repos,
    Authors,
}

impl FilterPane {
    fn other(self) -> Self {
        match self {
            Self::Repos => Self::Authors,
            Self::Authors => Self::Repos,
        }
    }
}

/// The filter menu: one popup over the PR list, with the repositories and the
/// authors to pick from. Tab switches between the two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterMenu {
    pub pane: FilterPane,
    /// None when there is no repository to pick from.
    pub repos: Option<RepoMenu>,
    /// None when there is no author to pick from.
    pub authors: Option<AuthorMenu>,
}

impl FilterMenu {
    fn has(&self, pane: FilterPane) -> bool {
        match pane {
            FilterPane::Repos => self.repos.is_some(),
            FilterPane::Authors => self.authors.is_some(),
        }
    }

    /// Show `pane`, if it has anything to pick from.
    fn switch(&mut self, pane: FilterPane) {
        if self.has(pane) {
            self.pane = pane;
        }
    }
}

impl Inbox {
    /// Open the filter menu on `pane`, or on the other one if `pane` has
    /// nothing. False if neither has anything. Both lists are of the active tab.
    pub fn open_filter_menu(&mut self, pane: FilterPane) -> bool {
        let tab = self.active();
        let selected = tab.selected_item().map(|pr| pr.id.repo());
        let repos = RepoMenu::open(
            tab.items().iter().map(|pr| pr.id.repo()),
            &self.repos,
            selected,
        );
        let selected = tab.selected_item().map(|pr| &pr.author);
        let authors = AuthorMenu::open(
            tab.items().iter().map(|pr| &pr.author),
            &self.authors,
            selected,
        );
        let mut menu = FilterMenu {
            pane,
            repos,
            authors,
        };
        if !menu.has(pane) {
            menu.pane = pane.other();
        }
        if !menu.has(menu.pane) {
            return false;
        }
        self.filter_menu = Some(menu);
        true
    }
}

/// The filter menu takes every key while it's open.
pub(crate) fn on_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let inbox = &mut app.inbox;
    let Some(menu) = &mut inbox.filter_menu else {
        return Vec::new();
    };
    let plain_key = !key.modifiers.contains(KeyModifiers::CONTROL);
    let switch = match key.code {
        KeyCode::Tab | KeyCode::BackTab if plain_key => Some(menu.pane.other()),
        KeyCode::Char('f') if plain_key && menu.pane == FilterPane::Authors => {
            Some(FilterPane::Repos)
        }
        KeyCode::Char('u') if plain_key && menu.pane == FilterPane::Repos => {
            Some(FilterPane::Authors)
        }
        _ => None,
    };
    if let Some(pane) = switch {
        menu.switch(pane);
        return Vec::new();
    }
    let status = match menu.pane {
        FilterPane::Repos => {
            let Some(repos) = &mut menu.repos else {
                return Vec::new();
            };
            let outcome = pick::on_key(repos, &mut inbox.repos, key, 'f');
            settle(
                inbox,
                outcome,
                |repo| format!("Showing only {repo}: f changes it."),
                "Showing every repository.",
            )
        }
        FilterPane::Authors => {
            let Some(authors) = &mut menu.authors else {
                return Vec::new();
            };
            let outcome = pick::on_key(authors, &mut inbox.authors, key, 'u');
            settle(
                inbox,
                outcome,
                |author| format!("Showing only pull requests by {author}: u changes it."),
                "Showing every author.",
            )
        }
    };
    if let Some(text) = status {
        app.status = Some(Status::info(text));
    }
    Vec::new()
}

/// Closes the menu on Only and All, refilters on any change, and returns the status to show.
fn settle<T>(
    inbox: &mut Inbox,
    outcome: Outcome<T>,
    only: impl FnOnce(&T) -> String,
    all: &str,
) -> Option<String> {
    match outcome {
        Outcome::Stay => None,
        Outcome::Changed => {
            inbox.refilter();
            None
        }
        Outcome::Only(value) => {
            inbox.filter_menu = None;
            inbox.refilter();
            Some(only(&value))
        }
        Outcome::All => {
            inbox.filter_menu = None;
            inbox.refilter();
            Some(all.to_owned())
        }
        Outcome::Close => {
            inbox.filter_menu = None;
            None
        }
    }
}

pub fn draw(frame: &mut Frame, menu: &FilterMenu, repos: &RepoFilter, authors: &AuthorFilter) {
    match menu.pane {
        FilterPane::Repos => {
            if let Some(list) = &menu.repos {
                pick::draw(frame, list, repos, title(menu.pane), |repo| {
                    repo.to_string()
                });
            }
        }
        FilterPane::Authors => {
            if let Some(list) = &menu.authors {
                pick::draw(frame, list, authors, title(menu.pane), |author| {
                    plain(author)
                });
            }
        }
    }
}

/// Both list names, the shown one in bold.
fn title(pane: FilterPane) -> Line<'static> {
    let (repos, authors) = match pane {
        FilterPane::Repos => ("Repositories".bold(), "Authors".dark_gray()),
        FilterPane::Authors => ("Repositories".dark_gray(), "Authors".bold()),
    };
    Line::from(vec![
        Span::raw(" "),
        repos,
        Span::raw(" │ "),
        authors,
        Span::raw(" "),
    ])
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::fixtures::{authors_app, press, repos_app};
    use crate::tui::view::draw;

    fn filter_menu(app: &App) -> &FilterMenu {
        app.inbox
            .filter_menu
            .as_ref()
            .expect("the filter menu is open")
    }

    fn render(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn tab_switches_between_the_repositories_and_the_authors() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('j'));
        let tab = app.inbox.active;

        assert_eq!(press(&mut app, KeyCode::Tab), []);
        assert_eq!(filter_menu(&app).pane, FilterPane::Authors);
        assert_eq!(app.inbox.active, tab);

        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            app.inbox.authors,
            AuthorFilter::Hidden(BTreeSet::from(["octocat".to_owned()]))
        );
        assert_eq!(app.inbox.repos, RepoFilter::All);

        assert_eq!(press(&mut app, KeyCode::BackTab), []);
        assert_eq!(filter_menu(&app).pane, FilterPane::Repos);
        assert_eq!(filter_menu(&app).repos.as_ref().unwrap().cursor, 1);
    }

    #[test]
    fn f_and_u_open_the_same_popup_on_their_own_list() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(filter_menu(&app).pane, FilterPane::Authors);

        press(&mut app, KeyCode::Char('f'));
        assert_eq!(filter_menu(&app).pane, FilterPane::Repos);

        press(&mut app, KeyCode::Char('f'));
        assert!(app.inbox.filter_menu.is_none());

        press(&mut app, KeyCode::Char('f'));
        assert_eq!(filter_menu(&app).pane, FilterPane::Repos);

        press(&mut app, KeyCode::Char('u'));
        assert_eq!(filter_menu(&app).pane, FilterPane::Authors);

        press(&mut app, KeyCode::Char('u'));
        assert!(app.inbox.filter_menu.is_none());
    }

    #[test]
    fn the_popup_names_both_lists_and_draws_the_active_one() {
        let mut app = authors_app();
        press(&mut app, KeyCode::Char('f'));
        let screen = render(&app, 80, 24);
        assert!(screen.contains("Repositories │ Authors"), "{screen}");
        assert!(
            screen.contains(" Tab switch · Space hide/show · Enter only · a all · Esc "),
            "{screen}"
        );
        let checked: Vec<&str> = screen.lines().filter(|line| line.contains("[x]")).collect();
        assert!(checked.iter().any(|line| line.contains("o/r")), "{screen}");
        assert!(
            checked
                .iter()
                .all(|line| !["ana", "bo", "cy"].iter().any(|a| line.contains(a))),
            "{screen}"
        );

        press(&mut app, KeyCode::Tab);
        let screen = render(&app, 80, 24);
        let checked: Vec<&str> = screen.lines().filter(|line| line.contains("[x]")).collect();
        assert!(checked.iter().any(|line| line.contains(" ana")), "{screen}");
        assert!(checked.iter().all(|line| !line.contains("o/r")), "{screen}");
    }

    #[test]
    fn enter_and_a_change_the_active_list_only() {
        let mut app = authors_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Tab);
        let menu = filter_menu(&app).authors.as_ref().unwrap();
        let login = menu.entries[menu.cursor].0.clone();

        assert_eq!(press(&mut app, KeyCode::Enter), []);
        assert_eq!(app.inbox.authors, AuthorFilter::Only(login.clone()));
        assert_eq!(app.inbox.repos, RepoFilter::All);
        assert!(app.inbox.filter_menu.is_none());
        assert_eq!(
            app.status,
            Some(Status::info(format!(
                "Showing only pull requests by {login}: u changes it."
            )))
        );

        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Tab);
        assert_eq!(press(&mut app, KeyCode::Char('a')), []);
        assert_eq!(app.inbox.authors, AuthorFilter::All);
        assert!(app.inbox.filter_menu.is_none());
        assert_eq!(app.status, Some(Status::info("Showing every author.")));
    }

    #[test]
    fn with_nothing_loaded_f_and_u_say_so() {
        let mut app = App::new();
        app.start();
        for key in ['f', 'u'] {
            assert_eq!(press(&mut app, KeyCode::Char(key)), []);
            assert!(app.inbox.filter_menu.is_none());
            assert_eq!(
                app.status,
                Some(Status::info(
                    "Nothing loaded here yet: no repositories or authors to pick from."
                ))
            );
        }
    }

    #[test]
    fn a_list_with_nothing_to_pick_is_skipped() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Tab);

        press(&mut app, KeyCode::Char('u'));
        let menu = filter_menu(&app);
        assert_eq!(menu.pane, FilterPane::Repos);
        assert!(menu.authors.is_none());
        assert_eq!(menu.repos.as_ref().unwrap().entries.len(), 1);
        assert_eq!(menu.repos.as_ref().unwrap().entries[0].1, 0);

        assert_eq!(press(&mut app, KeyCode::Tab), []);
        assert_eq!(filter_menu(&app).pane, FilterPane::Repos);
        assert!(app.inbox.filter_menu.is_some());
    }
}
