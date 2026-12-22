//! The Files tab's keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::pull_request::PullRequestScreen;

pub(crate) fn on_key(screen: &mut PullRequestScreen, key: KeyEvent) {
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
        KeyCode::Char('/') => screen.start_diff_search(),
        // While a search is on, n and N go through what it found; ] still
        // goes to the next file.
        KeyCode::Char('n') if screen.files.search.is_some() => {
            screen.step_diff_search(true);
        }
        KeyCode::Char('N') if screen.files.search.is_some() => {
            screen.step_diff_search(false);
        }
        KeyCode::Char('n') | KeyCode::Char(']') => screen.next_file(),
        KeyCode::Char('p') | KeyCode::Char('[') => screen.previous_file(),
        KeyCode::Char('f') => screen.files.show_list = !screen.files.show_list,
        KeyCode::Char('h') => screen.files.show_comments = !screen.files.show_comments,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::tui::fixtures::{self, files_app, pr_screen, press};
    use crate::tui::msg::Msg;
    use crate::tui::update::update;

    use super::*;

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
    fn h_hides_and_shows_comments() {
        let mut app = files_app();
        assert!(pr_screen(&mut app).files.show_comments);
        press(&mut app, KeyCode::Char('h'));
        assert!(!pr_screen(&mut app).files.show_comments);
        press(&mut app, KeyCode::Char('h'));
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
