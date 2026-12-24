//! The pick menu: a popup over the PR list to pick the values (repositories,
//! authors) every tab hides or shows, and the filter it sets.

use std::collections::{BTreeMap, BTreeSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Paragraph};

use crate::tui::update::PAGE;
use crate::tui::view::{ACCENT, centered};

/// Which values every tab shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick<T> {
    All,
    /// Every value but these. Never empty.
    Hidden(BTreeSet<T>),
    /// This one only.
    Only(T),
}

impl<T: Ord + Clone> Pick<T> {
    pub fn is_on(&self) -> bool {
        !matches!(self, Self::All)
    }

    pub fn keeps(&self, value: &T) -> bool {
        match self {
            Self::All => true,
            Self::Hidden(hidden) => !hidden.contains(value),
            Self::Only(only) => only == value,
        }
    }

    /// Show `value` if hidden, hide it if shown. `listed` is every value in the menu.
    fn toggle(&mut self, value: &T, listed: &[(T, usize)]) {
        let mut hidden = match self {
            Self::All => BTreeSet::new(),
            Self::Hidden(hidden) => std::mem::take(hidden),
            Self::Only(only) => {
                let only: &T = only;
                listed
                    .iter()
                    .map(|(name, _)| name)
                    .filter(|name| *name != only)
                    .cloned()
                    .collect()
            }
        };
        if !hidden.remove(value) {
            hidden.insert(value.clone());
        }
        *self = if hidden.is_empty() {
            Self::All
        } else {
            Self::Hidden(hidden)
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickMenu<T> {
    /// The values to pick from, in order, each with how many pull requests the active tab has of it.
    pub entries: Vec<(T, usize)>,
    pub cursor: usize,
}

impl<T: Ord + Clone> PickMenu<T> {
    /// The menu on the values of `found`, with those `filter` names. None if there are none.
    pub(super) fn open<'a>(
        found: impl Iterator<Item = &'a T>,
        filter: &Pick<T>,
        selected: Option<&T>,
    ) -> Option<Self>
    where
        T: 'a,
    {
        let mut counts: BTreeMap<T, usize> = BTreeMap::new();
        for value in found {
            *counts.entry(value.clone()).or_default() += 1;
        }
        // A value the filter names stays listed, to show it again.
        match filter {
            Pick::All => {}
            Pick::Hidden(hidden) => {
                for value in hidden {
                    counts.entry(value.clone()).or_default();
                }
            }
            Pick::Only(value) => {
                counts.entry(value.clone()).or_default();
            }
        }
        if counts.is_empty() {
            return None;
        }
        let entries: Vec<(T, usize)> = counts.into_iter().collect();
        let cursor = selected
            .and_then(|value| entries.iter().position(|(name, _)| name == value))
            .unwrap_or(0);
        Some(Self { entries, cursor })
    }

    fn value(&self) -> &T {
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

/// What a key did to the menu, for its caller to act on.
pub(super) enum Outcome<T> {
    Stay,
    Changed,
    Only(T),
    All,
    Close,
}

/// The menu takes every key while it's open.
pub(super) fn on_key<T: Ord + Clone>(
    menu: &mut PickMenu<T>,
    filter: &mut Pick<T>,
    key: KeyEvent,
    open_key: char,
) -> Outcome<T> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return Outcome::Stay;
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
            let value = menu.value().clone();
            filter.toggle(&value, &menu.entries);
            return Outcome::Changed;
        }
        KeyCode::Enter => {
            let value = menu.value().clone();
            *filter = Pick::Only(value.clone());
            return Outcome::Only(value);
        }
        KeyCode::Char('a') => {
            *filter = Pick::All;
            return Outcome::All;
        }
        KeyCode::Esc | KeyCode::Char('q') => return Outcome::Close,
        KeyCode::Char(c) if c == open_key => return Outcome::Close,
        _ => {}
    }
    Outcome::Stay
}

pub(super) fn draw<T: Ord + Clone>(
    frame: &mut Frame,
    menu: &PickMenu<T>,
    filter: &Pick<T>,
    title: Line<'_>,
    show: impl Fn(&T) -> String,
) {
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
        .map(|(i, (value, count))| {
            let shown = filter.keeps(value);
            let mark = if shown { "[x]" } else { "[ ]" };
            let line = Line::from(format!(" {mark} {count:>digits$}  {}", show(value)));
            let line = if shown { line } else { line.dark_gray() };
            if i == menu.cursor {
                line.style(Style::new().bg(Color::DarkGray).bold())
            } else {
                line
            }
        })
        .collect();
    let block = Block::bordered()
        .title(title)
        .title_bottom(
            Line::from(" Tab switch · Space hide/show · Enter only · a all · Esc ").right_aligned(),
        )
        .border_style(Style::new().fg(ACCENT));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
