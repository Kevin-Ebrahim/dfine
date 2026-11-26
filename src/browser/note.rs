use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dfine::Language;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{draw_controls, input::Input};
use crate::bookmarks::{Bookmarks, Card, Note, NoteFields};

pub(super) enum Outcome {
    Editing,
    Cancelled,
    Saved(i64),
}

const LABELS: [&str; 4] = ["Note", "Source", "Passage", "My sentence"];

pub(super) struct NoteEditor {
    language: Language,
    word: String,
    sense: Option<Card>,
    original: Option<(i64, i64)>,
    fields: [Input; 4],
    active: usize,
    width: usize,
    error: Option<String>,
}

impl NoteEditor {
    pub fn new(language: Language, word: &str, sense: Option<&Card>) -> Self {
        Self {
            language,
            word: word.into(),
            sense: sense.cloned(),
            original: None,
            fields: Default::default(),
            active: 0,
            width: 1,
            error: None,
        }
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
        let plain = super::input::plain_text(text);
        self.fields[self.active].insert(&plain);
    }

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        self.error = None;
        match key.code {
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let [body, source, passage, sentence] = self
                    .fields
                    .each_ref()
                    .map(|field| field.text.trim().to_owned());
                let fields = NoteFields {
                    body,
                    source,
                    passage,
                    sentence,
                };
                match Bookmarks::locate(self.language).and_then(|s| {
                    s.save_note(&self.word, self.sense.as_ref(), self.original, &fields)
                }) {
                    Ok(id) => return Outcome::Saved(id),
                    Err(e) => self.error = Some(format!("{e:#}")),
                }
            }
            KeyCode::Tab => self.active = (self.active + 1) % LABELS.len(),
            KeyCode::BackTab => self.active = (self.active + LABELS.len() - 1) % LABELS.len(),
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

    pub fn draw(&mut self, frame: &mut Frame, content: Rect, footer: Rect) {
        let scope_height = self
            .sense
            .as_ref()
            .map_or(0, |_| if content.height >= 9 { 2 } else { 1 });
        let [title, scope, tabs, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(scope_height),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(content);
        let action = if self.original.is_some() {
            "Edit note"
        } else {
            "Add note"
        };
        frame.render_widget(
            Line::styled(
                format!("{} · {action}", self.word),
                Style::new().bold().cyan(),
            ),
            title,
        );
        if let Some(card) = &self.sense {
            frame.render_widget(
                Paragraph::new(format!("{} · {}", card.part, card.gloss))
                    .wrap(Wrap { trim: false }),
                scope,
            );
        }
        let mut labels = Line::default();
        for (i, label) in LABELS.iter().enumerate() {
            if tabs.width < 40 && i != self.active {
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
        let mut editor = NoteEditor::new(Language::English, "café", None);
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
