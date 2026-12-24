//! The agent menu: a popup to pick a coding agent that reviews the pull
//! request, and the hand-over of the terminal to that agent.

use std::io::{self, stdout};
use std::process::ExitStatus;

use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyCode, KeyEvent, KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::DefaultTerminal;
use ratatui::Frame;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use revu_kernel::PullRequestRef;

use crate::tui::app::{App, Status};
use crate::tui::msg::Effect;
use crate::tui::view::{ACCENT, centered};

/// A coding agent that can review a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    ClaudeCode,
    DevinCli,
}

impl Agent {
    /// The agents, in menu order.
    pub const ALL: [Agent; 2] = [Agent::ClaudeCode, Agent::DevinCli];

    pub fn label(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::DevinCli => "Devin CLI",
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Agent::ClaudeCode => "claude",
            Agent::DevinCli => "devin",
        }
    }

    /// The arguments: the skill's prompt, after `--` for Devin CLI.
    pub fn args(self, skill: Skill, id: &PullRequestRef) -> Vec<String> {
        let prompt = format!("{} {id}", skill.command());
        match self {
            Agent::ClaudeCode => vec![prompt],
            Agent::DevinCli => vec!["--".to_owned(), prompt],
        }
    }
}

/// The skill the agent runs on the pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skill {
    Review,
    DeepReview,
}

impl Skill {
    /// The skills, in menu order.
    pub const ALL: [Skill; 2] = [Skill::Review, Skill::DeepReview];

    pub fn label(self) -> &'static str {
        match self {
            Skill::Review => "Review",
            Skill::DeepReview => "Deep review",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Skill::Review => "/review",
            Skill::DeepReview => "/deep-review",
        }
    }
}

/// Which question the menu asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Agent,
    Skill(Agent),
}

/// The agent menu: one entry per agent, then one per skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMenu {
    /// The pull request to review.
    pub id: PullRequestRef,
    /// The entry Enter would pick.
    pub cursor: usize,
    pub step: Step,
}

impl AgentMenu {
    pub fn new(id: PullRequestRef) -> Self {
        Self {
            id,
            cursor: 0,
            step: Step::Agent,
        }
    }

    /// Entries in the current step.
    fn len(&self) -> usize {
        match self.step {
            Step::Agent => Agent::ALL.len(),
            Step::Skill(_) => Skill::ALL.len(),
        }
    }

    /// Move the cursor by `delta`, staying within the step's list.
    pub fn move_cursor(&mut self, delta: isize) {
        self.cursor = self.cursor.saturating_add_signed(delta).min(self.len() - 1);
    }
}

/// The agent menu takes every key while it's open.
pub(crate) fn on_menu_key(app: &mut App, key: KeyEvent) -> Vec<Effect> {
    let Some(menu) = &mut app.agent_menu else {
        return Vec::new();
    };
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return Vec::new();
    }
    match (menu.step, key.code) {
        (_, KeyCode::Char('j') | KeyCode::Down) => menu.move_cursor(1),
        (_, KeyCode::Char('k') | KeyCode::Up) => menu.move_cursor(-1),
        (_, KeyCode::Char('q' | 'A')) => app.agent_menu = None,
        (Step::Agent, KeyCode::Esc) => app.agent_menu = None,
        (Step::Agent, KeyCode::Enter | KeyCode::Right | KeyCode::Char('l')) => {
            let agent = Agent::ALL[menu.cursor];
            pick_agent(menu, agent);
        }
        (Step::Agent, KeyCode::Char(c @ '1'..='2')) => {
            pick_agent(menu, Agent::ALL[c as usize - '1' as usize]);
        }
        (Step::Skill(agent), KeyCode::Enter) => {
            let skill = Skill::ALL[menu.cursor];
            return run_with(app, agent, skill);
        }
        (Step::Skill(agent), KeyCode::Char(c @ '1'..='2')) => {
            let skill = Skill::ALL[c as usize - '1' as usize];
            return run_with(app, agent, skill);
        }
        (Step::Skill(agent), KeyCode::Esc | KeyCode::Left | KeyCode::Char('h')) => {
            menu.step = Step::Agent;
            menu.cursor = Agent::ALL.iter().position(|&a| a == agent).unwrap_or(0);
        }
        _ => {}
    }
    Vec::new()
}

