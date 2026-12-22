//! The PR list's keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use revu_pull_requests::domain::SortColumn;

use crate::tui::app::{App, Screen};
use crate::tui::msg::Effect;
use crate::tui::pull_request::PullRequestScreen;
use crate::tui::update::PAGE;

use super::OpenBox;

pub(crate) fn on_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let inbox = &mut app.inbox;
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,
        KeyCode::Char('j') | KeyCode::Down => inbox.active_mut().move_selection(1),
        KeyCode::Char('k') | KeyCode::Up => inbox.active_mut().move_selection(-1),
        KeyCode::PageDown => inbox.active_mut().move_selection(PAGE),
        KeyCode::PageUp => inbox.active_mut().move_selection(-PAGE),
        KeyCode::Char('g') | KeyCode::Home => inbox.active_mut().select_first(),
        KeyCode::Char('G') | KeyCode::End => inbox.active_mut().select_last(),
        KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => return inbox.next(),
        KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => return inbox.previous(),
        KeyCode::Char(c @ '1'..='9') => return inbox.activate(c as usize - '1' as usize),
        KeyCode::Char('r') => return inbox.reload(),
        KeyCode::Char('s') => inbox.open_sort_menu(),
        KeyCode::Char('o') => inbox.open_box = Some(OpenBox::new()),
        KeyCode::Char('O') => {
            // `WebUrl` was checked where it entered: https on github.com only.
            return match inbox.active().selected_item() {
                Some(pr) => vec![Effect::OpenUrl(pr.url.clone())],
                None => Vec::new(),
            };
        }
        KeyCode::Enter => {
            if let Some(summary) = inbox.active().selected_item() {
                let (screen, effect) = PullRequestScreen::open(summary);
                app.screen = Screen::PullRequest(Box::new(screen));
                return vec![effect];
            }
        }
        _ => {}
    }
    Vec::new()
}

