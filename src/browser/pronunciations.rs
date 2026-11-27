use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use dfine::{Entry, Language, SensePosition};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};
use textwrap::{Options, WordSeparator, WordSplitter};
use unicode_width::UnicodeWidthStr;

use super::draw_controls;
use crate::speech::{Playback, ipa};
use crate::wiktionary::{Recording, Recordings};

struct Reading {
    meaning: SensePosition,
    playable: bool,
    recording: Option<Recording>,
}

impl Reading {
    fn text(
        &self,
        entry: &Entry,
        index: usize,
        selected: bool,
        show_meaning: bool,
        width: u16,
    ) -> Text<'static> {
        let section = &entry.sections[self.meaning.section];
        let name = if let Some(clip) = &self.recording {
            match &clip.ipa {
                Some(ipa) => format!("{}  {ipa}", clip.label()),
                None => clip.label().to_owned(),
            }
        } else if entry.language == Language::Spanish {
            "Offline voice".into()
        } else {
            section.ipa.as_deref().unwrap_or("From spelling").to_owned()
        };
        let marker = if selected { "›" } else { " " };
        let title = if width >= 16 {
            format!("{marker} [{}] {name}", index + 1)
        } else {
            name
        };
        let style = if selected {
            Style::new().cyan().bold()
        } else {
            Style::default()
        };
        let wrap = Options::new(usize::from(width.max(1)))
            .word_separator(WordSeparator::AsciiSpace)
            .word_splitter(WordSplitter::NoHyphenation)
            .subsequent_indent(if width >= 16 { "  " } else { "" });
        let mut lines: Vec<_> = textwrap::wrap(&title, &wrap)
            .into_iter()
            .map(|line| Line::styled(line.into_owned(), style))
            .collect();
        if show_meaning {
            let gloss = format!(
                "{} · {}",
                section.part, section.senses[self.meaning.sense].gloss
            );
            lines.extend(
                textwrap::wrap(&gloss, wrap.initial_indent("  "))
                    .into_iter()
                    .map(|line| Line::raw(line.into_owned())),
            );
        }
        Text::from(lines)
    }
}

pub(super) struct Pronunciations {
    readings: Vec<Reading>,
    selected: usize,
    buttons: Vec<(Rect, usize)>,
    comparing_meanings: bool,
    source_scroll: Option<u16>,
}

