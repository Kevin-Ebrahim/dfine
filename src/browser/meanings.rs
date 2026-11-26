use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use dfine::{Meaning, ReverseLookup};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListState, Paragraph, Wrap};

use super::input::Input;
use super::{draw_controls, draw_input};

enum Reply {
    Indexing,
    Results(Result<Vec<Meaning>>),
}
type Request = (String, Sender<Reply>);

pub(super) struct Meanings {
    path: PathBuf,
    input: Input,
    hits: Vec<Meaning>,
    selection: ListState,
    worker: Option<Sender<Request>>,
    reply: Option<Receiver<Reply>>,
    status: String,
}

impl Meanings {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            input: Input::default(),
            hits: vec![],
            selection: ListState::default(),
            worker: None,
            reply: None,
            status: String::new(),
        }
    }

    pub fn seed(&mut self, text: &str) {
        if self.input.text.is_empty() && !text.trim().is_empty() {
            self.input.paste(text);
            self.submit();
        }
    }

    fn submit(&mut self) {
        if self.input.text.trim().is_empty() || self.reply.is_some() {
            return;
        }
        let worker = self.worker.get_or_insert_with(|| {
            let (send, jobs) = mpsc::channel::<Request>();
            let path = self.path.clone();
            thread::spawn(move || {
                let mut index = None;
                for (text, reply) in jobs {
                    let result = (|| {
                        if index.is_none() {
                            index = Some(ReverseLookup::open(&path, || {
                                let _ = reply.send(Reply::Indexing);
                            })?);
                        }
                        index.as_ref().unwrap().search(&text, 40)
                    })();
                    let _ = reply.send(Reply::Results(result));
                }
            });
            send
        });
        let (reply, receive) = mpsc::channel();
        if worker.send((self.input.text.clone(), reply)).is_ok() {
            self.reply = Some(receive);
            self.status = "Searching definitions…".into();
        } else {
            self.worker = None;
            self.status = "Search interrupted. Press Enter to retry.".into();
        }
    }

    pub fn refresh(&mut self) -> bool {
        let Some(reply) = &self.reply else {
            return false;
        };
        match reply.try_recv() {
            Ok(Reply::Indexing) => {
                self.status = "Indexing definitions…".into();
                return true;
            }
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                self.status = "Search interrupted. Press Enter to retry.".into();
            }
            Ok(Reply::Results(Err(error))) => self.status = format!("{error:#}"),
            Ok(Reply::Results(Ok(hits))) => {
                self.hits = hits;
                if self.hits.is_empty() {
                    self.status = "No matching definitions".into();
                } else {
                    self.selection.select(Some(0));
                    self.status.clear();
                }
            }
        }
        self.reply = None;
        false
    }

    fn edited(&mut self) {
        self.hits.clear();
        self.selection = ListState::default();
        self.reply = None;
        self.status.clear();
    }

    pub fn pack_changed(&mut self) {
        self.edited();
        self.status = "The dictionary changed. Reopen dfine to read this result.".into();
    }

    pub fn paste(&mut self, text: &str) {
        self.input.paste(text);
        self.edited();
    }

    pub fn key(&mut self, key: KeyEvent) -> Option<&Meaning> {
        match key.code {
            KeyCode::Enter => {
                if let Some(i) = self.selection.selected() {
                    return self.hits.get(i);
                }
                self.submit();
            }
            KeyCode::Up => self
                .selection
                .select(self.selection.selected().map(|i| i.saturating_sub(1))),
            KeyCode::Down => self.selection.select(
                self.selection
                    .selected()
                    .map(|i| (i + 1).min(self.hits.len() - 1)),
            ),
            _ if self.input.edit(key) => self.edited(),
            _ => {}
        }
        None
    }

    pub fn draw(&mut self, frame: &mut Frame, content: Rect, footer: Rect) {
        let [input, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(content);
        draw_input(frame, input, "Meaning", &self.input);
        if !self.status.is_empty() {
            frame.render_widget(
                Paragraph::new(self.status.as_str()).wrap(Wrap { trim: false }),
                body,
            );
        }
        if let Some(i) = self.selection.selected() {
            let [list, preview] =
                Layout::vertical([Constraint::Percentage(60), Constraint::Min(1)]).areas(body);
            let rows = List::new(self.hits.iter().map(|hit| {
                Line::from(vec![
                    Span::styled(hit.word.word.as_str(), Style::new().bold()),
                    Span::raw(format!("  {}", hit.gloss)),
                ])
            }))
            .highlight_symbol("› ")
            .highlight_style(Style::new().black().on_cyan());
            frame.render_stateful_widget(rows, list, &mut self.selection);
            let hit = &self.hits[i];
            frame.render_widget(
                Paragraph::new(format!("{} · {}\n{}", hit.word.word, hit.part, hit.gloss))
                    .wrap(Wrap { trim: false }),
                preview,
            );
            draw_controls(
                frame,
                footer,
                &[
                    ("Enter", "read"),
                    ("↑↓", "select"),
                    ("Tab", "word"),
                    ("Ctrl+N", "My words"),
                ],
            );
        } else {
            draw_controls(
                frame,
                footer,
                &[
                    ("Enter", "search"),
                    ("Tab", "word"),
                    ("Esc", "back"),
                    ("Ctrl+N", "My words"),
                ],
            );
        }
    }
}
