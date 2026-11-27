use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dfine::{DefinitionFields, Language, PersonalDefinition};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{draw_controls, input::Input};
use crate::bookmarks::{Bookmarks, Card, Note, NoteFields};

pub(super) enum Outcome {
    Editing,
    Cancelled,
    Saved(SavedItem),
}

#[derive(Clone, Copy)]
pub(super) enum SavedItem {
    Note(i64),
    Definition(i64),
}

enum Kind {
    Note(Option<Card>),
    Definition,
}

impl Kind {
    fn labels(&self) -> &'static [&'static str] {
        match self {
            Self::Note(_) => &["Note", "Source", "Passage", "My sentence"],
            Self::Definition => &[
                "Definition",
                "Part of speech",
                "Example",
                "Source",
                "Passage",
            ],
        }
    }
}

pub(super) struct Editor {
    language: Language,
    pub word: String,
    kind: Kind,
    original: Option<(i64, i64)>,
    fields: Vec<Input>,
    active: usize,
    width: usize,
    error: Option<String>,
}

impl Editor {
    pub fn new(language: Language, word: &str, sense: Option<&Card>) -> Self {
        Self::empty(language, word, Kind::Note(sense.cloned()))
    }

    fn empty(language: Language, word: &str, kind: Kind) -> Self {
        Self {
            language,
            word: word.into(),
            fields: vec![Input::default(); kind.labels().len()],
            kind,
            original: None,
            active: 0,
            width: 1,
            error: None,
        }
    }

    pub fn definition(language: Language, word: &str, passage: Option<&str>) -> Self {
        let mut editor = Self::empty(language, word, Kind::Definition);
        if let Some(line) = passage {
            editor.fields[4].insert(line);
        }
        editor
    }

    pub fn edit_definition(language: Language, definition: &PersonalDefinition) -> Self {
        let mut editor = Self::definition(language, &definition.word, None);
        editor.original = Some((definition.id, definition.revision));
        let d = &definition.fields;
        for (input, text) in editor
            .fields
            .iter_mut()
            .zip([&d.gloss, &d.part, &d.example, &d.source, &d.passage])
        {
            input.insert(text);
        }
        editor
    }

    pub fn is_definition(&self) -> bool {
        matches!(self.kind, Kind::Definition)
    }

    pub fn edit(language: Language, word: &str, note: &Note) -> Self {
        let mut editor = Self::new(language, word, note.sense.as_ref());
        editor.original = Some((note.id, note.revision));
        editor.active = note
            .fields
            .fields()
            .iter()
            .position(|(_, text)| !text.is_empty())
            .unwrap_or(0);
        for (field, (_, text)) in editor.fields.iter_mut().zip(note.fields.fields()) {
            field.insert(text);
        }
        editor
    }

    pub fn set_passage(&mut self, passage: &str) {
        self.fields[2].insert(passage);
    }

    pub fn paste(&mut self, text: &str) {
        self.error = None;
        if self.is_definition() && self.active == 1 {
            self.fields[self.active].paste(text);
        } else {
            self.fields[self.active].insert(&super::input::plain_text(text));
        }
    }

    fn save(&self) -> anyhow::Result<SavedItem> {
        let store = Bookmarks::locate(self.language)?;
        let value = |i: usize| self.fields[i].text.trim().to_owned();
        match &self.kind {
            Kind::Note(sense) => store
                .save_note(
                    &self.word,
                    sense.as_ref(),
                    self.original,
                    &NoteFields {
                        body: value(0),
                        source: value(1),
                        passage: value(2),
                        sentence: value(3),
                    },
                )
                .map(SavedItem::Note),
            Kind::Definition => store
                .save_definition(
                    &self.word,
                    self.original,
                    &DefinitionFields {
                        gloss: value(0),
                        part: value(1),
                        example: value(2),
                        source: value(3),
                        passage: value(4),
                    },
                )
                .map(SavedItem::Definition),
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        self.error = None;
        match key.code {
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                match self.save() {
                    Ok(item) => return Outcome::Saved(item),
                    Err(e) => self.error = Some(format!("{e:#}")),
                }
            }
            KeyCode::Tab => self.active = (self.active + 1) % self.fields.len(),
            KeyCode::BackTab => {
                self.active = (self.active + self.fields.len() - 1) % self.fields.len()
            }
            KeyCode::Enter if self.is_definition() && self.active == 1 => self.active += 1,
            KeyCode::Enter => self.fields[self.active].insert("\n"),
            KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End => {
                move_caret(&mut self.fields[self.active], self.width, key.code);
            }
            _ => {
                self.fields[self.active].edit(key);
            }
        }
        Outcome::Editing
    }

