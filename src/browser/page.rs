use dfine::{Entry, SensePosition};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use textwrap::{Options, WordSplitter};
use unicode_width::UnicodeWidthStr;

use crate::article::{self, ArticleLine};

pub(super) struct Page {
    entry: Entry,
    full: bool,
    width: u16,
    height: usize,
    rows: Vec<Line<'static>>,
    offset: usize,
    starts: Vec<(usize, SensePosition)>,
    target: Option<SensePosition>,
    focused: Option<SensePosition>,
}

impl Page {
    pub fn new(entry: Entry, full: bool) -> Self {
        Self {
            entry,
            full,
            width: 0,
            height: 0,
            rows: Vec::new(),
            offset: 0,
            starts: Vec::new(),
            target: None,
            focused: None,
        }
    }

    pub fn entry(&self) -> &Entry {
        &self.entry
    }

    pub fn visible_sense(&self) -> SensePosition {
        self.focused
            .or_else(|| {
                self.starts
                    .iter()
                    .rev()
                    .find(|(row, _)| *row <= self.offset)
                    .or(self.starts.first())
                    .map(|(_, pos)| *pos)
            })
            .unwrap_or_default()
    }

    pub fn focus(&mut self, position: SensePosition) {
        self.target = Some(position);
        self.focused = Some(position);
    }

    pub fn focus_definition(&mut self, id: i64) {
        if let Some(section) = self
            .entry
            .sections
            .iter()
            .position(|s| s.personal.as_ref().is_some_and(|p| p.id == id))
        {
            self.focus(SensePosition { section, sense: 0 });
        }
    }

    pub fn replace(&mut self, entry: Entry) {
        let current = self.visible_sense();
        let personal = self
            .entry
            .sections
            .get(current.section)
            .and_then(|s| s.personal.as_ref())
            .map(|p| p.id);
        *self = Self::new(entry, self.full);
        if let Some(id) = personal {
            self.focus_definition(id);
        } else if self
            .entry
            .sections
            .get(current.section)
            .is_some_and(|s| current.sense < s.senses.len())
        {
            self.focus(current);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect) {
        if area.is_empty() {
            return;
        }
        if self.width != area.width {
            self.starts.clear();
            self.rows = reflow(&self.entry, self.full, area.width, &mut self.starts);
            self.width = area.width;
        }
        if let Some(target) = self.target.take()
            && let Some(&(row, _)) = self.starts.iter().find(|(_, pos)| *pos == target)
        {
            self.offset = row.saturating_sub(1);
        }
        self.height = usize::from(area.height);
        self.offset = self.offset.min(self.rows.len().saturating_sub(self.height));
        let focus_row = self.focused.and_then(|focus| {
            self.starts
                .iter()
                .find(|(_, position)| *position == focus)
                .map(|(row, _)| *row)
        });
        for (y, line) in (area.y..area.bottom()).zip(&self.rows[self.offset..]) {
            let rect = Rect::new(area.x, y, area.width, 1);
            frame.render_widget(line, rect);
            if focus_row == Some(self.offset + usize::from(y - area.y)) {
                frame.buffer_mut().set_style(rect, Style::new().cyan());
            }
        }
    }

    pub fn scroll(&mut self, delta: isize) {
        self.focused = None;
        self.offset = self
            .offset
            .saturating_add_signed(delta)
            .min(self.rows.len().saturating_sub(self.height));
    }

    pub fn page_size(&self) -> isize {
        self.height.saturating_sub(1).max(1) as isize
    }
}

fn reflow(
    entry: &Entry,
    full: bool,
    width: u16,
    starts: &mut Vec<(usize, SensePosition)>,
) -> Vec<Line<'static>> {
    let mut rows = Vec::new();
    for row in article::lines(entry, full) {
        match row {
            ArticleLine::Word(name, ipa) | ArticleLine::Part(name, ipa) => {
                let style = if matches!(row, ArticleLine::Word(..)) {
                    Style::new().cyan().bold()
                } else {
                    Style::new().bold()
                };
                let mut line = Line::styled(name.to_owned(), style);
                if let Some(ipa) = ipa {
                    line.push_span(Span::styled(format!("  {ipa}"), Style::new().dim()));
                }
                if line.width() <= usize::from(width) {
                    rows.push(line);
                } else {
                    wrap(&mut rows, width, "", &row.to_string(), style);
                }
            }
            ArticleLine::Sense(number, position, sense) => {
                starts.push((rows.len(), position));
                let prefix = if full {
                    format!("{number}. ")
                } else {
                    "• ".to_owned()
                };
                let labels: Vec<_> = sense
                    .labels
                    .iter()
                    .map(String::as_str)
                    .filter(|label| {
                        full || !matches!(
                            *label,
                            "countable"
                                | "uncountable"
                                | "transitive"
                                | "intransitive"
                                | "comparable"
                                | "not comparable"
                        )
                    })
                    .collect();
                let body = if !labels.is_empty() {
                    format!("({}) {}", labels.join(", "), sense.gloss)
                } else {
                    sense.gloss.clone()
                };
                wrap(&mut rows, width, &prefix, &body, Style::new());
            }
            ArticleLine::Example(number, example) => {
                let indent = " ".repeat(number.to_string().len() + 4);
                wrap(
                    &mut rows,
                    width,
                    &indent,
                    &format!("“{example}”"),
                    Style::new().italic(),
                );
            }
            ArticleLine::More(count) => {
                let noun = if count == 1 { "sense" } else { "senses" };
                wrap(
                    &mut rows,
                    width,
                    "",
                    &format!("{count} more {noun}"),
                    Style::new().dim(),
                );
            }
            ArticleLine::Personal(_) => {
                wrap(&mut rows, width, "", &row.to_string(), Style::new().bold())
            }
            ArticleLine::Source(_) | ArticleLine::Context(..) => {
                wrap(&mut rows, width, "", &row.to_string(), Style::new().dim())
            }
            ArticleLine::Blank => rows.push(Line::default()),
        }
    }
    rows
}

