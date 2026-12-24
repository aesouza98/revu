//! The author menu: a popup over the PR list to pick the authors every tab
//! shows, and the filter it sets.

use crossterm::event::KeyEvent;
use ratatui::Frame;

use super::Inbox;
use super::pick::{self, Outcome, Pick, PickMenu};
use crate::tui::app::{App, Status};
use crate::tui::msg::Effect;
use crate::tui::view::format::plain;

pub type AuthorFilter = Pick<String>;
pub type AuthorMenu = PickMenu<String>;

impl Pick<String> {
    /// For the list's title, when on.
    pub fn label(&self) -> Option<String> {
        match self {
            Self::All => None,
            Self::Hidden(hidden) if hidden.len() == 1 => Some("1 author hidden".to_owned()),
            Self::Hidden(hidden) => Some(format!("{} authors hidden", hidden.len())),
            Self::Only(author) => Some(format!("only by {}", plain(author))),
        }
    }
}

impl Inbox {
    /// Open the author menu on the active tab's authors. False if there are none.
    pub fn open_author_menu(&mut self) -> bool {
        let tab = self.active();
        let selected = tab.selected_item().map(|pr| &pr.author);
        let menu = AuthorMenu::open(
            tab.items().iter().map(|pr| &pr.author),
            &self.authors,
            selected,
        );
        match menu {
            Some(menu) => {
                self.author_menu = Some(menu);
                true
            }
            None => false,
        }
    }
}

/// The author menu takes every key while it's open.
pub(crate) fn on_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let inbox = &mut app.inbox;
    let Some(menu) = &mut inbox.author_menu else {
        return Vec::new();
    };
    match pick::on_key(menu, &mut inbox.authors, key, 'u') {
        Outcome::Stay => {}
        Outcome::Changed => inbox.refilter(),
        Outcome::Only(author) => {
            inbox.author_menu = None;
            inbox.refilter();
            app.status = Some(Status::info(format!(
                "Showing only pull requests by {author}: u changes it."
            )));
        }
        Outcome::All => {
            inbox.author_menu = None;
            inbox.refilter();
            app.status = Some(Status::info("Showing every author."));
        }
        Outcome::Close => inbox.author_menu = None,
    }
    Vec::new()
}

