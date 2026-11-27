use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use dfine::{Dictionary, Headword, PassageTerm};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{List, ListState, Paragraph, Wrap};

use super::{cards::split_detail, draw_controls, draw_input, input::Input, page::Page};
use crate::speech::Playback;

pub(super) enum Action {
    Stay,
    Close,
    Open(Headword, KeyCode),
    Add(String),
}

pub(super) struct Passage {
    language: dfine::Language,
    input: Input,
    original: String,
    editing: bool,
    terms: Vec<PassageTerm>,
    selection: ListState,
    preview: Option<Page>,
    pub playback: Playback,
}

impl Passage {
    pub fn new(dict: &Dictionary, text: &str) -> Result<Self> {
        let text = super::input::plain_text(text);
        let mut input = Input::default();
        input.paste(&text);
        let mut view = Self {
            language: dict.language,
            input,
            original: String::new(),
            editing: true,
            terms: vec![],
            selection: ListState::default(),
            preview: None,
            playback: Playback::Idle,
        };
        if !text.trim().is_empty() {
            view.analyse(dict, text)?;
        }
        Ok(view)
    }

    fn analyse(&mut self, dict: &Dictionary, text: String) -> Result<()> {
        self.terms = dict.passage(&text)?;
        self.original = text;
        self.editing = self.terms.is_empty();
        self.select(dict, 0)
    }

    fn select(&mut self, dict: &Dictionary, index: usize) -> Result<()> {
        self.playback = Playback::Idle;
        self.selection
            .select((index < self.terms.len()).then_some(index));
        self.preview = self
            .terms
            .get(index)
            .and_then(|term| term.word.as_ref())
            .map(|w| dict.entry(w).map(|entry| Page::new(entry, false)))
            .transpose()?;
        Ok(())
    }

    pub fn original(&self) -> &str {
        &self.original
    }

    pub fn refresh(&mut self, dict: &Dictionary) -> Result<()> {
        if !self.editing {
            let start = self.selection.selected().map_or(0, |i| self.terms[i].start);
            self.terms = dict.passage(&self.original)?;
            let index = self
                .terms
                .partition_point(|t| t.start <= start)
                .saturating_sub(1);
            self.select(dict, index)?;
        }
        Ok(())
    }

    pub fn paste(&mut self, dict: &Dictionary, text: &str) -> Result<()> {
        if self.editing && !self.input.text.is_empty() {
            self.input.paste(text);
            Ok(())
        } else {
            *self = Self::new(dict, text)?;
            Ok(())
        }
    }

    pub fn key(&mut self, dict: &Dictionary, key: KeyEvent) -> Result<Action> {
        if key.code == KeyCode::Esc {
            return Ok(Action::Close);
        }
        if self.editing {
            if key.code == KeyCode::Enter {
                self.analyse(dict, self.input.text.clone())?;
            } else {
                self.input.edit(key);
            }
            return Ok(Action::Stay);
        }
        let i = self.selection.selected().unwrap_or(0);
        match key.code {
            KeyCode::Char('e') => {
                self.editing = true;
                self.playback = Playback::Idle;
            }
            KeyCode::Up | KeyCode::Left | KeyCode::Char('k') => {
                self.select(dict, i.saturating_sub(1))?
            }
            KeyCode::Down | KeyCode::Right | KeyCode::Char('j') => {
                self.select(dict, (i + 1).min(self.terms.len() - 1))?
            }
            KeyCode::Enter | KeyCode::Char('s' | 'n' | 'f') if key.kind == KeyEventKind::Press => {
                if let Some(word) = &self.terms[i].word {
                    self.playback = Playback::Idle;
                    return Ok(Action::Open(word.clone(), key.code));
                } else if key.code == KeyCode::Enter {
                    self.playback = Playback::Idle;
                    return Ok(Action::Add(self.terms[i].text.clone()));
                }
            }
            KeyCode::Char('p') if key.kind == KeyEventKind::Press => {
                let term = &self.terms[i];
                let spelling = term.word.as_ref().map_or(&term.text, |w| &w.word);
                let local = term.word.as_ref().is_some_and(|w| !w.in_pack());
                self.playback
                    .toggle(dict.language, spelling, None, local.then_some(&[]));
            }
            _ => {}
        }
        Ok(Action::Stay)
    }

    pub fn draw(&mut self, frame: &mut Frame, content: Rect, footer: Rect) {
        if self.editing {
            let field = Rect::new(content.x, content.y, content.width, content.height.min(2));
            draw_input(frame, field, "Line", &self.input);
            draw_controls(frame, footer, &[("Enter", "explore"), ("Esc", "back")]);
            return;
        }
        let [line, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(content);
        frame.render_widget(
            Paragraph::new(self.original.as_str())
                .style(Style::new().bold())
                .wrap(Wrap { trim: false }),
            line,
        );
        let (list, preview) = split_detail(frame, body);
        let rows = self.terms.iter().map(|term| {
            Line::styled(
                term.text.as_str(),
                if term.word.is_some() {
                    Style::new()
                } else {
                    Style::new().dim()
                },
            )
        });
        frame.render_stateful_widget(
            List::new(rows)
                .highlight_symbol("› ")
                .highlight_style(Style::new().black().on_cyan()),
            list,
            &mut self.selection,
        );
        if let Some(page) = &mut self.preview {
            page.draw(frame, preview);
        } else {
            frame.render_widget(Paragraph::new("No dictionary entry"), preview);
        }
        let audio = match self.playback {
            Playback::Idle | Playback::Notice(..) => "listen",
            Playback::Playing(_) => "stop",
            Playback::Failed(_) => "retry",
        };
        if let Playback::Notice(message, _) = &self.playback {
            frame.render_widget(Line::from(message.as_str()), footer);
        } else if matches!(self.playback, Playback::Failed(_)) {
            frame.render_widget(
                Line::styled(
                    crate::speech::output_hint(self.language),
                    Style::new().yellow(),
                ),
                footer,
            );
        } else {
            let mut controls = vec![("↑↓", "select")];
            if self.preview.is_some() {
                controls.extend([
                    ("Enter", "read"),
                    ("p", audio),
                    ("s", "save"),
                    ("n", "note"),
                ]);
            } else {
                controls.extend([("Enter", "add word"), ("p", audio)]);
            }
            controls.extend([("e", "edit"), ("Esc", "back")]);
            draw_controls(frame, footer, &controls);
        }
    }
}