fn wrap(rows: &mut Vec<Line<'static>>, width: u16, prefix: &str, body: &str, style: Style) {
    let indent = prefix.width();
    let available = usize::from(width).saturating_sub(indent).max(1);
    let options = Options::new(available).word_splitter(WordSplitter::NoHyphenation);
    for (i, text) in textwrap::wrap(body, options).into_iter().enumerate() {
        let margin = if i == 0 {
            prefix.to_owned()
        } else {
            " ".repeat(indent)
        };
        rows.push(Line::from(vec![
            Span::styled(margin, Style::new().dim()),
            Span::styled(text.into_owned(), style),
        ]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dfine::{Section, Sense};

    #[test]
    fn preview_and_reader_wrap_with_hanging_indents() {
        let entry = Entry {
            language: dfine::Language::English,
            word: "entry".into(),
            sections: vec![Section {
                personal: None,
                part: "noun".into(),
                ipa: None,
                senses: vec![Sense {
                    gloss: "One two three four five.".into(),
                    labels: vec![],
                    example: Some("First word next word.".into()),
                    targets: vec![],
                }],
            }],
        };
        let render = |full| {
            reflow(&entry, full, 14, &mut Vec::new())
                .iter()
                .map(Line::to_string)
                .collect::<Vec<_>>()
        };
        let preview = render(false);
        assert!(preview.iter().any(|line| line == "• One two"));
        assert!(preview.iter().any(|line| line == "  three four"));
        assert!(!preview.iter().any(|line| line.contains("First")));
        let reader = render(true);
        assert!(reader.iter().any(|line| line == "1. One two"));
        assert!(reader.iter().any(|line| line == "   three four"));
        assert!(reader.iter().any(|line| line.starts_with("     “First")));
        assert!(reader.iter().all(|line| line.width() <= 14));
    }
}
