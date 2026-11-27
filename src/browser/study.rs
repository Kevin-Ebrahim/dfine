use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use dfine::Language;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};

use super::{
    cards::CardList,
    draw_controls,
    editor::{Editor, Outcome, SavedItem},
    notebook::Notebook,
    quiz::Quiz,
    terminal_session,
};
use crate::bookmarks::Bookmarks;

enum Library {
    Saved(CardList),
    Words(Notebook),
}

pub enum Start {
    Saved,
    Quiz,
    Words,
}

pub(super) struct Study {
    filter: Option<Language>,
    library: Library,
    quiz: Option<Quiz>,
    editor: Option<Editor>,
    status: Option<String>,
}

impl Study {
    pub fn open(start: Start, filter: Option<Language>, word: Option<&str>) -> Self {
        let library = match start {
            Start::Words => Notebook::open(filter, filter.zip(word), false).map(Library::Words),
            _ => Self::saved(filter),
        };
        let (library, status) = match library {
            Ok(lib) => (lib, None),
            Err(e) => (
                Library::Saved(CardList::new(vec![], 0)),
                Some(format!("{e:#}")),
            ),
        };
        let mut study = Self {
            filter,
            library,
            quiz: None,
            editor: None,
            status,
        };
        if matches!(start, Start::Quiz)
            && study.status.is_none()
            && let Err(e) = study.start_quiz()
        {
            study.status = Some(format!("{e:#}"));
        }
        study
    }

    fn saved(filter: Option<Language>) -> Result<Library> {
        Ok(Library::Saved(CardList::new(
            Bookmarks::cards_in(filter)?,
            0,
        )))
    }

    fn start_quiz(&mut self) -> Result<()> {
        let quiz = Quiz::from_words(Bookmarks::words_in(self.filter)?);
        if quiz.complete() {
            self.status = Some(
                "Save a sense or write a sentence containing the word to quiz yourself.".into(),
            );
        } else {
            self.quiz = Some(quiz);
        }
        Ok(())
    }

    pub fn key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release {
            return true;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        self.status = None;
        match self.handle(key) {
            Ok(keep) => keep,
            Err(e) => {
                self.status = Some(format!("{e:#}"));
                true
            }
        }
    }

    fn handle(&mut self, key: KeyEvent) -> Result<bool> {
        if let Some(editor) = &mut self.editor {
            match editor.key(key) {
                Outcome::Editing => {}
                Outcome::Cancelled => {
                    self.editor = None;
                    if let Library::Words(book) = &mut self.library {
                        book.reload(None)?;
                    }
                }
                Outcome::Saved(item) => {
                    self.editor = None;
                    if let Library::Words(book) = &mut self.library {
                        book.reload(Some(item))?;
                    }
                    self.status = Some(
                        match item {
                            SavedItem::Note(_) => "Note saved",
                            SavedItem::Definition(_) => "Definition saved",
                        }
                        .into(),
                    );
                }
            }
        } else if let Some(quiz) = &mut self.quiz {
            match key.code {
                KeyCode::Esc => self.quiz = None,
                KeyCode::Enter if quiz.complete() => {
                    self.quiz = None;
                    self.start_quiz()?;
                }
                _ => quiz.key(key),
            }
        } else {
            match &mut self.library {
                Library::Words(book) => match key.code {
                    KeyCode::Esc | KeyCode::Char('q') if book.is_index() => return Ok(false),
                    KeyCode::Tab if book.is_index() => self.library = Self::saved(self.filter)?,
                    KeyCode::Char('r') if book.is_index() => self.start_quiz()?,
                    _ => self.editor = book.key(key.code)?,
                },
                Library::Saved(cards) => match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => return Ok(false),
                    KeyCode::Tab => {
                        self.library = Library::Words(Notebook::open(
                            self.filter,
                            cards.current().map(|c| (c.language, c.word.as_str())),
                            false,
                        )?)
                    }
                    KeyCode::Enter => self.start_quiz()?,
                    KeyCode::Char('n') => {
                        if let Some(card) = cards.current() {
                            self.editor = Some(Editor::new(card.language, &card.word, Some(card)));
                        }
                    }
                    KeyCode::Delete => {
                        if let Some(card) = cards.current() {
                            Bookmarks::locate(card.language)?.remove(card)?;
                            cards.remove_current();
                        }
                    }
                    _ => cards.key(key.code),
                },
            }
        }
        Ok(true)
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            editor.paste(text);
        } else if let Some(quiz) = &mut self.quiz {
            quiz.paste(text);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area().inner(Margin::new(1, 0));
        let [content, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
        if let Some(editor) = &mut self.editor
            && !editor.is_definition()
        {
            editor.draw(frame, content, footer);
            return;
        }
        if let Some(quiz) = &mut self.quiz {
            quiz.draw(frame, content, footer);
            return;
        }
        match &mut self.library {
            Library::Words(book) => book.draw(frame, content, footer),
            Library::Saved(cards) => {
                let [title, body] =
                    Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(content);
                frame.render_widget(
                    Line::styled(
                        format!(
                            "Saved senses{}",
                            self.filter
                                .map(super::notebook::language_suffix)
                                .unwrap_or("")
                        ),
                        Style::new().bold().cyan(),
                    ),
                    title,
                );
                if cards.current().is_some() {
                    cards.draw(frame, body, true);
                    draw_controls(
                        frame,
                        footer,
                        &[
                            ("Enter", "quiz"),
                            ("Tab", "My words"),
                            ("n", "note"),
                            ("Esc", "back"),
                            ("Del", "remove"),
                            ("↑↓", "select"),
                            ("PgUp/PgDn", "scroll"),
                        ],
                    );
                } else {
                    frame.render_widget(
                        Paragraph::new("No saved senses. Press s in an entry to save one.")
                            .wrap(Wrap { trim: false }),
                        body,
                    );
                    draw_controls(frame, footer, &[("Tab", "My words"), ("Esc", "back")]);
                }
            }
        }
        if let Some(editor) = &mut self.editor {
            editor.draw_popup(frame);
        } else if let Some(message) = &self.status {
            frame.render_widget(ratatui::widgets::Clear, footer);
            frame.render_widget(
                Line::styled(message.as_str(), Style::new().yellow()),
                footer,
            );
        }
    }
}

pub fn run(start: Start, filter: Option<Language>) -> Result<()> {
    let mut study = Study::open(start, filter, None);
    terminal_session(|terminal| {
        loop {
            terminal.draw(|frame| study.draw(frame))?;
            match event::read()? {
                Event::Key(key) if !study.key(key) => return Ok(()),
                Event::Paste(text) => study.paste(&text),
                _ => {}
            }
        }
    })
}
