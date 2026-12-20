//! The reducer: decides what a message changes and which effects follow.
//! No I/O happens here, so every key binding can be unit-tested.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use revu_pull_requests::domain::SortColumn;

use super::msg::{Effect, Msg};
use super::state::{App, PullRequestScreen, PullRequestTab, Screen, Status};

const PAGE: isize = 10;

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
        on_sort_menu_key(app, key.code);
        return Vec::new();
    }
    if key.code == KeyCode::Char('?') {
        app.show_help = true;
        return Vec::new();
    }
    match &mut app.screen {
        Screen::Inbox => on_inbox_key(app, key),
        Screen::PullRequest(screen) => match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                app.screen = Screen::Inbox;
                Vec::new()
            }
            _ => on_pull_request_key(screen, key),
        },
    }
}

fn on_inbox_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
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
        KeyCode::Char('o') => {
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
fn on_sort_menu_key(app: &mut App, code: KeyCode) {
    let inbox = &mut app.inbox;
    let Some(menu) = &mut inbox.sort_menu else {
        return;
    };
    match code {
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
}

fn on_pull_request_key(screen: &mut PullRequestScreen, key: KeyEvent) -> Vec<Effect> {
    match key.code {
        KeyCode::Char('r') => return screen.reload(),
        KeyCode::Char('o') => return vec![Effect::OpenUrl(screen.url.clone())],
        KeyCode::Char('1') => screen.tab = PullRequestTab::Summary,
        KeyCode::Char('2') => screen.tab = PullRequestTab::Files,
        KeyCode::Tab | KeyCode::BackTab => {
            screen.tab = match screen.tab {
                PullRequestTab::Summary => PullRequestTab::Files,
                PullRequestTab::Files => PullRequestTab::Summary,
            };
        }
        _ => match screen.tab {
            PullRequestTab::Summary => on_summary_key(screen, key.code),
            PullRequestTab::Files => on_files_key(screen, key),
        },
    }
    Vec::new()
}

fn on_summary_key(screen: &mut PullRequestScreen, code: KeyCode) {
    match code {
        KeyCode::Char('j') | KeyCode::Down => screen.scroll_by(1),
        KeyCode::Char('k') | KeyCode::Up => screen.scroll_by(-1),
        KeyCode::PageDown | KeyCode::Char(' ') => screen.scroll_by(PAGE),
        KeyCode::PageUp => screen.scroll_by(-PAGE),
        KeyCode::Char('g') | KeyCode::Home => screen.scroll = 0,
        KeyCode::Char('G') | KeyCode::End => screen.scroll_to_end(),
        _ => {}
    }
}

fn on_files_key(screen: &mut PullRequestScreen, key: KeyEvent) {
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
    use revu_kernel::{PullRequestRef, WebUrl};
    use revu_pull_requests::domain::{InboxFilter, InboxPage, InboxSort, PullRequestSummary};

    use super::*;
    use crate::tui::fixtures;
    use crate::tui::state::{LoadState, PullRequestTab};

    fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
        update(app, Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
    }

    fn pr(number: u64) -> PullRequestSummary {
        let id = PullRequestRef::new("o/r".parse().unwrap(), number).unwrap();
        let url = WebUrl::pull_request("github.com", &id).unwrap();
        PullRequestSummary {
            id,
            url,
            title: format!("PR {number}"),
            author: "octocat".into(),
            is_draft: false,
            // The same for all, so the default order is by number.
            updated_at: "2026-12-01T10:00:00Z".parse().unwrap(),
            additions: 1,
            deletions: 1,
            review_decision: None,
            ci: None,
        }
    }

    fn page(pull_requests: Vec<PullRequestSummary>) -> InboxPage {
        InboxPage {
            total_matches: pull_requests.len(),
            pull_requests,
            warnings: Vec::new(),
        }
    }

    fn loaded_app(numbers: &[u64]) -> App {
        let mut app = App::new();
        app.start();
        let items = numbers.iter().copied().map(pr).collect();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(items)),
            },
        );
        app
    }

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
    fn switching_tabs_loads_each_tab_once() {
        let mut app = loaded_app(&[1]);
        assert_eq!(
            press(&mut app, KeyCode::Tab),
            [Effect::LoadInbox(InboxFilter::Involved)]
        );
        assert_eq!(app.inbox.active, 1);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::Involved,
                result: Ok(page(vec![])),
            },
        );

        assert_eq!(press(&mut app, KeyCode::BackTab), []);
        assert_eq!(press(&mut app, KeyCode::Tab), []);
        assert_eq!(
            press(&mut app, KeyCode::Char('3')),
            [Effect::LoadInbox(InboxFilter::Authored)]
        );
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
    fn o_opens_the_selected_pull_request() {
        let mut app = loaded_app(&[7, 8]);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            press(&mut app, KeyCode::Char('o')),
            [Effect::OpenUrl(
                WebUrl::parse("https://github.com/o/r/pull/8", "github.com").unwrap()
            )]
        );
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

    fn open_pr(numbers: &[u64]) -> App {
        let mut app = loaded_app(numbers);
        press(&mut app, KeyCode::Enter);
        app
    }

    fn pr_screen(app: &mut App) -> &mut PullRequestScreen {
        match &mut app.screen {
            Screen::PullRequest(screen) => screen,
            Screen::Inbox => panic!("no pull request open"),
        }
    }

    fn loaded(app: &mut App, number: u64, result: Result<u64, &str>) {
        update(
            app,
            Msg::PullRequestLoaded {
                id: fixtures::id(number),
                result: result
                    .map(|n| Box::new(fixtures::pull_request(n)))
                    .map_err(str::to_owned),
            },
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

    #[test]
    fn q_and_esc_go_back_to_the_inbox_as_it_was() {
        for key in [KeyCode::Char('q'), KeyCode::Esc] {
            let mut app = open_pr(&[1, 2]);
            press(&mut app, key);
            assert!(matches!(app.screen, Screen::Inbox));
            assert!(!app.should_quit);
            assert_eq!(app.inbox.active().items().len(), 2);
        }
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
    fn scrolling_stays_within_the_content() {
        let mut app = open_pr(&[1]);
        pr_screen(&mut app).max_scroll.set(15);
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(pr_screen(&mut app).scroll, 0);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::PageDown);
        assert_eq!(pr_screen(&mut app).scroll, 11);
        press(&mut app, KeyCode::PageDown);
        assert_eq!(pr_screen(&mut app).scroll, 15);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(pr_screen(&mut app).scroll, 0);
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(pr_screen(&mut app).scroll, 15);
    }

    #[test]
    fn o_opens_the_open_pull_request() {
        let mut app = open_pr(&[7]);
        assert_eq!(
            press(&mut app, KeyCode::Char('o')),
            [Effect::OpenUrl(
                WebUrl::parse("https://github.com/o/r/pull/7", "github.com").unwrap()
            )]
        );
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

    /// The inbox with one row whose id matches `fixtures::id(number)`.
    fn loaded_inbox_with(number: u64) -> App {
        let mut app = App::new();
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![fixtures::summary(number)])),
            },
        );
        app
    }

    /// PR #42 open on its Files tab, loaded with three files.
    fn files_app() -> App {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Enter);
        update(
            &mut app,
            Msg::PullRequestLoaded {
                id: fixtures::id(42),
                result: Ok(Box::new(fixtures::with_files(42))),
            },
        );
        press(&mut app, KeyCode::Char('2'));
        app
    }

    #[test]
    fn tabs_switch_with_tab_and_numbers() {
        let mut app = open_pr(&[1]);
        assert_eq!(pr_screen(&mut app).tab, PullRequestTab::Summary);
        press(&mut app, KeyCode::Tab);
        assert_eq!(pr_screen(&mut app).tab, PullRequestTab::Files);
        press(&mut app, KeyCode::BackTab);
        assert_eq!(pr_screen(&mut app).tab, PullRequestTab::Summary);
        press(&mut app, KeyCode::Char('2'));
        assert_eq!(pr_screen(&mut app).tab, PullRequestTab::Files);
        press(&mut app, KeyCode::Char('1'));
        assert_eq!(pr_screen(&mut app).tab, PullRequestTab::Summary);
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
