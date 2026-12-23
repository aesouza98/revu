//! Changing a pull request: a box that reads GitHub's facts first, then
//! sends the one change once. Marking it ready for review, or a draft
//! again, merging it or closing it.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Paragraph};
use revu_kernel::PullRequestRef;
use revu_pull_requests::domain::{
    ChangeError, ChangeOptions, InboxFilter, MergeMethod, Picked, Refusal,
};

use super::app::{App, Screen, Status};
use super::msg::Effect;
use crate::tui::view::format::plain;
use crate::tui::view::{ACCENT, centered, spinner};

/// What the box changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Draft,
    Merge,
    Close,
}

/// The box for a change, open until the change is sent or dropped.
#[derive(Debug)]
pub struct ChangeBox {
    pub id: PullRequestRef,
    pub kind: ChangeKind,
    pub picked: Picked,
    pub stage: Stage,
}

/// Where the box is: reading GitHub's facts, ready to send, or sending.
#[derive(Debug)]
pub enum Stage {
    Reading,
    /// `cursor` is the merge method the box highlights.
    Ready {
        options: Box<ChangeOptions>,
        cursor: usize,
    },
    Sending,
}

/// Where a pull request is picked: on the My repos tab, or any other.
pub fn picked_on(filter: InboxFilter) -> Picked {
    match filter {
        InboxFilter::MyRepos => Picked::MyRepos,
        _ => Picked::Elsewhere,
    }
}

/// Open the box for `id`, and read GitHub's facts about it.
pub fn start(app: &mut App, id: PullRequestRef, kind: ChangeKind, picked: Picked) -> Vec<Effect> {
    app.change = Some(ChangeBox {
        id: id.clone(),
        kind,
        picked,
        stage: Stage::Reading,
    });
    vec![Effect::LoadChangeOptions(id)]
}

/// Keys while the box is open: it takes every key, and only its own keys
/// do anything.
pub fn on_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let Some(mut change) = app.change.take() else {
        return Vec::new();
    };
    let cancel = matches!(key.code, KeyCode::Esc | KeyCode::Char('q'));
    let mut sent = None;
    match &mut change.stage {
        Stage::Reading if cancel => return Vec::new(),
        Stage::Reading | Stage::Sending => {}
        Stage::Ready { .. } if cancel => return Vec::new(),
        Stage::Ready { options, cursor } => match (change.kind, key.code) {
            (ChangeKind::Draft, KeyCode::Char('W')) => match options.toggle_draft(change.picked) {
                Ok(draft) => sent = Some(Effect::SetDraft(draft)),
                Err(why) => {
                    app.status = Some(Status::error(refused(&change.id, change.kind, why)));
                    return Vec::new();
                }
            },
            (ChangeKind::Merge, KeyCode::Char('j') | KeyCode::Down) => {
                let last = options.methods.len().saturating_sub(1);
                *cursor = (*cursor + 1).min(last);
            }
            (ChangeKind::Merge, KeyCode::Char('k') | KeyCode::Up) => {
                *cursor = cursor.saturating_sub(1);
            }
            (ChangeKind::Merge, KeyCode::Char('M')) => {
                let Some(&method) = options.methods.get(*cursor) else {
                    return Vec::new();
                };
                match options.merge(method, change.picked) {
                    Ok(merge) => sent = Some(Effect::Merge(merge)),
                    Err(why) => {
                        app.status = Some(Status::error(refused(&change.id, change.kind, why)));
                        return Vec::new();
                    }
                }
            }
            (ChangeKind::Close, KeyCode::Char('X')) => match options.close(change.picked) {
                Ok(close) => sent = Some(Effect::Close(close)),
                Err(why) => {
                    app.status = Some(Status::error(refused(&change.id, change.kind, why)));
                    return Vec::new();
                }
            },
            _ => {}
        },
    }
    match sent {
        Some(effect) => {
            change.stage = Stage::Sending;
            app.change = Some(change);
            vec![effect]
        }
        None => {
            app.change = Some(change);
            Vec::new()
        }
    }
}