/// The sort menu takes every key while it's open.
pub(crate) fn on_sort_menu_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let inbox = &mut app.inbox;
    let Some(menu) = &mut inbox.sort_menu else {
        return Vec::new();
    };
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        if key.code == KeyCode::Char('s') {
            inbox.sort_menu = None;
            return vec![Effect::SaveSort(inbox.sort)];
        }
        return Vec::new();
    }
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => menu.move_cursor(1),
        KeyCode::Char('k') | KeyCode::Up => menu.move_cursor(-1),
        KeyCode::Enter => {
            let column = menu.column();
            inbox.sort_by(column);
        }
        KeyCode::Char(c @ '1'..='9') => {
            if let Some(&column) = SortColumn::ALL.get(c as usize - '1' as usize) {
                inbox.sort_by(column);
            }
        }
        KeyCode::Char('s' | 'q') | KeyCode::Esc => inbox.sort_menu = None,
        _ => {}
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use revu_kernel::{PullRequestRef, WebUrl};
    use revu_pull_requests::domain::{InboxFilter, InboxSort};

    use crate::tui::app::{App, LoadState, Screen};
    use crate::tui::fixtures::{loaded_app, page, pr, pr_screen, press};
    use crate::tui::msg::{Effect, Msg};
    use crate::tui::update::update;

    use super::*;

    #[test]
    fn switching_tabs_loads_each_tab_once() {
        let mut app = App::new();
        app.start();
        // Before the first results: the tab switched to loads at once.
        assert_eq!(
            press(&mut app, KeyCode::Tab),
            [Effect::LoadInbox(InboxFilter::Involved)]
        );
        assert_eq!(app.inbox.active, 1);
        // The first results load the tabs not loading yet, once.
        assert_eq!(
            update(
                &mut app,
                Msg::InboxLoaded {
                    filter: InboxFilter::ReviewRequested,
                    result: Ok(page(vec![pr(1)])),
                },
            ),
            [
                Effect::LoadInbox(InboxFilter::Authored),
                Effect::LoadInbox(InboxFilter::MyRepos),
            ]
        );
        // From then on, switching loads nothing.
        assert_eq!(press(&mut app, KeyCode::BackTab), []);
        assert_eq!(press(&mut app, KeyCode::Tab), []);
        assert_eq!(press(&mut app, KeyCode::Char('3')), []);
        assert_eq!(press(&mut app, KeyCode::Char('9')), []);
        assert_eq!(app.inbox.active, 2);
    }

    #[test]
    fn selection_stays_within_the_list() {
        let mut app = loaded_app(&[1, 2, 3]);
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.inbox.active().selected, 0);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::PageDown);
        assert_eq!(app.inbox.active().selected, 2);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(app.inbox.active().selected, 0);
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(app.inbox.active().selected, 2);
    }

    #[test]
    fn reloading_keeps_items_and_clamps_the_selection() {
        let mut app = loaded_app(&[1, 2, 3]);
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(
            press(&mut app, KeyCode::Char('r')),
            [Effect::LoadInbox(InboxFilter::ReviewRequested)]
        );
        assert_eq!(
            app.inbox.active().items().len(),
            3,
            "items stay visible while reloading"
        );
        assert_eq!(
            press(&mut app, KeyCode::Char('r')),
            [],
            "no duplicate request while loading"
        );

        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![pr(1)])),
            },
        );
        assert_eq!(app.inbox.active().selected, 0);
    }

    #[test]
    fn load_errors_are_kept_on_the_tab() {
        let mut app = App::new();
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Err("boom".into()),
            },
        );
        assert_eq!(app.inbox.active().load, LoadState::Failed("boom".into()));
    }

    #[test]
    fn shift_o_opens_the_selected_pull_request_in_the_browser() {
        let mut app = loaded_app(&[7, 8]);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            press(&mut app, KeyCode::Char('O')),
            [Effect::OpenUrl(
                WebUrl::parse("https://github.com/o/r/pull/8", "github.com").unwrap()
            )]
        );
    }

    #[test]
    fn enter_opens_the_selected_pull_request() {
        let mut app = loaded_app(&[7, 8]);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            [Effect::LoadPullRequest(
                PullRequestRef::new("o/r".parse().unwrap(), 8).unwrap()
            )]
        );
        let screen = pr_screen(&mut app);
        assert_eq!(screen.title, "PR 8", "the inbox title shows while loading");
        assert_eq!(screen.load, LoadState::Loading);
    }

    #[test]
    fn enter_on_an_empty_list_does_nothing() {
        let mut app = loaded_app(&[]);
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        assert!(matches!(app.screen, Screen::Inbox));
    }

    fn numbers(app: &App, tab: usize) -> Vec<u64> {
        app.inbox.tabs[tab]
            .items()
            .iter()
            .map(|pr| pr.id.number())
            .collect()
    }

    fn selected_number(app: &App) -> Option<u64> {
        app.inbox.active().selected_item().map(|pr| pr.id.number())
    }

    #[test]
    fn s_opens_the_sort_menu_on_the_column_sorted_by() {
        let mut app = loaded_app(&[1]);
        assert_eq!(press(&mut app, KeyCode::Char('s')), []);
        let menu = app.inbox.sort_menu.expect("menu open");
        assert_eq!(menu.column(), SortColumn::Age);
    }

    #[test]
    fn a_number_sorts_by_its_column_and_again_reverses() {
        let mut app = loaded_app(&[2, 3, 1]);
        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('1'));
        assert!(app.inbox.sort_menu.is_none(), "picking closes the menu");
        assert_eq!(numbers(&app, 0), [1, 2, 3]);

        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('1'));
        assert_eq!(numbers(&app, 0), [3, 2, 1]);
    }

    #[test]
    fn enter_sorts_by_the_column_under_the_cursor() {
        let mut app = loaded_app(&[1]);
        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.inbox.sort_menu.unwrap().column(), SortColumn::Age);
        for _ in 0..5 {
            press(&mut app, KeyCode::Char('k'));
        }
        assert_eq!(
            app.inbox.sort_menu.unwrap().column(),
            SortColumn::PullRequest
        );
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.inbox.sort.column, SortColumn::Title);
    }

    #[test]
    fn the_sort_menu_takes_every_key_and_closes_without_sorting() {
        let mut app = loaded_app(&[1, 2]);
        for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('s')] {
            press(&mut app, KeyCode::Char('s'));
            assert_eq!(press(&mut app, KeyCode::Char('r')), [], "no reload");
            assert_eq!(press(&mut app, KeyCode::Char('9')), [], "no such column");
            press(&mut app, KeyCode::Char('?'));
            assert!(!app.show_help);
            press(&mut app, close);
            assert!(app.inbox.sort_menu.is_none(), "{close:?} closes");
            assert!(!app.should_quit, "{close:?} doesn't quit");
            assert_eq!(app.inbox.sort, InboxSort::default());
        }
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn ctrl_s_in_the_sort_menu_saves_the_sort_shown() {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('5'));
        press(&mut app, KeyCode::Char('s'));
        // The cursor is on another column: the sort shown is what's saved.
        press(&mut app, KeyCode::Char('k'));
        let review = InboxSort::default().pick(SortColumn::Review);
        assert_eq!(
            update(&mut app, Msg::Key(ctrl('s'))),
            [Effect::SaveSort(review)]
        );
        assert!(app.inbox.sort_menu.is_none());
        assert_eq!(app.inbox.sort, review);
    }

    #[test]
    fn other_ctrl_keys_in_the_sort_menu_do_nothing() {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('s'));
        for c in ['j', 'q', '1', 'r'] {
            assert_eq!(update(&mut app, Msg::Key(ctrl(c))), []);
        }
        assert!(app.inbox.sort_menu.is_some());
        assert_eq!(app.inbox.sort, InboxSort::default());
    }

    #[test]
    fn a_saved_sort_orders_the_list_from_the_start() {
        let by_number = InboxSort::default()
            .pick(SortColumn::PullRequest)
            .pick(SortColumn::PullRequest);
        let mut app = App::new().with_sort(by_number);
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![pr(1), pr(3), pr(2)])),
            },
        );
        assert_eq!(numbers(&app, 0), [3, 2, 1]);
    }

    #[test]
    fn the_selection_follows_its_pull_request_when_the_order_changes() {
        let mut app = loaded_app(&[1, 2, 3]);
        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('1'));
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(selected_number(&app), Some(2));

        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('1'));
        assert_eq!(numbers(&app, 0), [3, 2, 1]);
        assert_eq!(selected_number(&app), Some(3));

        // A reload comes back in the default order and is sorted again.
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('r'));
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![pr(1), pr(4), pr(2), pr(3)])),
            },
        );
        assert_eq!(numbers(&app, 0), [4, 3, 2, 1]);
        assert_eq!(selected_number(&app), Some(2));
    }

    #[test]
    fn every_tab_shares_the_sort() {
        let mut app = loaded_app(&[1, 2]);
        for _ in 0..2 {
            press(&mut app, KeyCode::Char('s'));
            press(&mut app, KeyCode::Char('1'));
        }
        press(&mut app, KeyCode::Tab);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::Involved,
                result: Ok(page(vec![pr(5), pr(7), pr(6)])),
            },
        );
        assert_eq!(numbers(&app, 1), [7, 6, 5]);
        assert_eq!(numbers(&app, 0), [2, 1]);
    }
}
