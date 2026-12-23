//! The repo menu: a popup over the PR list to pick the repositories every
//! tab shows, and the filter it sets.

use std::collections::{BTreeMap, BTreeSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Paragraph};
use revu_kernel::RepoName;

use super::Inbox;
use crate::tui::app::{App, Status};
use crate::tui::msg::Effect;
use crate::tui::update::PAGE;
use crate::tui::view::{ACCENT, centered};

/// Which repositories every tab shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RepoFilter {
    #[default]
    All,
    /// Every repository but these. Never empty.
    Hidden(BTreeSet<RepoName>),
    /// This one only.
    Only(RepoName),
}

impl RepoFilter {
    pub fn is_on(&self) -> bool {
        !matches!(self, Self::All)
    }

    pub fn keeps(&self, repo: &RepoName) -> bool {
        match self {
            Self::All => true,
            Self::Hidden(hidden) => !hidden.contains(repo),
            Self::Only(only) => only == repo,
        }
    }

    /// For the list's title, when on.
    pub fn label(&self) -> Option<String> {
        match self {
            Self::All => None,
            Self::Hidden(hidden) if hidden.len() == 1 => Some("1 repo hidden".to_owned()),
            Self::Hidden(hidden) => Some(format!("{} repos hidden", hidden.len())),
            Self::Only(repo) => Some(format!("only {repo}")),
        }
    }

    /// Show `repo` if hidden, hide it if shown. `listed` is every repository in the menu.
    fn toggle(&mut self, repo: &RepoName, listed: &[(RepoName, usize)]) {
        let mut hidden = match self {
            Self::All => BTreeSet::new(),
            Self::Hidden(hidden) => std::mem::take(hidden),
            Self::Only(only) => {
                let only: &RepoName = only;
                listed
                    .iter()
                    .map(|(name, _)| name)
                    .filter(|name| *name != only)
                    .cloned()
                    .collect()
            }
        };
        if !hidden.remove(repo) {
            hidden.insert(repo.clone());
        }
        *self = if hidden.is_empty() {
            Self::All
        } else {
            Self::Hidden(hidden)
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoMenu {
    /// The repositories to pick from, A to Z, each with how many pull requests the active tab has of it.
    pub entries: Vec<(RepoName, usize)>,
    pub cursor: usize,
}

impl RepoMenu {
    fn repo(&self) -> &RepoName {
        &self.entries[self.cursor].0
    }

    /// Move the cursor by `delta`, staying within the menu.
    fn move_cursor(&mut self, delta: isize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(self.entries.len() - 1);
    }
}

impl Inbox {
    /// Open the repo menu on the active tab's repositories. False if there are none.
    pub fn open_repo_menu(&mut self) -> bool {
        let tab = self.active();
        let mut counts: BTreeMap<RepoName, usize> = BTreeMap::new();
        for pr in tab.items() {
            *counts.entry(pr.id.repo().clone()).or_default() += 1;
        }
        // A repository the filter names stays listed, to show it again.
        match &self.repos {
            RepoFilter::All => {}
            RepoFilter::Hidden(hidden) => {
                for repo in hidden {
                    counts.entry(repo.clone()).or_default();
                }
            }
            RepoFilter::Only(repo) => {
                counts.entry(repo.clone()).or_default();
            }
        }
        if counts.is_empty() {
            return false;
        }
        let entries: Vec<(RepoName, usize)> = counts.into_iter().collect();
        let selected = tab.selected_item().map(|pr| pr.id.repo());
        let cursor = selected
            .and_then(|repo| entries.iter().position(|(name, _)| name == repo))
            .unwrap_or(0);
        self.repo_menu = Some(RepoMenu { entries, cursor });
        true
    }
}

/// The repo menu takes every key while it's open.
pub(crate) fn on_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let inbox = &mut app.inbox;
    let Some(menu) = &mut inbox.repo_menu else {
        return Vec::new();
    };
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return Vec::new();
    }
    let last = menu.entries.len() - 1;
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => menu.move_cursor(1),
        KeyCode::Char('k') | KeyCode::Up => menu.move_cursor(-1),
        KeyCode::PageDown => menu.move_cursor(PAGE),
        KeyCode::PageUp => menu.move_cursor(-PAGE),
        KeyCode::Char('g') | KeyCode::Home => menu.cursor = 0,
        KeyCode::Char('G') | KeyCode::End => menu.cursor = last,
        KeyCode::Char(' ') => {
            let repo = menu.repo().clone();
            inbox.repos.toggle(&repo, &menu.entries);
            inbox.refilter();
        }
        KeyCode::Enter => {
            let repo = menu.repo().clone();
            inbox.repo_menu = None;
            inbox.repos = RepoFilter::Only(repo.clone());
            inbox.refilter();
            app.status = Some(Status::info(format!("Showing only {repo}: f changes it.")));
        }
        KeyCode::Char('a') => {
            inbox.repo_menu = None;
            inbox.repos = RepoFilter::All;
            inbox.refilter();
            app.status = Some(Status::info("Showing every repository."));
        }
        KeyCode::Esc | KeyCode::Char('f' | 'q') => inbox.repo_menu = None,
        _ => {}
    }
    Vec::new()
}

