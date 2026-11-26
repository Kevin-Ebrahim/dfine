use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use dfine::{Entry, SensePosition};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Block, Padding, Paragraph, Wrap};

use super::draw_controls;
use crate::speech::{Playback, ipa};

struct Reading {
    meaning: SensePosition,
    playable: bool,
}

pub(super) struct Pronunciations {
    readings: Vec<Reading>,
    selected: usize,
    buttons: Vec<(Rect, usize)>,
}

impl Pronunciations {
    pub fn new(entry: &Entry, current: SensePosition) -> Self {
        let mut readings: Vec<Reading> = Vec::new();
        let mut selected = 0;
        for (section, part) in entry
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.senses.is_empty())
        {
            let index = readings
                .iter()
                .position(|r| entry.sections[r.meaning.section].ipa == part.ipa)
                .unwrap_or_else(|| {
                    readings.push(Reading {
                        meaning: SensePosition { section, sense: 0 },
                        playable: part.ipa.as_deref().is_none_or(|s| ipa::phones(s).is_some()),
                    });
                    readings.len() - 1
                });
            if section == current.section && current.sense < part.senses.len() {
                readings[index].meaning = current;
                selected = index;
            }
        }
        Self {
            readings,
            selected,
            buttons: Vec::new(),
        }
    }

    pub fn needs_choice(&self) -> bool {
        self.readings.len() > 1
    }

    pub fn play_single(&self, entry: &Entry, playback: &mut Playback) {
        let ipa = self
            .readings
            .first()
            .filter(|r| r.playable)
            .and_then(|r| entry.sections[r.meaning.section].ipa.as_deref());
        playback.toggle(entry.language, &entry.word, ipa);
    }

    fn choose(&mut self, index: usize, playback: &mut Playback) {
        if self.selected != index {
            *playback = Playback::Idle;
            self.selected = index;
        }
    }

    fn play(&self, entry: &Entry, playback: &mut Playback) {
        let reading = &self.readings[self.selected];
        if reading.playable {
            playback.toggle(
                entry.language,
                &entry.word,
                entry.sections[reading.meaning.section].ipa.as_deref(),
            );
        }
    }

    pub fn key(&mut self, key: KeyEvent, entry: &Entry, playback: &mut Playback) {
        let last = self.readings.len() - 1;
        match key.code {
            KeyCode::Left | KeyCode::Up | KeyCode::Char('k') => {
                self.choose(self.selected.saturating_sub(1), playback)
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Char('j') => {
                self.choose((self.selected + 1).min(last), playback)
            }
            KeyCode::Enter | KeyCode::Char('p') if key.kind == KeyEventKind::Press => {
                self.play(entry, playback)
            }
            KeyCode::Char(c @ '1'..='9') if key.kind == KeyEventKind::Press => {
                let i = (c as u8 - b'1') as usize;
                if i <= last {
                    self.choose(i, playback);
                    self.play(entry, playback);
                }
            }
            _ => {}
        }
    }

    pub fn mouse(&mut self, event: MouseEvent, entry: &Entry, playback: &mut Playback) {
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, index)) = self
                    .buttons
                    .iter()
                    .find(|(rect, _)| rect.contains(Position::new(event.column, event.row)))
                {
                    self.choose(index, playback);
                    self.play(entry, playback);
                }
            }
            MouseEventKind::ScrollDown => {
                self.choose((self.selected + 1).min(self.readings.len() - 1), playback)
            }
            MouseEventKind::ScrollUp => self.choose(self.selected.saturating_sub(1), playback),
            _ => {}
        }
    }

    pub fn draw(
        &mut self,
        frame: &mut Frame,
        entry: &Entry,
        playback: &Playback,
        content: Rect,
        footer: Rect,
    ) {
        let [heading, body] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(content);
        frame.render_widget(
            Line::styled(
                format!("{} · Pronunciations", entry.word),
                Style::new().bold().cyan(),
            ),
            heading,
        );
        let side_by_side = self.readings.len() == 2 && body.width >= 64;
        let count = if side_by_side {
            2
        } else {
            usize::from((body.height / 4).max(1)).min(self.readings.len())
        };
        let start = self.selected / count * count;
        let constraints = vec![Constraint::Fill(1); count.min(self.readings.len() - start)];
        let cells = if side_by_side {
            Layout::horizontal(constraints)
        } else {
            Layout::vertical(constraints)
        }
        .split(body);
        self.buttons.clear();
        for (i, &cell) in cells.iter().enumerate() {
            let index = start + i;
            let reading = &self.readings[index];
            let section = &entry.sections[reading.meaning.section];
            let selected = self.selected == index;
            let name = section.ipa.as_deref().unwrap_or("From spelling");
            let style = if selected {
                Style::new().cyan().bold()
            } else {
                Style::new().dim()
            };
            let block = Block::default().padding(Padding::horizontal(1));
            let [title, gloss] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)])
                .areas(block.inner(cell));
            frame.render_widget(block, cell);
            frame.render_widget(
                Line::styled(
                    format!(
                        "{} [{}] {name}",
                        if selected { "›" } else { " " },
                        index + 1
                    ),
                    style,
                ),
                title,
            );
            frame.render_widget(
                Paragraph::new(format!(
                    "{} · {}",
                    section.part, section.senses[reading.meaning.sense].gloss
                ))
                .wrap(Wrap { trim: false }),
                gloss,
            );
            self.buttons.push((cell, index));
        }
        let keys: &[(&str, &str)] = if !self.readings[self.selected].playable {
            &[("Audio unavailable", ""), ("↑↓", "choose"), ("Esc", "back")]
        } else {
            let action = match playback {
                Playback::Playing(_) => "stop",
                Playback::Failed(_) => "retry",
                Playback::Idle => "listen",
            };
            &[("Enter", action), ("Esc", "back"), ("↑↓", "choose")]
        };
        draw_controls(frame, footer, keys);
    }
}