pub fn draw(frame: &mut Frame, menu: &AuthorMenu, filter: &AuthorFilter) {
    pick::draw(frame, menu, filter, " Authors ", |author| plain(author));
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crossterm::event::{KeyCode, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use revu_pull_requests::domain::{InboxFilter, InboxSort};

    use super::*;
    use crate::tui::fixtures::{authors_app, page, pr_in, press};
    use crate::tui::msg::Msg;
    use crate::tui::update::update;
    use crate::tui::view::{draw, hostile};

    fn menu(app: &App) -> &AuthorMenu {
        app.inbox.author_menu.as_ref().expect("the menu is open")
    }

    fn numbers(app: &App) -> Vec<u64> {
        let mut found: Vec<u64> = app
            .inbox
            .active()
            .shown()
            .map(|pr| pr.id.number())
            .collect();
        found.sort_unstable();
        found
    }

    fn render(app: &App, width: u16, height: u16) -> String {
        let buffer = render_buffer(app, width, height);
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn render_buffer(app: &App, width: u16, height: u16) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn u_lists_the_authors_with_their_counts_and_starts_on_the_selected_one() {
        let mut app = authors_app();
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.inbox.active().selected_item().unwrap().id.number(), 3);
        assert_eq!(press(&mut app, KeyCode::Char('u')), []);
        assert_eq!(
            menu(&app).entries,
            [
                ("ana".to_owned(), 2),
                ("bo".to_owned(), 1),
                ("cy".to_owned(), 1),
            ]
        );
        assert_eq!(menu(&app).cursor, 1);
    }

    #[test]
    fn space_hides_an_author_and_again_shows_it() {
        let mut app = authors_app();
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            app.inbox.authors,
            AuthorFilter::Hidden(BTreeSet::from(["bo".to_owned()]))
        );
        assert_eq!(numbers(&app), [1, 2, 4]);
        assert!(app.inbox.author_menu.is_some(), "still open");

        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.inbox.authors, AuthorFilter::All);
        assert_eq!(numbers(&app), [1, 2, 3, 4]);
    }

    #[test]
    fn enter_shows_only_that_author_and_a_shows_all_again() {
        let mut app = authors_app();
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        assert!(app.inbox.author_menu.is_none());
        assert_eq!(app.inbox.authors, AuthorFilter::Only("ana".to_owned()));
        assert_eq!(numbers(&app), [1, 2]);
        assert_eq!(
            app.status.as_ref().unwrap().text,
            "Showing only pull requests by ana: u changes it."
        );

        press(&mut app, KeyCode::Char('u'));
        assert_eq!(press(&mut app, KeyCode::Char('a')), []);
        assert!(app.inbox.author_menu.is_none());
        assert_eq!(app.inbox.authors, AuthorFilter::All);
        assert_eq!(numbers(&app), [1, 2, 3, 4]);
        assert_eq!(app.status.as_ref().unwrap().text, "Showing every author.");
    }

    #[test]
    fn the_author_and_repo_filters_both_have_to_match() {
        let mut app = App::new();
        app.start();
        let mut items = vec![
            pr_in("acme/api", 1),
            pr_in("acme/api", 2),
            pr_in("acme/web", 3),
            pr_in("acme/web", 4),
            pr_in("zeta/cli", 5),
        ];
        for (item, author) in items.iter_mut().zip(["ana", "bo", "ana", "bo", "cy"]) {
            item.author = author.into();
        }
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(items)),
            },
        );
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Esc);
        assert_eq!(numbers(&app), [1, 2, 5]);

        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Esc);
        assert_eq!(numbers(&app), [2, 5]);
        assert!(app.inbox.repos.is_on());
        assert!(app.inbox.authors.is_on());
    }

    #[test]
    fn the_menu_takes_every_key_and_each_close_keeps_the_filter() {
        let mut app = authors_app();
        for close in [KeyCode::Esc, KeyCode::Char('u'), KeyCode::Char('q')] {
            press(&mut app, KeyCode::Char('u'));
            for code in [
                KeyCode::Char('f'),
                KeyCode::Char('?'),
                KeyCode::Char('s'),
                KeyCode::Char('r'),
                KeyCode::Char('o'),
                KeyCode::Char('/'),
                KeyCode::Char('R'),
                KeyCode::Char('O'),
                KeyCode::Char('p'),
                KeyCode::Char('W'),
                KeyCode::Char('M'),
                KeyCode::Char('X'),
                KeyCode::Tab,
            ] {
                assert_eq!(press(&mut app, code), [], "{code:?}");
            }
            assert!(!app.show_help);
            assert!(app.inbox.repo_menu.is_none());
            assert!(app.inbox.sort_menu.is_none());
            assert!(app.inbox.open_box.is_none());
            assert!(app.inbox.search.is_none());
            assert!(!app.inbox.recent);
            assert!(!app.inbox.auto_refresh, "p doesn't turn the refresh on");
            assert_eq!(app.inbox.active, 0);
            assert_eq!(app.inbox.authors, AuthorFilter::All);
            assert!(
                app.inbox.author_menu.is_some(),
                "{close:?} is not yet pressed"
            );

            press(&mut app, close);
            assert!(app.inbox.author_menu.is_none(), "{close:?} closes");
            assert_eq!(app.inbox.authors, AuthorFilter::All);
            assert!(!app.should_quit, "{close:?} doesn't quit");
        }

        press(&mut app, KeyCode::Char('u'));
        let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert_eq!(update(&mut app, Msg::Key(ctrl_s)), []);
        assert!(app.inbox.author_menu.is_some());
        assert_eq!(app.inbox.sort, InboxSort::default());
    }

    #[test]
    fn u_with_nothing_loaded_says_so_and_opens_no_menu() {
        let mut app = App::new();
        app.start();
        assert_eq!(press(&mut app, KeyCode::Char('u')), []);
        assert!(app.inbox.author_menu.is_none());
        assert_eq!(
            app.status.as_ref().unwrap().text,
            "Nothing loaded here yet: no authors to pick from."
        );
    }

    #[test]
    fn a_filter_from_the_last_run_narrows_the_first_load() {
        let saved = AuthorFilter::Hidden(BTreeSet::from(["bo".to_owned(), "zed".to_owned()]));
        let mut app = App::new().with_authors(saved.clone());
        app.start();
        let mut items = vec![
            pr_in("acme/api", 1),
            pr_in("acme/api", 2),
            pr_in("acme/web", 3),
            pr_in("zeta/cli", 4),
        ];
        for (item, author) in items.iter_mut().zip(["ana", "ana", "bo", "cy"]) {
            item.author = author.into();
        }
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(items)),
            },
        );
        assert_eq!(app.inbox.authors, saved);
        assert_eq!(numbers(&app), [1, 2, 4]);
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(
            menu(&app).entries,
            [
                ("ana".to_owned(), 2),
                ("bo".to_owned(), 1),
                ("cy".to_owned(), 1),
                ("zed".to_owned(), 0),
            ],
            "a hidden author with no pull request here is still listed"
        );
    }

    #[test]
    fn the_menu_lists_each_author_with_its_count_and_state() {
        let mut app = authors_app();
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char(' '));
        let screen = render(&app, 120, 20);
        for expected in [
            " Authors ",
            " [ ] 2  ana",
            " [x] 1  bo",
            " [x] 1  cy",
            "Space hide/show · Enter only this · a all · Esc",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in:\n{screen}"
            );
        }
    }

    #[test]
    fn untrusted_author_names_are_drawn_clean() {
        let mut app = authors_app();
        app.inbox.tabs[0].page.pull_requests[0].author = hostile::text("«au»");
        press(&mut app, KeyCode::Char('u'));
        hostile::assert_safe(&render_buffer(&app, 120, 20), &["«au»"]);

        press(&mut app, KeyCode::Enter);
        hostile::assert_safe(&render_buffer(&app, 120, 20), &["«au»"]);
    }
}