pub fn draw(frame: &mut Frame, menu: &RepoMenu, filter: &RepoFilter) {
    let visible = menu
        .entries
        .len()
        .min(usize::from(frame.area().height.saturating_sub(6)))
        .max(1);
    let width = frame.area().width.min(60);
    let area = centered(frame.area(), width, visible as u16 + 2);
    let digits = menu
        .entries
        .iter()
        .map(|(_, count)| count.to_string().len())
        .max()
        .unwrap_or(1);
    // Scroll so the cursor's row is in view.
    let offset = if menu.cursor >= visible {
        menu.cursor + 1 - visible
    } else {
        0
    };
    let lines: Vec<Line> = menu
        .entries
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .map(|(i, (repo, count))| {
            let shown = filter.keeps(repo);
            let mark = if shown { "[x]" } else { "[ ]" };
            let line = Line::from(format!(" {mark} {count:>digits$}  {repo}"));
            let line = if shown { line } else { line.dark_gray() };
            if i == menu.cursor {
                line.style(Style::new().bg(Color::DarkGray).bold())
            } else {
                line
            }
        })
        .collect();
    let block = Block::bordered()
        .title(" Repositories ")
        .title_bottom(
            Line::from(" Space hide/show · Enter only this · a all · Esc ").right_aligned(),
        )
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyCode;
    use jiff::{SignedDuration, Timestamp};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use revu_pull_requests::domain::{InboxFilter, InboxSort};

    use super::*;
    use crate::tui::fixtures::{page, pr_in, press, repos_app};
    use crate::tui::msg::Msg;
    use crate::tui::update::update;
    use crate::tui::view::draw;

    fn repo(name: &str) -> RepoName {
        name.parse().unwrap()
    }

    fn menu(app: &App) -> &RepoMenu {
        app.inbox.repo_menu.as_ref().expect("the menu is open")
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

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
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
    fn f_lists_the_repositories_with_their_counts_and_starts_on_the_selected_one() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.inbox.active().selected_item().unwrap().id.number(), 3);
        assert_eq!(press(&mut app, KeyCode::Char('f')), []);
        assert_eq!(
            menu(&app).entries,
            [
                (repo("acme/api"), 2),
                (repo("acme/web"), 1),
                (repo("zeta/cli"), 1),
            ]
        );
        assert_eq!(menu(&app).cursor, 1);
    }

    #[test]
    fn space_hides_a_repository_and_again_shows_it() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            app.inbox.repos,
            RepoFilter::Hidden(BTreeSet::from([repo("acme/api")]))
        );
        assert_eq!(numbers(&app), [3, 4]);
        assert!(app.inbox.repo_menu.is_some(), "still open");

        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.inbox.repos, RepoFilter::All);
        assert_eq!(numbers(&app), [1, 2, 3, 4]);
    }

    #[test]
    fn enter_shows_only_that_repository_and_closes_the_menu() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        assert!(app.inbox.repo_menu.is_none());
        assert_eq!(app.inbox.repos, RepoFilter::Only(repo("acme/web")));
        assert_eq!(numbers(&app), [3]);
        assert_eq!(
            app.status.as_ref().unwrap().text,
            "Showing only acme/web: f changes it."
        );
    }

    #[test]
    fn a_shows_every_repository_again() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(press(&mut app, KeyCode::Char('a')), []);
        assert!(app.inbox.repo_menu.is_none());
        assert_eq!(app.inbox.repos, RepoFilter::All);
        assert_eq!(numbers(&app), [1, 2, 3, 4]);
        assert_eq!(
            app.status.as_ref().unwrap().text,
            "Showing every repository."
        );
    }

    #[test]
    fn under_only_space_on_another_repository_shows_it_too() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(numbers(&app), [1, 2]);

        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            app.inbox.repos,
            RepoFilter::Hidden(BTreeSet::from([repo("zeta/cli")]))
        );
        assert_eq!(numbers(&app), [1, 2, 3]);
    }

    #[test]
    fn the_filter_holds_through_a_reload_and_on_another_tab() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Esc);
        assert_eq!(numbers(&app), [1, 2, 4]);

        press(&mut app, KeyCode::Char('r'));
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![
                    pr_in("acme/api", 1),
                    pr_in("acme/api", 2),
                    pr_in("acme/web", 3),
                    pr_in("zeta/cli", 4),
                    pr_in("acme/web", 5),
                    pr_in("acme/api", 6),
                ])),
            },
        );
        assert_eq!(numbers(&app), [1, 2, 4, 6]);

        press(&mut app, KeyCode::Tab);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::Involved,
                result: Ok(page(vec![
                    pr_in("acme/api", 9),
                    pr_in("acme/web", 11),
                    pr_in("zeta/cli", 10),
                ])),
            },
        );
        assert_eq!(numbers(&app), [9, 10], "the other tab too");

        press(&mut app, KeyCode::Tab);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::Authored,
                result: Ok(page(vec![pr_in("acme/api", 12)])),
            },
        );
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(
            menu(&app).entries,
            [(repo("acme/api"), 1), (repo("acme/web"), 0)],
            "a hidden repository with no pull request here is still listed"
        );
    }

    #[test]
    fn the_repository_search_and_recent_filters_all_have_to_match() {
        let mut app = App::new();
        app.start();
        let now = Timestamp::now();
        let mut items = vec![
            pr_in("acme/api", 1),
            pr_in("acme/web", 2),
            pr_in("acme/api", 3),
            pr_in("acme/api", 4),
        ];
        items[0].title = "Move to gRPC".into();
        items[1].title = "Move to gRPC".into();
        items[2].title = "Move to gRPC, old".into();
        items[3].title = "Fix the cache".into();
        for item in &mut items {
            item.updated_at = now - SignedDuration::from_hours(24);
        }
        items[2].updated_at = now - SignedDuration::from_hours(24 * 20);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(items)),
            },
        );
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('R'));
        assert_eq!(numbers(&app), [1, 4]);

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "grpc");
        press(&mut app, KeyCode::Enter);
        assert_eq!(numbers(&app), [1]);

        press(&mut app, KeyCode::Esc);
        assert!(app.inbox.search.is_none());
        assert_eq!(
            numbers(&app),
            [1, 4],
            "the repository and recent still hold"
        );
    }

    #[test]
    fn the_menu_takes_every_key_and_each_close_keeps_the_filter() {
        let mut app = repos_app();
        for close in [KeyCode::Esc, KeyCode::Char('f'), KeyCode::Char('q')] {
            press(&mut app, KeyCode::Char('f'));
            for code in [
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
            assert!(app.inbox.sort_menu.is_none());
            assert!(app.inbox.open_box.is_none());
            assert!(app.inbox.search.is_none());
            assert!(!app.inbox.recent);
            assert!(app.inbox.auto_refresh, "p doesn't pause the refresh");
            assert_eq!(app.inbox.active, 0);
            assert_eq!(app.inbox.repos, RepoFilter::All);
            assert!(
                app.inbox.repo_menu.is_some(),
                "{close:?} is not yet pressed"
            );

            press(&mut app, close);
            assert!(app.inbox.repo_menu.is_none(), "{close:?} closes");
            assert_eq!(app.inbox.repos, RepoFilter::All);
            assert!(!app.should_quit, "{close:?} doesn't quit");
        }

        press(&mut app, KeyCode::Char('f'));
        let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        assert_eq!(update(&mut app, Msg::Key(ctrl_s)), []);
        assert!(app.inbox.repo_menu.is_some());
        assert_eq!(app.inbox.sort, InboxSort::default());
    }

    #[test]
    fn f_with_nothing_loaded_says_so_and_opens_no_menu() {
        let mut app = App::new();
        app.start();
        assert_eq!(press(&mut app, KeyCode::Char('f')), []);
        assert!(app.inbox.repo_menu.is_none());
        assert_eq!(
            app.status.as_ref().unwrap().text,
            "Nothing loaded here yet: no repositories to pick from."
        );
    }

    #[test]
    fn the_cursor_stays_within_the_list() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        let cursor = |app: &App| menu(app).cursor;
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(cursor(&app), 0);
        press(&mut app, KeyCode::PageUp);
        assert_eq!(cursor(&app), 0);
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(cursor(&app), 2);
        press(&mut app, KeyCode::PageDown);
        assert_eq!(cursor(&app), 2);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(cursor(&app), 0);
        press(&mut app, KeyCode::End);
        assert_eq!(cursor(&app), 2);
        press(&mut app, KeyCode::Home);
        assert_eq!(cursor(&app), 0);
    }

    #[test]
    fn a_filter_from_the_last_run_narrows_the_first_load() {
        let saved = RepoFilter::Hidden(BTreeSet::from([repo("acme/web")]));
        let mut app = App::new().with_repos(saved.clone());
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![
                    pr_in("acme/api", 1),
                    pr_in("acme/api", 2),
                    pr_in("acme/web", 3),
                    pr_in("zeta/cli", 4),
                ])),
            },
        );
        assert_eq!(app.inbox.repos, saved);
        assert_eq!(numbers(&app), [1, 2, 4]);
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(
            menu(&app).entries,
            [
                (repo("acme/api"), 2),
                (repo("acme/web"), 1),
                (repo("zeta/cli"), 1),
            ]
        );
    }

    #[test]
    fn the_menu_lists_each_repository_with_its_count_and_state() {
        let mut app = repos_app();
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char(' '));
        let screen = render(&app, 120, 20);
        for expected in [
            " Repositories ",
            " [ ] 2  acme/api",
            " [x] 1  acme/web",
            " [x] 1  zeta/cli",
            "Space hide/show · Enter only this · a all · Esc",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in:\n{screen}"
            );
        }
    }

    #[test]
    fn a_long_list_scrolls_to_the_cursor() {
        let mut app = App::new();
        app.start();
        let items = (0..15)
            .map(|n| pr_in(&format!("acme/repo{n:02}"), n + 1))
            .collect();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(items)),
            },
        );
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Char('G'));
        let screen = render(&app, 60, 12);
        assert!(screen.contains(" [x] 1  acme/repo14"), "{screen}");
        assert!(!screen.contains(" [x] 1  acme/repo00"), "{screen}");
    }
}
