//! The pull request screen's keys: tabs, and the Summary's own.

use crossterm::event::{KeyCode, KeyEvent};

use super::{PullRequestScreen, PullRequestTab, files};
use crate::tui::compose::Compose;
use crate::tui::msg::Effect;
use crate::tui::update::{PAGE, link_and_title};

pub(crate) fn on_key(screen: &mut PullRequestScreen, key: KeyEvent) -> Vec<Effect> {
    match key.code {
        KeyCode::Char('r') => return screen.reload(),
        KeyCode::Char('O') => return vec![Effect::OpenUrl(screen.url.clone())],
        KeyCode::Char('y') => {
            let title = screen
                .pull_request
                .as_ref()
                .map_or(screen.title.as_str(), |pr| pr.details.title.as_str());
            return vec![Effect::Copy(link_and_title(&screen.url, title))];
        }
        // A kept comment comes back as it was: text, questions and all.
        KeyCode::Char('C') => match &mut screen.compose {
            Some(compose) => compose.open = true,
            None => screen.compose = Some(Compose::new(screen.id.clone())),
        },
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
            PullRequestTab::Files => files::on_key(screen, key),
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
        KeyCode::Char('/') => screen.start_summary_search(),
        KeyCode::Char('n') if screen.summary_search.is_some() => screen.step_summary_search(true),
        KeyCode::Char('N') if screen.summary_search.is_some() => {
            screen.step_summary_search(false);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::tui::app::{App, Screen};
    use revu_kernel::WebUrl;

    use crate::tui::fixtures::{self, open_pr, pr_screen, press};

    use super::*;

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
    fn shift_o_opens_the_pull_request_in_the_browser() {
        let mut app = open_pr(&[7]);
        assert_eq!(press(&mut app, KeyCode::Char('o')), [], "o is the list's");
        assert_eq!(
            press(&mut app, KeyCode::Char('O')),
            [Effect::OpenUrl(
                WebUrl::parse("https://github.com/o/r/pull/7", "github.com").unwrap()
            )]
        );
    }

    #[test]
    fn y_copies_the_link_and_title_on_both_tabs() {
        let mut app = open_pr(&[7]);
        let copy = [Effect::Copy("https://github.com/o/r/pull/7 - PR 7".into())];
        assert_eq!(press(&mut app, KeyCode::Char('y')), copy);
        press(&mut app, KeyCode::Char('2'));
        assert_eq!(press(&mut app, KeyCode::Char('y')), copy);
    }

    #[test]
    fn y_uses_the_loaded_title_and_the_link_alone_before_it() {
        let mut app = App::new();
        let (id, url) = (
            fixtures::id(42),
            WebUrl::pull_request("github.com", &fixtures::id(42)).unwrap(),
        );
        app.open(id, url);
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            [Effect::Copy("https://github.com/acme/api/pull/42".into())]
        );
        fixtures::loaded(&mut app, 42, Ok(42));
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            [Effect::Copy(
                "https://github.com/acme/api/pull/42 - Add per-token rate limiting".into()
            )]
        );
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
}