/// GitHub's facts arrived: offer the change, or close the box with the
/// reason not to.
pub fn options_loaded(
    app: &mut App,
    id: PullRequestRef,
    result: Result<Box<ChangeOptions>, String>,
) {
    let Some(change) = app.change.take() else {
        return;
    };
    if change.id != id || !matches!(change.stage, Stage::Reading) {
        app.change = Some(change);
        return;
    }
    let options = match result {
        Ok(options) => options,
        Err(error) => {
            app.status = Some(Status::error(format!("Could not read {id}: {error}")));
            return;
        }
    };
    let ready = match change.kind {
        ChangeKind::Draft => options.toggle_draft(change.picked).map(|_| 0),
        ChangeKind::Merge => options.can_merge(change.picked).map(|first| {
            options
                .methods
                .iter()
                .position(|&method| method == first)
                .unwrap_or(0)
        }),
        ChangeKind::Close => options.can_close(change.picked).map(|()| 0),
    };
    match ready {
        Ok(cursor) => {
            app.change = Some(ChangeBox {
                stage: Stage::Ready { options, cursor },
                ..change
            });
        }
        Err(why) => app.status = Some(Status::error(refused(&id, change.kind, why))),
    }
}

/// GitHub's answer to a draft-state change. Done: the list shows it at
/// once. Not done: the list keeps what it showed; a pull request that may
/// have changed is reloaded if its screen is shown.
pub fn draft_set(
    app: &mut App,
    id: PullRequestRef,
    to_draft: bool,
    result: Result<(), ChangeError>,
) -> Vec<Effect> {
    if app.change.as_ref().is_some_and(|change| change.id == id) {
        app.change = None;
    }
    match &result {
        Ok(()) => {
            app.inbox.set_draft(&id, to_draft);
            app.status = Some(Status::info(if to_draft {
                format!("{id} is a draft again.")
            } else {
                format!("{id} is ready for review.")
            }));
        }
        Err(error) => {
            app.status = Some(Status::error(format!("{id} not changed: {error}")));
            if !error.may_have_changed() {
                return Vec::new();
            }
        }
    }
    match &mut app.screen {
        Screen::PullRequest(screen) if screen.id == id => screen.reload(),
        _ => Vec::new(),
    }
}

/// GitHub's answer to a merge.
pub fn merged(
    app: &mut App,
    id: PullRequestRef,
    method: MergeMethod,
    result: Result<(), ChangeError>,
) -> Vec<Effect> {
    let status = match &result {
        Ok(()) => Status::info(format!("Merged {id} ({}).", method.name())),
        Err(error) => Status::error(format!("{id} not merged: {error}")),
    };
    finished(app, &id, status, &result)
}

/// GitHub's answer to a close.
pub fn closed(app: &mut App, id: PullRequestRef, result: Result<(), ChangeError>) -> Vec<Effect> {
    let status = match &result {
        Ok(()) => Status::info(format!("Closed {id}.")),
        Err(error) => Status::error(format!("{id} not closed: {error}")),
    };
    finished(app, &id, status, &result)
}

/// Close the box and say how it went. Done: the pull request leaves the
/// list and its screen reloads. Not done, but it may have gone through:
/// only its screen reloads. Otherwise nothing more.
fn finished(
    app: &mut App,
    id: &PullRequestRef,
    status: Status,
    result: &Result<(), ChangeError>,
) -> Vec<Effect> {
    if app.change.as_ref().is_some_and(|change| &change.id == id) {
        app.change = None;
    }
    app.status = Some(status);
    match result {
        Ok(()) => app.inbox.remove(id),
        Err(error) if !error.may_have_changed() => return Vec::new(),
        Err(_) => {}
    }
    match &mut app.screen {
        Screen::PullRequest(screen) if screen.id == *id => screen.reload(),
        _ => Vec::new(),
    }
}