/// Ask for the skill to run with `agent`.
fn pick_agent(menu: &mut AgentMenu, agent: Agent) {
    menu.step = Step::Skill(agent);
    menu.cursor = 0;
}

/// Close the menu and run `agent` with `skill`.
fn run_with(app: &mut App, agent: Agent, skill: Skill) -> Vec<Effect> {
    let Some(menu) = app.agent_menu.take() else {
        return Vec::new();
    };
    vec![Effect::RunAgent {
        agent,
        skill,
        id: menu.id,
    }]
}

pub fn draw(frame: &mut Frame, menu: &AgentMenu) {
    let (lines, title, hint): (Vec<Line>, String, &str) = match menu.step {
        Step::Agent => (
            Agent::ALL
                .iter()
                .enumerate()
                .map(|(i, &agent)| {
                    entry(
                        i,
                        menu.cursor,
                        agent.label(),
                        Span::raw(agent.program()).dark_gray(),
                    )
                })
                .collect(),
            format!(" Review {} with ", menu.id),
            " ↑/↓ · Enter or 1–2 · Esc ",
        ),
        Step::Skill(agent) => (
            Skill::ALL
                .iter()
                .enumerate()
                .map(|(i, &skill)| {
                    entry(
                        i,
                        menu.cursor,
                        skill.label(),
                        Span::raw(skill.command()).dark_gray(),
                    )
                })
                .collect(),
            format!(" {} on {} ", agent.label(), menu.id),
            " ↑/↓ · Enter or 1–2 · Esc back ",
        ),
    };
    let height = lines.len() as u16 + 2;
    let area = centered(frame.area(), 54, height);
    let block = Block::bordered()
        .title(title)
        .title_bottom(Line::from(hint).right_aligned())
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// One row of a menu: its number, label and detail; the cursor row is highlighted.
fn entry(i: usize, cursor: usize, label: &'static str, detail: Span<'static>) -> Line<'static> {
    let line = Line::from(vec![
        Span::styled(format!(" {} ", i + 1), Style::new().fg(ACCENT).bold()),
        Span::raw(format!("{label:<13}")),
        detail,
    ]);
    if i == cursor {
        line.style(Style::new().bg(Color::DarkGray).bold())
    } else {
        line
    }
}

/// Hand the terminal to `agent` until it exits, then take it back.
pub async fn run(
    terminal: &mut DefaultTerminal,
    agent: Agent,
    skill: Skill,
    id: &PullRequestRef,
) -> io::Result<Option<Status>> {
    // leave the alternate screen
    disable_raw_mode()?;
    execute!(stdout(), DisableBracketedPaste, LeaveAlternateScreen)?;
    let _ = super::title::restore();
    let result = tokio::process::Command::new(agent.program())
        .args(agent.args(skill, id))
        .status()
        .await;
    // take the terminal back
    enable_raw_mode()?;
    execute!(
        stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        crossterm::terminal::Clear(ClearType::All)
    )?;
    let _ = super::title::set();
    // Not `Terminal::clear`: it asks for the cursor, and the answer is lost.
    terminal.swap_buffers();
    terminal.swap_buffers();
    Ok(outcome(agent, result))
}

