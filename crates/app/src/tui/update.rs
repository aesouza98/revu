//! The reducer: decides what a message changes and which effects follow.
//! No I/O happens here, so every key binding can be unit-tested.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{App, Screen, Status};
use super::msg::{Effect, Msg};
use super::pull_request::PullRequestScreen;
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

pub(crate) fn on_files_key(screen: &mut PullRequestScreen, key: KeyEvent) {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let half = screen.half_page();
    let page = isize::try_from(screen.page_rows()).unwrap_or(1);
    match key.code {
        KeyCode::Char('d') if control => screen.scroll(half),
        KeyCode::Char('u') if control => screen.scroll(-half),
        KeyCode::Char('j') | KeyCode::Down => screen.line_down(),
        KeyCode::Char('k') | KeyCode::Up => screen.line_up(),
        KeyCode::PageDown | KeyCode::Char(' ') => screen.scroll(page),
        KeyCode::PageUp => screen.scroll(-page),
        _ => {
            // Every other key brings the view back to the cursor.
            screen.files.free = false;
            on_other_files_key(screen, key.code);
        }
    }
}

fn on_other_files_key(screen: &mut PullRequestScreen, code: KeyCode) {
    match code {
        KeyCode::Char('g') | KeyCode::Home => screen.files.cursor = 0,
        KeyCode::Char('G') | KeyCode::End => screen.cursor_to_end(),
        KeyCode::Char('n') | KeyCode::Char(']') => screen.next_file(),
        KeyCode::Char('p') | KeyCode::Char('[') => screen.previous_file(),
        KeyCode::Char('f') => screen.files.show_list = !screen.files.show_list,
        KeyCode::Char('c') => screen.files.show_comments = !screen.files.show_comments,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyEvent;
    use revu_pull_requests::domain::InboxFilter;

    use super::*;
    use crate::tui::app::LoadState;
    use crate::tui::fixtures::{
        self, files_app, loaded, loaded_app, loaded_inbox_with, page, pr, pr_screen, press,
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

    #[test]
    fn the_line_cursor_stays_within_the_diff() {
        // The patch has 2 hunk headers and 8 lines: rows 0 to 9.
        let mut app = files_app();
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(pr_screen(&mut app).files.cursor, 0);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(pr_screen(&mut app).files.cursor, 2);
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(pr_screen(&mut app).files.cursor, 9);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(pr_screen(&mut app).files.cursor, 9);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(pr_screen(&mut app).files.cursor, 0);

        pr_screen(&mut app).files.height.set(8);
        update(
            &mut app,
            Msg::Key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
        );
        assert_eq!(pr_screen(&mut app).files.cursor, 4, "half of 8 rows");
        update(
            &mut app,
            Msg::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)),
        );
        assert_eq!(pr_screen(&mut app).files.cursor, 0);
    }

    #[test]
    fn changing_file_starts_at_its_top_and_stays_within_the_list() {
        let mut app = files_app();
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('n'));
        let files = &pr_screen(&mut app).files;
        assert_eq!((files.selected, files.cursor), (1, 0));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            pr_screen(&mut app).files.cursor,
            0,
            "a file without a diff has no lines"
        );
        press(&mut app, KeyCode::Char(']'));
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(pr_screen(&mut app).files.selected, 2);
        press(&mut app, KeyCode::Char('p'));
        press(&mut app, KeyCode::Char('['));
        press(&mut app, KeyCode::Char('p'));
        assert_eq!(pr_screen(&mut app).files.selected, 0);
    }

    #[test]
    fn c_hides_and_shows_comments() {
        let mut app = files_app();
        assert!(pr_screen(&mut app).files.show_comments);
        press(&mut app, KeyCode::Char('c'));
        assert!(!pr_screen(&mut app).files.show_comments);
        press(&mut app, KeyCode::Char('c'));
        assert!(pr_screen(&mut app).files.show_comments);
    }

    #[test]
    fn f_hides_and_shows_the_file_list() {
        let mut app = files_app();
        assert!(pr_screen(&mut app).files.show_list);
        press(&mut app, KeyCode::Char('f'));
        assert!(!pr_screen(&mut app).files.show_list);
        press(&mut app, KeyCode::Char('f'));
        assert!(pr_screen(&mut app).files.show_list);
    }

    #[test]
    fn a_refresh_stays_on_the_same_file_and_line() {
        let mut app = files_app();
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('r'));
        // A new commit adds a file before the one on screen.
        let mut moved = fixtures::with_files(42);
        moved.files.insert(
            0,
            fixtures::file(
                "aaa.rs",
                revu_pull_requests::domain::FileStatus::Added,
                revu_pull_requests::domain::FileDiff::Unavailable,
            ),
        );
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(moved)),
            },
        );
        let screen = pr_screen(&mut app);
        assert_eq!(screen.selected_file().unwrap().path, "src/limits.rs");
        assert_eq!(screen.files.cursor, 2);
    }

    #[test]
    fn a_refresh_with_fewer_files_keeps_the_selection_valid() {
        let mut app = files_app();
        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Char('r'));
        let mut smaller = fixtures::with_files(42);
        smaller.files.truncate(1);
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(smaller)),
            },
        );
        let screen = pr_screen(&mut app);
        assert_eq!(screen.files.selected, 0);
        assert!(screen.selected_file().is_some());
        assert_eq!(screen.files.cursor, 0, "a different file starts at its top");
    }
}
