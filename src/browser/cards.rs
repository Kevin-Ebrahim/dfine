use crossterm::event::KeyCode;
use dfine::{Entry, SensePosition};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListState, Padding};

use super::page::Page;
use crate::article::{self, ArticleLine};
use crate::bookmarks::Card;

pub(super) struct CardList {
    cards: Vec<Card>,
    selection: ListState,
    detail: Option<Page>,
}

impl CardList {
    pub fn new(cards: Vec<Card>, index: usize) -> Self {
        let mut list = Self {
            cards,
            selection: ListState::default(),
            detail: None,
        };
        list.select(index);
        list
    }

    fn select(&mut self, index: usize) {
        let selected = self.cards.len().checked_sub(1).map(|last| index.min(last));
        self.selection.select(selected);
        self.detail = self.current().map(|c| Page::new(c.entry(), true));
    }

    pub fn current(&self) -> Option<&Card> {
        self.selection.selected().and_then(|i| self.cards.get(i))
    }

    pub fn remove_current(&mut self) {
        if let Some(i) = self.selection.selected() {
            self.cards.remove(i);
            self.select(i);
        }
    }

    pub fn key(&mut self, key: KeyCode) {
        let Some(i) = self.selection.selected() else {
            return;
        };
        match key {
            KeyCode::Up | KeyCode::Char('k') => self.select(i.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => self.select(i + 1),
            KeyCode::Home => self.select(0),
            KeyCode::End => self.select(self.cards.len() - 1),
            KeyCode::PageUp | KeyCode::PageDown => {
                if let Some(detail) = &mut self.detail {
                    let step = detail.page_size();
                    detail.scroll(if key == KeyCode::PageUp { -step } else { step });
                }
            }
            _ => {}
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, show_word: bool) {
        let (list, detail) = split_detail(frame, area);
        let rows = self.cards.iter().map(|c| {
            Line::from(vec![
                Span::styled(
                    if show_word {
                        c.word.as_str()
                    } else if c.personal.is_some() {
                        "My definition"
                    } else {
                        c.part.as_str()
                    },
                    Style::new().bold(),
                ),
                Span::raw(format!(
                    "{}  {}",
                    if show_word {
                        super::notebook::language_suffix(c.language)
                    } else {
                        ""
                    },
                    c.gloss
                )),
            ])
        });
        frame.render_stateful_widget(
            List::new(rows)
                .highlight_symbol("› ")
                .highlight_style(Style::new().black().on_cyan()),
            list,
            &mut self.selection,
        );
        if let Some(page) = &mut self.detail {
            page.draw(frame, detail);
        }
    }
}

pub(super) fn split_detail(frame: &mut Frame, area: Rect) -> (Rect, Rect) {
    let (list, detail, edge) = if area.width >= 64 {
        let [list, detail] =
            Layout::horizontal([Constraint::Percentage(38), Constraint::Min(1)]).areas(area);
        (list, detail, Borders::LEFT)
    } else {
        let [list, detail] = Layout::vertical([
            Constraint::Length((area.height / 3).clamp(2, 6)),
            Constraint::Min(1),
        ])
        .areas(area);
        (list, detail, Borders::TOP)
    };
    let block = Block::default()
        .borders(edge)
        .border_style(Style::new().dim())
        .padding(Padding::horizontal(1));
    let inner = block.inner(detail);
    frame.render_widget(block, detail);
    (list, inner)
}

pub(super) struct SavePicker {
    pub list: CardList,
    positions: Vec<SensePosition>,
    pub error: Option<String>,
}

impl SavePicker {
    pub fn new(entry: &Entry, current: SensePosition) -> Self {
        let positions: Vec<_> = article::lines(entry, true)
            .into_iter()
            .filter_map(|line| match line {
                ArticleLine::Sense(_, position, _) => Some(position),
                _ => None,
            })
            .collect();
        let selected = positions.iter().position(|p| *p == current).unwrap_or(0);
        let cards = positions
            .iter()
            .map(|&p| Card::from_entry(entry, p))
            .collect();
        Self {
            list: CardList::new(cards, selected),
            positions,
            error: None,
        }
    }

    pub fn chosen(&self) -> Option<(&Card, SensePosition)> {
        let i = self.list.selection.selected()?;
        Some((self.list.current()?, self.positions[i]))
    }
}