    pub fn draw_popup(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let bounds = area.centered(Constraint::Length(72), Constraint::Length(12));
        let action = if self.original.is_some() {
            "Edit definition"
        } else {
            "Add definition"
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().cyan())
            .padding(Padding::horizontal(1))
            .title(format!(" {action} · {} ", self.language.name()));
        let [content, footer] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)])
            .areas(block.inner(bounds));
        frame.buffer_mut().set_style(area, Style::new().dim());
        frame.render_widget(Clear, bounds);
        frame.render_widget(block, bounds);
        self.draw(frame, content, footer);
    }

    pub fn draw(&mut self, frame: &mut Frame, content: Rect, footer: Rect) {
        let sense = match &self.kind {
            Kind::Note(sense) => sense.as_ref(),
            Kind::Definition => None,
        };
        let scope_height = sense.map_or(0, |_| if content.height >= 9 { 2 } else { 1 });
        let [title, scope, tabs, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(scope_height),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(content);
        let heading = if self.is_definition() {
            self.word.clone()
        } else if self.original.is_some() {
            format!("{} · Edit note", self.word)
        } else {
            format!("{} · Add note", self.word)
        };
        frame.render_widget(Line::styled(heading, Style::new().bold().cyan()), title);
        if let Some(card) = sense {
            frame.render_widget(
                Paragraph::new(format!("{} · {}", card.part, card.gloss))
                    .wrap(Wrap { trim: false }),
                scope,
            );
        }
        let mut labels = Line::default();
        let names = self.kind.labels();
        let tab_width = names.iter().map(|s| s.width()).sum::<usize>() + 3 * (names.len() - 1);
        for (i, label) in names.iter().enumerate() {
            if usize::from(tabs.width) < tab_width && i != self.active {
                continue;
            }
            if !labels.spans.is_empty() {
                labels.push_span("   ");
            }
            let style = if i == self.active {
                Style::new().bold().underlined().cyan()
            } else if self.fields[i].text.is_empty() {
                Style::new().dim()
            } else {
                Style::new()
            };
            labels.push_span(Span::styled(*label, style));
        }
        frame.render_widget(labels, tabs);
        if !body.is_empty() {
            self.width = usize::from(body.width);
            let input = &self.fields[self.active];
            let rows = wrapped_rows(&input.text, self.width);
            let (y, x) = caret(input, &rows);
            let start = (y + 1).saturating_sub(usize::from(body.height));
            for (line, range) in rows[start..]
                .iter()
                .take(usize::from(body.height))
                .enumerate()
            {
                frame.render_widget(
                    Line::raw(&input.text[range.clone()]),
                    Rect::new(body.x, body.y + line as u16, body.width, 1),
                );
            }
            frame.set_cursor_position(Position::new(
                body.x + x.min(self.width - 1) as u16,
                body.y + (y - start) as u16,
            ));
        }
        if let Some(msg) = &self.error {
            frame.render_widget(Line::styled(msg.as_str(), Style::new().yellow()), footer);
        } else {
            draw_controls(
                frame,
                footer,
                &[("Ctrl+S", "save"), ("Tab", "field"), ("Esc", "cancel")],
            );
        }
    }
}

fn wrapped_rows(text: &str, width: usize) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut col = 0;
    for (i, g) in text.grapheme_indices(true) {
        if g == "\n" {
            rows.push(start..i);
            start = i + 1;
            col = 0;
        } else {
            if col > 0 && col + g.width() > width {
                rows.push(start..i);
                start = i;
                col = 0;
            }
            col += g.width();
        }
    }
    rows.push(start..text.len());
    if col >= width {
        rows.push(text.len()..text.len());
    }
    rows
}

fn move_caret(field: &mut Input, width: usize, key: KeyCode) {
    let rows = wrapped_rows(&field.text, width);
    let (row, x) = caret(field, &rows);
    let (target, column) = match key {
        KeyCode::Home => (row, 0),
        KeyCode::End => (row, usize::MAX),
        KeyCode::Up => (row.saturating_sub(1), x),
        _ => ((row + 1).min(rows.len() - 1), x),
    };
    let span = &rows[target];
    let mut index = span.start;
    let mut used = 0;
    // At a soft wrap, the shared byte offset belongs to the following row.
    let soft_wrap = rows
        .get(target + 1)
        .is_some_and(|next| next.start == span.end);
    for grapheme in field.text[span.clone()].graphemes(true) {
        used += grapheme.width();
        if used > column || (soft_wrap && index + grapheme.len() == span.end) {
            break;
        }
        index += grapheme.len();
    }
    field.set_cursor(index);
}

fn caret(field: &Input, rows: &[Range<usize>]) -> (usize, usize) {
    let y = rows
        .partition_point(|r| r.start <= field.cursor())
        .saturating_sub(1);
    (y, field.text[rows[y].start..field.cursor()].width())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_can_move_between_wrapped_lines_and_edit_a_multiline_paste() {
        let mut editor = Editor::new(Language::English, "café", None);
        editor.width = 4;
        editor.paste("café界\r\nend");
        editor.key(KeyCode::Home.into());
        editor.key(KeyCode::Up.into());
        editor.key(KeyCode::Up.into());
        editor.key(KeyCode::End.into());
        editor.key(KeyCode::Delete.into());
        assert_eq!(editor.fields[0].text, "caf界\nend");
        editor.key(KeyCode::Tab.into());
        editor.key(KeyCode::Char('q').into());
        assert_eq!(editor.fields[1].text, "q");
    }
}
