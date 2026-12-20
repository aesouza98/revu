//! The reducer: decides what a message changes and which effects follow.
//! No I/O happens here, so every key binding can be unit-tested.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{App, Screen, Status};
use super::msg::{Effect, Msg};
use super::{inbox, pull_request};

/// Rows a page key moves in lists and the Summary.
pub(crate) const PAGE: isize = 10;

pub fn update(app: &mut App, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Tick => {
            app.spinner = app.spinner.wrapping_add(1);
            Vec::new()
        }
        Msg::Key(key) => on_key(app, key),
        Msg::InboxLoaded { filter, result } => {
            app.inbox.receive(filter, result);
            Vec::new()
        }
        Msg::PullRequestLoaded { id, result } => {
            // A late answer for a pull request no longer on screen is dropped.
            if let Screen::PullRequest(screen) = &mut app.screen
                && screen.id == id
                && let Some(error) = screen.receive(result)
            {
                app.status = Some(Status::error(format!("Could not refresh: {error}")));
            }
            Vec::new()
        }
        Msg::EffectFailed(error) => {
            app.status = Some(Status::error(error));
            Vec::new()
        }
    }
}

fn on_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return Vec::new();
    }
    if app.show_help {
        app.show_help = false;
        return Vec::new();
    }
    app.status = None;
    if matches!(app.screen, Screen::Inbox) && app.inbox.sort_menu.is_some() {
        inbox::on_sort_menu_key(app, key.code);
        return Vec::new();
    }
    if key.code == KeyCode::Char('?') {
        app.show_help = true;
        return Vec::new();
    }
    match &mut app.screen {
        Screen::Inbox => inbox::on_key(app, key),
        Screen::PullRequest(screen) => match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                app.screen = Screen::Inbox;
                Vec::new()
            }
            _ => pull_request::on_key(screen, key),
        },
    }
}

#[cfg(test)]
mod tests {
    use revu_pull_requests::domain::InboxFilter;

    use super::*;
    use crate::tui::app::LoadState;
    use crate::tui::fixtures::{
        self, loaded, loaded_app, loaded_inbox_with, page, pr, pr_screen, press,
    };

    #[test]
    fn startup_loads_only_the_first_tab() {
        let mut app = App::new();
        assert_eq!(
            app.start(),
            [Effect::LoadInbox(InboxFilter::ReviewRequested)]
        );
        assert_eq!(app.inbox.active().load, LoadState::Loading);
        assert_eq!(app.inbox.tabs[1].load, LoadState::NotLoaded);
    }

    #[test]
    fn starting_on_a_pull_request_loads_the_list_behind_it() {
        let mut app = App::new();
        let (id, url) = (pr(7).id, pr(7).url);
        assert_eq!(
            app.open(id.clone(), url.clone()),
            [Effect::LoadPullRequest(id.clone())]
        );
        assert_eq!(
            app.start(),
            [Effect::LoadInbox(InboxFilter::ReviewRequested)]
        );
        assert!(matches!(&app.screen, Screen::PullRequest(s) if s.id == id));
        assert_eq!(press(&mut app, KeyCode::Char('o')), [Effect::OpenUrl(url)]);

        // The list arriving doesn't take over; `q` goes back to it.
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![pr(1)])),
            },
        );
        assert!(matches!(app.screen, Screen::PullRequest(_)));
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.screen, Screen::Inbox) && !app.should_quit);
        assert_eq!(app.inbox.active().load, LoadState::Loaded);
    }

    #[test]
    fn with_favourites_revu_opens_on_them_and_the_numbers_follow() {
        let mut filters = vec![InboxFilter::Favourites];
        filters.extend(InboxFilter::ALL);
        let mut app = App::with_filters(filters);
        assert_eq!(app.start(), [Effect::LoadInbox(InboxFilter::Favourites)]);
        assert_eq!(
            press(&mut app, KeyCode::Char('5')),
            [Effect::LoadInbox(InboxFilter::MyRepos)]
        );
        assert_eq!(
            press(&mut app, KeyCode::Char('2')),
            [Effect::LoadInbox(InboxFilter::ReviewRequested)]
        );
        // No sixth tab.
        assert_eq!(press(&mut app, KeyCode::Char('6')), []);
        assert_eq!(app.inbox.active().filter, InboxFilter::ReviewRequested);
    }

    #[test]
    fn help_closes_on_any_key_without_acting() {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('?'));
        assert!(app.show_help);
        press(&mut app, KeyCode::Char('j'));
        assert!(!app.show_help);
        assert_eq!(app.inbox.active().selected, 0);
    }

    #[test]
    fn q_and_ctrl_c_quit() {
        let mut app = App::new();
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);

        let mut app = App::new();
        app.show_help = true;
        update(
            &mut app,
            Msg::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        );
        assert!(app.should_quit);
    }

    #[test]
    fn a_late_result_for_another_pull_request_is_dropped() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 99, Ok(99));
        assert!(pr_screen(&mut app).pull_request.is_none());

        loaded(&mut app, 42, Ok(42));
        assert_eq!(pr_screen(&mut app).load, LoadState::Loaded);

        press(&mut app, KeyCode::Esc);
        loaded(&mut app, 42, Err("late"));
        assert!(matches!(app.screen, Screen::Inbox));
        assert_eq!(app.status, None);
    }

    #[test]
    fn a_failed_refresh_keeps_the_pull_request_and_says_why() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 42, Ok(42));
        assert_eq!(
            press(&mut app, KeyCode::Char('r')),
            [Effect::LoadPullRequest(fixtures::id(42))]
        );
        assert_eq!(
            press(&mut app, KeyCode::Char('r')),
            [],
            "one load at a time"
        );

        loaded(&mut app, 42, Err("rate limited"));
        assert!(pr_screen(&mut app).pull_request.is_some());
        assert_eq!(
            app.status,
            Some(Status::error("Could not refresh: rate limited"))
        );
    }
}