/// Why a change is refused, in the status bar's words.
fn refused(id: &PullRequestRef, kind: ChangeKind, why: Refusal) -> String {
    let verb = match kind {
        ChangeKind::Draft => "changed",
        ChangeKind::Merge => "merged",
        ChangeKind::Close => "closed",
    };
    format!("{id} can't be {verb}: {why}.")
}

/// The box's width, less on a narrow terminal.
const WIDTH: u16 = 60;

/// The box over the screen: what is changed, and how to confirm it.
pub fn draw(frame: &mut Frame, app: &App, change: &ChangeBox) {
    let (body, keys) = content(app, change);
    let width = WIDTH.min(frame.area().width.saturating_sub(4));
    let area = centered(frame.area(), width, body.len() as u16 + 2);
    let title = match change.kind {
        ChangeKind::Draft => format!(" {} ", change.id),
        ChangeKind::Merge => format!(" Merge {} ", change.id),
        ChangeKind::Close => format!(" Close {} ", change.id),
    };
    let block = Block::bordered()
        .title(title)
        .title_bottom(Line::from(keys).right_aligned())
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(body).block(block), area);
}

/// The body lines and the bottom hint.
fn content(app: &App, change: &ChangeBox) -> (Vec<Line<'static>>, &'static str) {
    let (options, cursor) = match &change.stage {
        Stage::Reading => {
            let reading = format!(" {} Reading it from GitHub…", spinner(app));
            return (vec![Line::from(reading)], " Esc cancel ");
        }
        Stage::Sending => {
            let doing = match change.kind {
                ChangeKind::Draft => "Changing",
                ChangeKind::Merge => "Merging",
                ChangeKind::Close => "Closing",
            };
            return (vec![Line::from(format!(" {} {doing}…", spinner(app)))], "");
        }
        Stage::Ready { options, cursor } => (options, *cursor),
    };
    let mut lines = vec![Line::from(format!(" “{}”", plain(&options.title)))];
    match change.kind {
        ChangeKind::Draft => {
            let sentence = if options.is_draft {
                "Marks it ready for review."
            } else {
                "Converts it back to a draft."
            };
            lines.push(Line::from(format!(" {sentence}")));
            (lines, " W confirm · Esc cancel ")
        }
        ChangeKind::Merge => {
            lines.push(Line::from(format!(" into {}", plain(&options.base_branch))));
            if let Some(note) = options.readiness.note() {
                lines.push(Line::from(format!(" ⚠ {note}")).yellow());
            }
            lines.push(Line::default());
            for (i, method) in options.methods.iter().enumerate() {
                let line = Line::from(format!(" {}", method.label()));
                lines.push(if i == cursor {
                    line.style(Style::new().bg(Color::DarkGray).bold())
                } else {
                    line
                });
            }
            (lines, " M merge · j/k method · Esc cancel ")
        }
        ChangeKind::Close => {
            lines.push(Line::from(" Closes it without merging."));
            (lines, " X close · Esc cancel ")
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use revu_pull_requests::domain::{ChangeError, MergeReadiness, Picked, PullRequestState};

    use super::*;
    use crate::tui::app::LoadState;
    use crate::tui::fixtures::{
        self, loaded, loaded_app, loaded_inbox_with, page, pr, pr_screen, press, summary,
    };
    use crate::tui::msg::Msg;
    use crate::tui::update::update;
    use crate::tui::view::{self, hostile};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    /// What GitHub says about PR #42: its node id, mine, every method, and a
    /// draft or not.
    fn read(is_draft: bool) -> ChangeOptions {
        ChangeOptions {
            id: fixtures::id(42),
            node_id: "PR_kwDO42".into(),
            title: "PR 42".into(),
            state: PullRequestState::Open,
            is_draft,
            base_branch: "main".into(),
            head_sha: revu_kernel::CommitSha::new(HEAD).unwrap(),
            authored_by_me: true,
            methods: MergeMethod::ALL.to_vec(),
            default_method: Some(MergeMethod::Squash),
            readiness: MergeReadiness::Ready,
        }
    }

    fn options(app: &mut App, result: Result<ChangeOptions, &str>) {
        options_loaded(
            app,
            fixtures::id(42),
            result.map(Box::new).map_err(str::to_owned),
        );
    }

    /// PR #42 on the list, with a box of `kind` read and ready.
    fn ready_with(kind: ChangeKey, is_draft: bool) -> App {
        let mut app = loaded_inbox_with(42);
        press(&mut app, kind.key());
        options(&mut app, Ok(read(is_draft)));
        app
    }

    /// The key that opens a box, and its kind.
    #[derive(Clone, Copy)]
    enum ChangeKey {
        Draft,
        Merge,
        Close,
    }

    impl ChangeKey {
        fn key(self) -> KeyCode {
            match self {
                Self::Draft => KeyCode::Char('W'),
                Self::Merge => KeyCode::Char('M'),
                Self::Close => KeyCode::Char('X'),
            }
        }
    }

    fn ready(is_draft: bool) -> App {
        ready_with(ChangeKey::Draft, is_draft)
    }

    fn change_box(app: &App) -> &ChangeBox {
        app.change.as_ref().expect("the box is open")
    }

    fn stage_is(app: &App, want: fn(&Stage) -> bool) -> bool {
        app.change
            .as_ref()
            .is_some_and(|change| want(&change.stage))
    }

    fn cursor(app: &App) -> usize {
        match &change_box(app).stage {
            Stage::Ready { cursor, .. } => *cursor,
            other => panic!("not ready: {other:?}"),
        }
    }

    fn status(app: &App) -> String {
        app.status
            .as_ref()
            .map_or(String::new(), |s| s.text.clone())
    }

    #[test]
    fn w_on_the_selected_row_opens_the_box_at_reading() {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(
            press(&mut app, KeyCode::Char('W')),
            [Effect::LoadChangeOptions(pr(2).id)]
        );
        assert_eq!(change_box(&app).kind, ChangeKind::Draft);
        assert_eq!(change_box(&app).picked, Picked::Elsewhere);
        assert!(stage_is(&app, |s| matches!(s, Stage::Reading)));
    }

    #[test]
    fn m_and_x_open_the_merge_and_close_boxes() {
        let mut app = loaded_app(&[1]);
        assert_eq!(
            press(&mut app, KeyCode::Char('M')),
            [Effect::LoadChangeOptions(pr(1).id)]
        );
        assert_eq!(change_box(&app).kind, ChangeKind::Merge);
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('X'));
        assert_eq!(change_box(&app).kind, ChangeKind::Close);
    }

    #[test]
    fn the_my_repos_tab_picks_for_my_repos() {
        let mut app = loaded_app(&[1]);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::MyRepos,
                result: Ok(page(vec![pr(5)])),
            },
        );
        press(&mut app, KeyCode::Char('4'));
        press(&mut app, KeyCode::Char('W'));
        assert_eq!(change_box(&app).picked, Picked::MyRepos);
    }

    #[test]
    fn with_an_empty_list_nothing_happens() {
        let mut app = loaded_app(&[]);
        assert_eq!(press(&mut app, KeyCode::Char('W')), []);
        assert_eq!(press(&mut app, KeyCode::Char('M')), []);
        assert!(app.change.is_none());
    }

    #[test]
    fn the_default_method_is_highlighted_then_j_and_k_move_and_m_merges() {
        let mut app = ready_with(ChangeKey::Merge, false);
        // Squash is the default, the second of the three.
        assert_eq!(cursor(&app), 1);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(cursor(&app), 2, "stays on the last method");
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(cursor(&app), 0, "stays on the first method");
        press(&mut app, KeyCode::Down);
        assert_eq!(cursor(&app), 1);

        let head = read(false).head_sha;
        let effects = press(&mut app, KeyCode::Char('M'));
        assert!(
            matches!(
                effects.as_slice(),
                [Effect::Merge(merge)]
                    if merge.method() == MergeMethod::Squash
                        && merge.head() == &head
                        && merge.pull_request() == &fixtures::id(42)
            ),
            "{effects:?}"
        );
        assert!(stage_is(&app, |s| matches!(s, Stage::Sending)));
        assert_eq!(press(&mut app, KeyCode::Char('M')), [], "sent once");
        assert_eq!(press(&mut app, KeyCode::Esc), [], "no cancel while sending");
    }

    #[test]
    fn a_merge_or_close_of_a_draft_is_refused_only_for_the_merge() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('M'));
        options(
            &mut app,
            Ok(ChangeOptions {
                is_draft: true,
                ..read(true)
            }),
        );
        assert!(app.change.is_none());
        assert_eq!(
            status(&app),
            "acme/api#42 can't be merged: it is a draft: mark it ready on GitHub first."
        );
        press(&mut app, KeyCode::Char('X'));
        assert!(stage_is(&app, |s| matches!(s, Stage::Reading)));
        options(
            &mut app,
            Ok(ChangeOptions {
                is_draft: true,
                ..read(true)
            }),
        );
        assert!(stage_is(&app, |s| matches!(s, Stage::Ready { .. })));
    }

    #[test]
    fn a_pull_request_not_mine_is_refused_when_picked_elsewhere() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('W'));
        let mut theirs = read(true);
        theirs.authored_by_me = false;
        options(&mut app, Ok(theirs));
        assert!(app.change.is_none());
        assert_eq!(
            status(&app),
            "acme/api#42 can't be changed: it isn't yours, and it wasn't picked on the My repos tab."
        );
        assert!(app.status.as_ref().unwrap().is_error);
    }

    #[test]
    fn a_pull_request_not_mine_is_ready_when_picked_on_my_repos() {
        let mut app = loaded_inbox_with(42);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::MyRepos,
                result: Ok(page(vec![summary(42)])),
            },
        );
        press(&mut app, KeyCode::Char('4'));
        press(&mut app, KeyCode::Char('W'));
        let mut theirs = read(true);
        theirs.authored_by_me = false;
        options(&mut app, Ok(theirs));
        assert!(stage_is(&app, |s| matches!(s, Stage::Ready { .. })));
    }

    #[test]
    fn esc_and_q_cancel_while_reading_and_while_ready() {
        for cancel in [KeyCode::Esc, KeyCode::Char('q')] {
            let mut app = loaded_inbox_with(42);
            press(&mut app, KeyCode::Char('W'));
            press(&mut app, cancel);
            assert!(app.change.is_none(), "{cancel:?} while reading");
            options(&mut app, Ok(read(true)));
            assert!(
                app.change.is_none(),
                "an answer after the cancel changes nothing"
            );

            let mut app = ready(true);
            press(&mut app, cancel);
            assert!(app.change.is_none(), "{cancel:?} while ready");
            assert!(!app.should_quit);
        }
    }

    #[test]
    fn options_for_another_pull_request_change_nothing() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('W'));
        let mut other = read(true);
        other.id = fixtures::id(43);
        let answer = Msg::ChangeOptionsLoaded {
            id: fixtures::id(43),
            result: Ok(Box::new(other)),
        };
        assert_eq!(update(&mut app, answer), []);
        assert!(stage_is(&app, |s| matches!(s, Stage::Reading)));
    }

    #[test]
    fn enter_does_nothing_and_the_keys_stay_in_the_box() {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('W'));
        let mut first = read(true);
        first.id = pr(1).id;
        update(
            &mut app,
            Msg::ChangeOptionsLoaded {
                id: pr(1).id,
                result: Ok(Box::new(first)),
            },
        );
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        assert!(stage_is(&app, |s| matches!(s, Stage::Ready { .. })));
        assert!(matches!(app.screen, Screen::Inbox));

        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.inbox.active().selected, 0, "the list didn't move");
    }

    #[test]
    fn w_sends_the_change_once_and_only_then_is_it_sending() {
        let mut app = ready(true);
        let effects = press(&mut app, KeyCode::Char('W'));
        assert!(
            matches!(effects.as_slice(), [Effect::SetDraft(change)]
                if !change.to_draft() && change.node_id() == "PR_kwDO42"),
            "{effects:?}"
        );
        assert!(stage_is(&app, |s| matches!(s, Stage::Sending)));
        assert_eq!(press(&mut app, KeyCode::Char('W')), [], "sent once");
        assert_eq!(press(&mut app, KeyCode::Esc), [], "no cancel while sending");
    }

    #[test]
    fn a_merged_or_closed_pull_request_is_refused_before_the_box_is_ready() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('X'));
        let mut closed = read(false);
        closed.state = PullRequestState::Closed;
        options(&mut app, Ok(closed));
        assert!(app.change.is_none());
        assert_eq!(
            status(&app),
            "acme/api#42 can't be closed: it is already closed."
        );
    }

    #[test]
    fn a_read_that_fails_closes_the_box_and_says_why() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('W'));
        options_loaded(&mut app, fixtures::id(42), Err("rate limited".into()));
        assert!(app.change.is_none());
        assert_eq!(status(&app), "Could not read acme/api#42: rate limited");
    }

    /// A list with PR #42 and #43 in the ReviewRequested tab, and #42 also
    /// in the Involved tab. Both are as old, so #42 comes first.
    fn two_tabs() -> App {
        let first = summary(42);
        let mut second = summary(43);
        second.updated_at = first.updated_at;
        let mut app = App::new();
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![first, second])),
            },
        );
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::Involved,
                result: Ok(page(vec![summary(42)])),
            },
        );
        app
    }

    #[test]
    fn a_done_change_flips_the_row_in_every_tab_and_keeps_the_selection() {
        let mut app = two_tabs();
        press(&mut app, KeyCode::Char('W'));
        options(&mut app, Ok(read(false)));
        press(&mut app, KeyCode::Char('W'));
        let answer = Msg::DraftSet {
            id: fixtures::id(42),
            to_draft: true,
            result: Ok(()),
        };
        assert_eq!(update(&mut app, answer), [], "the list is not reloaded");
        assert!(app.change.is_none());
        assert_eq!(status(&app), "acme/api#42 is a draft again.");

        // Drafts sort last: #43 moves above #42, which stays selected.
        let items = app.inbox.active().items();
        assert_eq!(items[1].id, fixtures::id(42));
        assert!(items[1].is_draft);
        assert_eq!(
            app.inbox.active().selected_item().unwrap().id,
            fixtures::id(42)
        );
        assert!(app.inbox.tabs[1].items()[0].is_draft, "the other tab too");
    }

    #[test]
    fn a_done_change_on_the_screen_reloads_it() {
        let mut app = two_tabs();
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 42, Ok(42));
        press(&mut app, KeyCode::Char('W'));
        options(&mut app, Ok(read(true)));
        press(&mut app, KeyCode::Char('W'));
        assert_eq!(
            update(
                &mut app,
                Msg::DraftSet {
                    id: fixtures::id(42),
                    to_draft: false,
                    result: Ok(()),
                },
            ),
            [Effect::LoadPullRequest(fixtures::id(42))]
        );
        assert_eq!(status(&app), "acme/api#42 is ready for review.");
    }

    #[test]
    fn a_refused_change_changes_nothing() {
        let mut app = ready(true);
        press(&mut app, KeyCode::Char('W'));
        let refused = ChangeError::Refused("Resource not accessible by integration".into());
        assert_eq!(
            update(
                &mut app,
                Msg::DraftSet {
                    id: fixtures::id(42),
                    to_draft: false,
                    result: Err(refused),
                },
            ),
            []
        );
        assert!(app.change.is_none());
        assert_eq!(
            status(&app),
            "acme/api#42 not changed: GitHub refused: Resource not accessible by integration"
        );
        assert!(!app.inbox.active().items()[0].is_draft, "the list kept it");
    }

    #[test]
    fn an_unclear_change_reloads_the_screen_only() {
        let mut app = two_tabs();
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 42, Ok(42));
        press(&mut app, KeyCode::Char('W'));
        options(&mut app, Ok(read(true)));
        press(&mut app, KeyCode::Char('W'));
        let unclear = ChangeError::Unknown("timed out".into());
        assert_eq!(
            update(
                &mut app,
                Msg::DraftSet {
                    id: fixtures::id(42),
                    to_draft: false,
                    result: Err(unclear),
                },
            ),
            [Effect::LoadPullRequest(fixtures::id(42))]
        );
        assert!(
            !app.inbox.active().items()[0].is_draft,
            "the list is not touched"
        );
        assert!(
            status(&app).contains("may have gone through"),
            "{}",
            status(&app)
        );
    }

    #[test]
    fn a_merged_pull_request_leaves_every_tab_and_the_selection_stays_sensible() {
        let mut app = two_tabs();
        press(&mut app, KeyCode::Char('M'));
        options(&mut app, Ok(read(false)));
        press(&mut app, KeyCode::Char('M'));
        let answer = Msg::Merged {
            id: fixtures::id(42),
            method: MergeMethod::Squash,
            result: Ok(()),
        };
        assert_eq!(update(&mut app, answer), [], "the list needs no reload");
        assert!(app.change.is_none());
        assert_eq!(status(&app), "Merged acme/api#42 (squash).");
        let numbers: Vec<u64> = app.inbox.tabs[0]
            .items()
            .iter()
            .map(|pr| pr.id.number())
            .collect();
        assert_eq!(numbers, [43]);
        assert!(app.inbox.tabs[1].items().is_empty(), "gone from every tab");
        assert_eq!(app.inbox.active().selected_item().unwrap().id.number(), 43);
    }

    #[test]
    fn a_closed_pull_request_on_its_screen_reloads_it() {
        let mut app = two_tabs();
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 42, Ok(42));
        press(&mut app, KeyCode::Char('X'));
        options(&mut app, Ok(read(false)));
        press(&mut app, KeyCode::Char('X'));
        let answer = Msg::Closed {
            id: fixtures::id(42),
            result: Ok(()),
        };
        assert_eq!(
            update(&mut app, answer),
            [Effect::LoadPullRequest(fixtures::id(42))]
        );
        assert_eq!(status(&app), "Closed acme/api#42.");
    }

    #[test]
    fn a_refused_merge_removes_nothing() {
        let mut app = ready_with(ChangeKey::Merge, false);
        press(&mut app, KeyCode::Char('M'));
        let refused = ChangeError::Refused("Pull Request is not mergeable".into());
        let answer = Msg::Merged {
            id: fixtures::id(42),
            method: MergeMethod::Squash,
            result: Err(refused),
        };
        assert_eq!(update(&mut app, answer), []);
        assert_eq!(
            status(&app),
            "acme/api#42 not merged: GitHub refused: Pull Request is not mergeable"
        );
        assert_eq!(app.inbox.active().items().len(), 1);
    }

    #[test]
    fn an_unclear_merge_reloads_the_screen_and_keeps_the_list() {
        let mut app = two_tabs();
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 42, Ok(42));
        press(&mut app, KeyCode::Char('M'));
        options(&mut app, Ok(read(false)));
        press(&mut app, KeyCode::Char('M'));
        let unclear = ChangeError::Unknown("timed out".into());
        let answer = Msg::Merged {
            id: fixtures::id(42),
            method: MergeMethod::Squash,
            result: Err(unclear),
        };
        assert_eq!(
            update(&mut app, answer),
            [Effect::LoadPullRequest(fixtures::id(42))]
        );
        assert_eq!(
            app.inbox.tabs[0].items().len(),
            2,
            "the list is not touched"
        );
    }

    #[test]
    fn a_pull_request_opened_from_my_repos_picks_for_my_repos() {
        let mut app = loaded_inbox_with(42);
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::MyRepos,
                result: Ok(page(vec![summary(42)])),
            },
        );
        press(&mut app, KeyCode::Char('4'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(pr_screen(&mut app).picked, Picked::MyRepos);
        press(&mut app, KeyCode::Char('W'));
        assert_eq!(change_box(&app).picked, Picked::MyRepos);
    }

    #[test]
    fn a_pull_request_opened_by_name_picks_elsewhere() {
        let mut app = App::new();
        let url = summary(42).url;
        app.open(fixtures::id(42), url);
        assert_eq!(pr_screen(&mut app).picked, Picked::Elsewhere);
        assert!(matches!(pr_screen(&mut app).load, LoadState::Loading));
    }

    /// The whole screen, as the terminal would draw it.
    fn render(app: &App) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        terminal.draw(|frame| view::draw(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn screen_text(app: &App) -> String {
        let buffer = render(app);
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
    fn the_draft_box_says_what_the_change_does() {
        let screen = screen_text(&ready(true));
        for expected in [
            " acme/api#42 ",
            "“PR 42”",
            "Marks it ready for review.",
            " W confirm · Esc cancel ",
        ] {
            assert!(screen.contains(expected), "missing {expected:?}:\n{screen}");
        }
        assert!(
            screen_text(&ready(false)).contains("Converts it back to a draft."),
            "a ready pull request goes back to a draft"
        );
    }

    #[test]
    fn the_merge_box_shows_the_branch_the_warning_and_the_methods() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('M'));
        let mut blocked = read(false);
        blocked.readiness = MergeReadiness::Blocked;
        options(&mut app, Ok(blocked));
        let screen = screen_text(&app);
        for expected in [
            " Merge acme/api#42 ",
            "into main",
            "⚠ blocked by the branch rules",
            "Create a merge commit",
            "Squash and merge",
            "Rebase and merge",
            "M merge · j/k method · Esc cancel",
        ] {
            assert!(screen.contains(expected), "missing {expected:?}:\n{screen}");
        }
    }

    #[test]
    fn the_close_box_says_it_closes_without_merging() {
        let app = ready_with(ChangeKey::Close, false);
        let screen = screen_text(&app);
        assert!(screen.contains(" Close acme/api#42 "), "{screen}");
        assert!(screen.contains("Closes it without merging."), "{screen}");
        assert!(screen.contains("X close · Esc cancel"), "{screen}");
    }

    #[test]
    fn the_reading_box_says_so() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('W'));
        assert!(screen_text(&app).contains("Reading it from GitHub"));
    }

    #[test]
    fn the_box_draws_hostile_text_as_plain_text() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Char('M'));
        let mut read = read(false);
        read.title = hostile::text("«ti»");
        read.base_branch = hostile::text("«br»");
        options(&mut app, Ok(read));
        hostile::assert_safe(&render(&app), &["«ti»", "«br»"]);
    }

    #[test]
    fn the_method_labels_are_as_github_says_them() {
        assert_eq!(MergeMethod::Squash.label(), "Squash and merge");
        assert_eq!(MergeMethod::Merge.name(), "merge commit");
    }

    #[test]
    fn with_the_recent_filter_on_a_flip_or_a_removal_keeps_old_pull_requests_hidden() {
        let mut old = summary(44);
        old.updated_at = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * 30);
        let mut app = App::new();
        app.start();
        update(
            &mut app,
            Msg::InboxLoaded {
                filter: InboxFilter::ReviewRequested,
                result: Ok(page(vec![summary(42), old])),
            },
        );
        press(&mut app, KeyCode::Char('R'));
        app.inbox.set_draft(&fixtures::id(44), true);
        let shown: Vec<u64> = app
            .inbox
            .active()
            .shown()
            .map(|pr| pr.id.number())
            .collect();
        assert_eq!(shown, [42], "a draft flip reveals nothing");
        app.inbox.remove(&fixtures::id(42));
        assert!(
            app.inbox.active().shown_len() == 0,
            "a removal reveals nothing"
        );
    }
}