impl Pronunciations {
    pub fn new(entry: &Entry, current: SensePosition, audio: &Recordings) -> Self {
        let mut meanings: Vec<SensePosition> = Vec::new();
        let use_ipa = entry.language.is_english() || audio.has_recordings();
        let in_pack = entry.has_dictionary_entry();
        for (section, part) in entry
            .sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.senses.is_empty() && (!in_pack || s.personal.is_none()))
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
            source_scroll: None,
        }
    }

    pub fn close_source(&mut self) -> bool {
        self.source_scroll.take().is_some()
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
        if let Some(scroll) = &mut self.source_scroll {
            match key.code {
                KeyCode::Char('i') => {
                    self.close_source();
                }
                KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
                _ => {}
            }
            return;
        }
        let last = self.readings.len() - 1;
        match key.code {
            KeyCode::Char('i') if key.kind == KeyEventKind::Press => {
                self.source_scroll = self.readings[self.selected].recording.as_ref().map(|_| 0);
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
        if let Some(scroll) = &mut self.source_scroll {
            match event.kind {
                MouseEventKind::ScrollDown => *scroll = scroll.saturating_add(1),
                MouseEventKind::ScrollUp => *scroll = scroll.saturating_sub(1),
                _ => {}
            }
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

    fn popup(
        frame: &mut Frame,
        area: Rect,
        width: u16,
        rows: usize,
        title: &str,
    ) -> (Rect, Rect, Rect) {
        let max_height = area.height.saturating_sub(2).max(8).min(area.height);
        let footer_height = if width < 51 && area.height >= 7 { 2 } else { 1 };
        let needed = rows.saturating_add(2 + usize::from(footer_height));
        let gap = u16::from(area.height >= 10 && needed < usize::from(max_height));
        let height = (needed + usize::from(gap)).min(usize::from(max_height)) as u16;
        let bounds = area.centered(Constraint::Length(width), Constraint::Length(height));
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().cyan())
            .title(Line::styled(
                format!(" {title} "),
                Style::new().cyan().bold(),
            ))
            .padding(Padding::horizontal(1));
        let inner = block.inner(bounds);
        frame.buffer_mut().set_style(area, Style::new().dim());
        frame.render_widget(Clear, bounds.outer(Margin::new(1, 0)).intersection(area));
        frame.render_widget(block, bounds);
        let [body, _, footer] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(gap),
            Constraint::Length(footer_height),
        ])
        .areas(inner);
        (bounds, body, footer)
    }

    pub fn draw(
        &mut self,
        frame: &mut Frame,
        entry: &Entry,
        playback: &Playback,
        area: Rect,
    ) -> Rect {
        self.buttons.clear();
        let width = area
            .width
            .min(if self.comparing_meanings { 80 } else { 54 });
        let inner_width = width.saturating_sub(4);
        if let Some(scroll) = self.source_scroll
            && let Some(clip) = &self.readings[self.selected].recording
        {
            let credit = format!("{}\n{}", clip.file.replace('_', " "), clip.credit());
            let wrap = Options::new(usize::from(inner_width.max(1)))
                .word_separator(WordSeparator::AsciiSpace)
                .word_splitter(WordSplitter::NoHyphenation);
            let text = Text::raw(textwrap::fill(&credit, wrap));
            let rows = text.height();
            let title = if inner_width >= 16 {
                "Recording source"
            } else {
                "Source"
            };
            let (bounds, body, footer) = Self::popup(frame, area, width, rows, title);
            let last = u16::try_from(rows)
                .unwrap_or(u16::MAX)
                .saturating_sub(body.height);
            let scroll = scroll.min(last);
            self.source_scroll = Some(scroll);
            frame.render_widget(Paragraph::new(text).scroll((scroll, 0)), body);
            let mut keys = vec![("Esc", "back"), ("i", "pronunciations")];
            if last > 0 {
                keys.push(("↑↓", "scroll"));
            }
            draw_controls(frame, footer, &keys);
            return bounds;
        }
        let side_by_side = self.comparing_meanings && self.readings.len() == 2 && inner_width >= 64;
        let row_width = if side_by_side {
            (inner_width - 2) / 2
        } else {
            inner_width
        };
        let rows: Vec<_> = self
            .readings
            .iter()
            .enumerate()
            .map(|(i, reading)| {
                reading.text(
                    entry,
                    i,
                    i == self.selected,
                    self.comparing_meanings,
                    row_width,
                )
            })
            .collect();
        let gap = usize::from(self.comparing_meanings);
        let height = if side_by_side {
            rows.iter().map(Text::height).max().unwrap_or_default()
        } else {
            rows.iter().map(Text::height).sum::<usize>() + gap * rows.len().saturating_sub(1)
        };
        let title = format!("{} · Pronunciations", entry.word);
        let title = if title.width() <= usize::from(inner_width) {
            &title
        } else if inner_width >= 14 {
            "Pronunciations"
        } else {
            "Listen"
        };
        let (bounds, body, footer) = Self::popup(frame, area, width, height, title);
        if side_by_side {
            let columns = Layout::horizontal([Constraint::Fill(1); 2])
                .spacing(2)
                .areas::<2>(body);
            for (index, (row, cell)) in rows.into_iter().zip(columns).enumerate() {
                frame.render_widget(row, cell);
                self.buttons.push((cell, index));
            }
        } else {
            let mut start = self.selected;
            let mut used = rows[start].height();
            while start > 0 && used + gap + rows[start - 1].height() <= usize::from(body.height) {
                start -= 1;
                used += gap + rows[start].height();
            }
            let mut y = body.y;
            for (index, row) in rows.into_iter().enumerate().skip(start) {
                if y >= body.bottom() {
                    break;
                }
                let height = row.height().min(usize::from(body.bottom() - y)) as u16;
                let cell = Rect::new(body.x, y, body.width, height);
                frame.render_widget(row, cell);
                self.buttons.push((cell, index));
                y = cell.bottom().saturating_add(gap as u16);
            }
        }
        let selected = &self.readings[self.selected];
        let mut keys = if !selected.playable {
            vec![
                ("Esc", "close"),
                ("Audio unavailable", ""),
                ("↑↓", "choose"),
            ]
        } else {
            let action = match playback {
                Playback::Playing(_) => "stop",
                Playback::Failed(_) => "retry",
                Playback::Idle | Playback::Notice(..) => "listen",
            };
            vec![("Enter", action), ("Esc", "close")]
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
        if footer.width < 9 {
            draw_controls(frame, footer, &[("Esc", "back")]);
        } else {
            draw_controls(frame, footer, &keys);
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{Browser, ReaderPanel, recordings::Preloader};
    use crossterm::event::KeyModifiers;
    use dfine::Dictionary;
    use ratatui::{Terminal, backend::TestBackend};
    use std::path::Path;

    #[test]
    fn the_popup_keeps_the_scrolled_article_and_consumes_an_outside_click() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let pack = dir.path().join("english.sqlite3");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/english.jsonl");
        dfine::import::build(&sample, &pack, "sample", Language::English)?;
        let mut browser = Browser::new(Dictionary::open(&pack)?, &pack);
        let (preloader, _requests) = Preloader::observed();
        browser.recordings = preloader;
        browser.start(Some("dictionary"), false, false)?;
        let mut terminal = Terminal::new(TestBackend::new(84, 16))?;
        terminal.draw(|frame| browser.draw(frame))?;
        for _ in 0..3 {
            browser.key(KeyCode::Down.into())?;
        }
        terminal.draw(|frame| browser.draw(frame))?;
        let article = terminal.backend().buffer().clone();
        let reader = browser.readers.last_mut().unwrap();
        let audio = serde_json::from_str(
            r#"{"groups":[{"transcriptions":[],"recordings":[
            {"file":"UK.ogg","accent":"UK","sources":[]},{"file":"US.ogg","accent":"US","sources":[]}
        ]}]}"#,
        )?;
        reader.panel = ReaderPanel::Sounds(Pronunciations::new(
            reader.page.entry(),
            reader.page.visible_sense(),
            &audio,
        ));
        terminal.draw(|frame| browser.draw(frame))?;
        let modal = terminal.backend().buffer().clone();
        let top_line = |buffer: &ratatui::buffer::Buffer| {
            (0..84).map(|x| buffer[(x, 0)].symbol()).collect::<String>()
        };
        assert!(top_line(&article).contains("reference work"));
        assert_eq!(top_line(&modal), top_line(&article));
        let text: String = modal.content().iter().map(|cell| cell.symbol()).collect();
        assert!(text.contains("› [1] UK") && text.contains("Esc close"));

        let outside = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        browser.mouse(outside)?;
        terminal.draw(|frame| browser.draw(frame))?;
        assert_eq!(terminal.backend().buffer(), &modal);
        browser.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            ..outside
        })?;
        terminal.draw(|frame| browser.draw(frame))?;
        assert_eq!(terminal.backend().buffer(), &article);
        Ok(())
    }
}
