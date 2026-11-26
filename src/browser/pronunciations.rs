use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use dfine::{Entry, Language, SensePosition};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Block, Padding, Paragraph, Wrap};

use super::draw_controls;
use crate::speech::{Playback, ipa};
use crate::wiktionary::{Recording, Recordings};

struct Reading {
    meaning: SensePosition,
    playable: bool,
    recording: Option<Recording>,
}

pub(super) struct Pronunciations {
    readings: Vec<Reading>,
    selected: usize,
    buttons: Vec<(Rect, usize)>,
    comparing_meanings: bool,
    source: bool,
}

impl Pronunciations {
    pub fn new(entry: &Entry, current: SensePosition, audio: &Recordings) -> Self {
        let mut meanings: Vec<SensePosition> = Vec::new();
        let use_ipa = entry.language.is_english() || audio.has_recordings();
        for (section, part) in entry
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.senses.is_empty())
        {
            let existing = meanings
                .iter_mut()
                .find(|m| !use_ipa || entry.sections[m.section].ipa == part.ipa);
            let position = if section == current.section && current.sense < part.senses.len() {
                current
            } else {
                SensePosition { section, sense: 0 }
            };
            match existing {
                Some(previous) if section == current.section => *previous = position,
                Some(_) => {}
                None => meanings.push(position),
            }
        }
        let comparing_meanings = meanings.len() > 1;
        let mut readings = Vec::new();
        let mut selected = 0;
        for meaning in meanings {
            if meaning.section == current.section {
                selected = readings.len();
            }
            let ipa = entry.sections[meaning.section].ipa.as_deref();
            let clips = audio.for_reading(entry.language, ipa, !comparing_meanings);
            if clips.is_empty() {
                readings.push(Reading {
                    meaning,
                    recording: None,
                    playable: !comparing_meanings
                        || !entry.language.is_english()
                        || ipa.is_none_or(|s| ipa::phones(s).is_some()),
                });
            } else {
                readings.extend(clips.into_iter().map(|clip| Reading {
                    meaning,
                    recording: Some(clip),
                    playable: true,
                }));
            }
        }
        Self {
            readings,
            selected,
            buttons: Vec::new(),
            comparing_meanings,
            source: false,
        }
    }

    pub fn close_source(&mut self) -> bool {
        std::mem::take(&mut self.source)
    }

    pub fn needs_choice(&self) -> bool {
        self.readings.len() > 1 || self.readings.iter().any(|r| r.recording.is_some())
    }

    pub fn play_default(&self, entry: &Entry, playback: &mut Playback) {
        if self.comparing_meanings {
            return;
        }
        let clips: Vec<_> = self
            .readings
            .iter()
            .filter_map(|r| r.recording.clone())
            .collect();
        let ipa = self
            .readings
            .first()
            .and_then(|r| entry.sections[r.meaning.section].ipa.as_deref());
        let ipa = ipa.filter(|s| entry.language.is_english() && ipa::phones(s).is_some());
        playback.toggle(entry.language, &entry.word, ipa, Some(&clips));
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
                entry.sections[reading.meaning.section]
                    .ipa
                    .as_deref()
                    .filter(|s| {
                        entry.language.is_english()
                            && (self.comparing_meanings || ipa::phones(s).is_some())
                    }),
                Some(reading.recording.as_slice()),
            );
        }
    }

    pub fn key(&mut self, key: KeyEvent, entry: &Entry, playback: &mut Playback) {
        if self.source {
            if key.code == KeyCode::Char('i') {
                self.close_source();
            }
            return;
        }
        let last = self.readings.len() - 1;
        match key.code {
            KeyCode::Char('i') if key.kind == KeyEventKind::Press => {
                self.source = self.readings[self.selected].recording.is_some();
            }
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
        if self.source {
            return;
        }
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
        if self.source
            && let Some(clip) = &self.readings[self.selected].recording
        {
            self.buttons.clear();
            frame.render_widget(
                Paragraph::new(format!(
                    "{}\n{}",
                    clip.file.replace('_', " "),
                    clip.credit()
                ))
                .wrap(Wrap { trim: false }),
                body,
            );
            draw_controls(frame, footer, &[("i", "pronunciations"), ("Esc", "back")]);
            return;
        }
        let side_by_side = self.comparing_meanings && self.readings.len() == 2 && body.width >= 64;
        let row_height = if self.comparing_meanings { 4 } else { 1 };
        let count = if side_by_side {
            2
        } else {
            usize::from((body.height / row_height).max(1)).min(self.readings.len())
        };
        let start = self.selected / count * count;
        let size = if self.comparing_meanings {
            Constraint::Fill(1)
        } else {
            Constraint::Length(1)
        };
        let constraints = vec![size; count.min(self.readings.len() - start)];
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
            let name = if let Some(clip) = &reading.recording {
                let accent = clip.label();
                match &clip.ipa {
                    Some(ipa) => format!("{accent}  {ipa}"),
                    None => accent.to_owned(),
                }
            } else if entry.language == Language::Spanish {
                "Offline voice".into()
            } else {
                section.ipa.as_deref().unwrap_or("From spelling").to_owned()
            };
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
            if self.comparing_meanings {
                frame.render_widget(
                    Paragraph::new(format!(
                        "{} · {}",
                        section.part, section.senses[reading.meaning.sense].gloss
                    ))
                    .wrap(Wrap { trim: false }),
                    gloss,
                );
            }
            self.buttons.push((cell, index));
        }
        let selected = &self.readings[self.selected];
        let mut keys = if !selected.playable {
            vec![("Audio unavailable", ""), ("↑↓", "choose"), ("Esc", "back")]
        } else {
            let action = match playback {
                Playback::Playing(_) => "stop",
                Playback::Failed(_) => "retry",
                Playback::Idle | Playback::Notice(..) => "listen",
            };
            vec![("Enter", action), ("Esc", "back")]
        };
        if self.readings.len() > 1 && selected.playable {
            keys.push(("↑↓", "choose"));
        }
        if selected.recording.is_some() {
            keys.push(("i", "source"));
        }
        if let Playback::Notice(message, _) = playback {
            keys.insert(0, (message.as_str(), ""));
        }
        draw_controls(frame, footer, &keys);
    }
}
