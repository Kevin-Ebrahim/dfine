use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};

use super::{cards::CardList, draw_controls, quiz::Quiz, terminal_session};
use crate::bookmarks::Bookmarks;

pub(super) struct Study {
    library: CardList,
    quiz: Option<Quiz>,
    status: Option<String>,
}

impl Study {
    pub fn open(start_quiz: bool) -> Self {
        let (cards, status) = match Bookmarks::locate().and_then(|s| s.list(false)) {
            Ok(cards) => (cards, None),
            Err(e) => (vec![], Some(format!("{e:#}"))),
        };
        let mut study = Self {
            library: CardList::new(cards, 0),
            quiz: None,
            status,
        };
        if start_quiz
            && study.status.is_none()
            && let Err(e) = study.start_quiz()
        {
            study.status = Some(format!("{e:#}"));
        }
        study
    }

    fn start_quiz(&mut self) -> Result<()> {
        let cards = Bookmarks::locate()?.list(true)?;
        if !cards.is_empty() {
            self.quiz = Some(Quiz::new(cards));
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
        if let Some(quiz) = &mut self.quiz {
            match key.code {
                KeyCode::Esc => self.quiz = None,
                KeyCode::Enter if quiz.complete() => {
                    self.quiz = None;
                    if let Err(e) = self.start_quiz() {
                        self.status = Some(format!("{e:#}"));
                    }
                }
                _ => quiz.key(key),
            }
        } else {
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => return false,
                KeyCode::Enter => {
                    if let Err(e) = self.start_quiz() {
                        self.status = Some(format!("{e:#}"));
                    }
                }
                KeyCode::Delete => {
                    if let Some(card) = self.library.current() {
                        match Bookmarks::locate().and_then(|s| s.remove(card)) {
                            Ok(()) => self.library.remove_current(),
                            Err(e) => self.status = Some(format!("{e:#}")),
                        }
                    }
                }
                _ => self.library.key(key.code),
            }
        }
        true
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(quiz) = &mut self.quiz {
            quiz.paste(text);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area().inner(Margin::new(1, 0));
        let [content, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
        if let Some(quiz) = &mut self.quiz {
            quiz.draw(frame, content, footer);
            return;
        }
        let [title, body] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(content);
        frame.render_widget(
            Line::styled("Saved senses", Style::new().bold().cyan()),
            title,
        );
        if self.library.current().is_some() {
            self.library.draw(frame, body, true);
            draw_controls(
                frame,
                footer,
                &[
                    ("Enter", "quiz"),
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
            draw_controls(frame, footer, &[("Esc", "back")]);
        }
        if let Some(error) = &self.status {
            frame.render_widget(Line::styled(error.as_str(), Style::new().yellow()), footer);
        }
    }
}

pub fn run(quiz: bool) -> Result<()> {
    let mut study = Study::open(quiz);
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