/// What to tell the user after the agent ran.
fn outcome(agent: Agent, result: io::Result<ExitStatus>) -> Option<Status> {
    match result {
        Ok(status) if status.success() => None,
        Ok(status) => Some(Status::info(format!(
            "{} ended with {status}.",
            agent.label()
        ))),
        Err(error) => Some(Status::error(format!(
            "Could not start {}: {error}",
            agent.program()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::fixtures::{id, loaded, loaded_app, loaded_inbox_with, open_pr, pr, press};
    use crate::tui::msg::Msg;
    use crate::tui::update::update;
    use crate::tui::view;

    fn menu_app() -> App {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('A'));
        app
    }

    fn menu(app: &App) -> &AgentMenu {
        app.agent_menu.as_ref().expect("menu open")
    }

    fn render(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(120, 14)).unwrap();
        terminal.draw(|frame| view::draw(frame, app)).unwrap();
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
    fn a_opens_the_menu_on_the_selected_pull_request() {
        let mut app = loaded_app(&[1, 2]);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('A'));
        assert_eq!(app.agent_menu, Some(AgentMenu::new(pr(2).id)));
    }

    #[test]
    fn a_on_an_empty_list_opens_nothing() {
        let mut app = loaded_app(&[]);
        press(&mut app, KeyCode::Char('A'));
        assert!(app.agent_menu.is_none());
    }

    #[test]
    fn a_on_a_pull_request_opens_the_menu_with_its_id() {
        let mut app = open_pr(&[42]);
        press(&mut app, KeyCode::Char('A'));
        assert_eq!(app.agent_menu, Some(AgentMenu::new(pr(42).id)));
    }

    #[test]
    fn a_on_a_pull_request_still_approves() {
        let mut app = loaded_inbox_with(42);
        press(&mut app, KeyCode::Enter);
        loaded(&mut app, 42, Ok(42));
        press(&mut app, KeyCode::Char('a'));
        assert!(app.agent_menu.is_none());
        assert!(crate::tui::fixtures::pr_screen(&mut app).review.is_some());
    }

    #[test]
    fn j_and_k_move_the_cursor_and_stay_in_the_menu() {
        let mut app = menu_app();
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(menu(&app).cursor, 1);
        press(&mut app, KeyCode::Up);
        assert_eq!(menu(&app).cursor, 0);
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(menu(&app).cursor, 0);
    }

    #[test]
    fn ctrl_keys_do_nothing_in_the_menu() {
        let mut app = menu_app();
        let key = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL);
        assert_eq!(update(&mut app, Msg::Key(key)), []);
        assert_eq!(menu(&app).cursor, 0);
    }

    #[test]
    fn enter_then_enter_runs_the_review_with_the_picked_agent() {
        let mut app = menu_app();
        assert_eq!(press(&mut app, KeyCode::Enter), []);
        assert_eq!(menu(&app).step, Step::Skill(Agent::ClaudeCode));
        assert_eq!(menu(&app).cursor, 0);
        let effects = press(&mut app, KeyCode::Enter);
        assert_eq!(
            effects,
            [Effect::RunAgent {
                agent: Agent::ClaudeCode,
                skill: Skill::Review,
                id: pr(1).id,
            }]
        );
        assert!(app.agent_menu.is_none());
    }

    #[test]
    fn digits_pick_the_agent_then_the_skill() {
        let mut app = menu_app();
        press(&mut app, KeyCode::Char('2'));
        let effects = press(&mut app, KeyCode::Char('2'));
        assert_eq!(
            effects,
            [Effect::RunAgent {
                agent: Agent::DevinCli,
                skill: Skill::DeepReview,
                id: pr(1).id,
            }]
        );
        assert!(app.agent_menu.is_none());
    }

    #[test]
    fn arrows_and_right_pick_in_the_agent_step() {
        let mut app = menu_app();
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(menu(&app).cursor, 1);
        press(&mut app, KeyCode::Right);
        assert_eq!(menu(&app).step, Step::Skill(Agent::DevinCli));
    }

    #[test]
    fn arrows_pick_the_skill_and_right_does_not_run() {
        let mut app = menu_app();
        press(&mut app, KeyCode::Char('2'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(menu(&app).cursor, 1);
        assert_eq!(press(&mut app, KeyCode::Right), []);
        assert_eq!(press(&mut app, KeyCode::Char('l')), []);
        assert_eq!(menu(&app).step, Step::Skill(Agent::DevinCli));
        let effects = press(&mut app, KeyCode::Enter);
        assert_eq!(
            effects,
            [Effect::RunAgent {
                agent: Agent::DevinCli,
                skill: Skill::DeepReview,
                id: pr(1).id,
            }]
        );
    }

    #[test]
    fn esc_left_and_h_go_back_to_the_agent_step() {
        for back in [KeyCode::Esc, KeyCode::Left, KeyCode::Char('h')] {
            let mut app = menu_app();
            press(&mut app, KeyCode::Char('2'));
            assert_eq!(press(&mut app, back), [], "{back:?}");
            assert_eq!(menu(&app).step, Step::Agent, "{back:?}");
            assert_eq!(menu(&app).cursor, 1, "{back:?}");
            assert!(app.agent_menu.is_some(), "{back:?} keeps the menu");
        }
    }

    #[test]
    fn esc_closes_the_menu_in_the_agent_step() {
        let mut app = menu_app();
        assert_eq!(press(&mut app, KeyCode::Esc), []);
        assert!(app.agent_menu.is_none());
    }

    #[test]
    fn q_and_a_close_the_menu_from_both_steps() {
        for close in [KeyCode::Char('q'), KeyCode::Char('A')] {
            for steps in [0, 1] {
                let mut app = menu_app();
                if steps == 1 {
                    press(&mut app, KeyCode::Enter);
                }
                assert_eq!(press(&mut app, close), [], "{close:?}");
                assert!(app.agent_menu.is_none(), "{close:?} closes");
                assert!(!app.should_quit, "{close:?} does not quit");
            }
        }
    }

    #[test]
    fn other_keys_are_swallowed_in_both_steps() {
        for steps in [0, 1] {
            let mut app = menu_app();
            if steps == 1 {
                press(&mut app, KeyCode::Enter);
            }
            assert_eq!(press(&mut app, KeyCode::Char('r')), []);
            assert_eq!(press(&mut app, KeyCode::Char('3')), []);
            press(&mut app, KeyCode::Char('?'));
            assert!(!app.show_help);
            assert!(app.agent_menu.is_some());
            assert_eq!(
                menu(&app).step,
                if steps == 1 {
                    Step::Skill(Agent::ClaudeCode)
                } else {
                    Step::Agent
                }
            );
        }
    }

    #[test]
    fn other_digits_do_nothing() {
        let mut app = menu_app();
        assert_eq!(press(&mut app, KeyCode::Char('3')), []);
        assert!(app.agent_menu.is_some());
    }

    #[test]
    fn esc_q_and_a_close_the_menu_without_quitting() {
        for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('A')] {
            let mut app = menu_app();
            assert_eq!(press(&mut app, close), [], "{close:?}");
            assert!(app.agent_menu.is_none(), "{close:?} closes");
            assert!(!app.should_quit, "{close:?} does not quit");
        }
    }

    #[test]
    fn the_menu_takes_other_keys() {
        let mut app = menu_app();
        assert_eq!(press(&mut app, KeyCode::Char('r')), []);
        press(&mut app, KeyCode::Char('?'));
        assert!(!app.show_help);
        assert!(app.agent_menu.is_some());
    }

    #[test]
    fn each_agent_runs_with_the_skill_prompt() {
        let id = id(7);
        assert_eq!(
            Agent::ClaudeCode.args(Skill::Review, &id),
            [format!("/review {id}")]
        );
        assert_eq!(
            Agent::ClaudeCode.args(Skill::DeepReview, &id),
            [format!("/deep-review {id}")]
        );
        assert_eq!(
            Agent::DevinCli.args(Skill::Review, &id),
            ["--".to_owned(), format!("/review {id}")]
        );
        assert_eq!(
            Agent::DevinCli.args(Skill::DeepReview, &id),
            ["--".to_owned(), format!("/deep-review {id}")]
        );
        assert_eq!(Agent::ClaudeCode.program(), "claude");
        assert_eq!(Agent::DevinCli.program(), "devin");
    }

    #[test]
    fn a_missing_program_is_an_error_status() {
        let status = outcome(Agent::ClaudeCode, Err(io::ErrorKind::NotFound.into()))
            .expect("an error status");
        assert!(status.is_error);
        assert!(status.text.starts_with("Could not start claude"));
    }

    #[test]
    fn the_menu_shows_the_agents_only_while_open() {
        let mut app = loaded_app(&[1]);
        assert!(!render(&app).contains("Claude Code"));
        press(&mut app, KeyCode::Char('A'));
        let screen = render(&app);
        for expected in ["Claude Code", "Devin CLI", "Review"] {
            assert!(screen.contains(expected), "{expected} in:\n{screen}");
        }
        assert!(!screen.contains("Deep review"));
    }

    #[test]
    fn the_skill_step_shows_the_agent_and_the_skills() {
        let mut app = menu_app();
        press(&mut app, KeyCode::Char('2'));
        let screen = render(&app);
        for expected in ["Devin CLI on", "Deep review", "/deep-review", "Esc back"] {
            assert!(screen.contains(expected), "{expected} in:\n{screen}");
        }
    }
}
