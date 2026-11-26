mod input;

use std::{io, mem};

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, List, ListState, Padding, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::article::{self, Kind};
use dfine::{Dictionary, Headword};
use input::Input;

const PAGE_SIZE: u16 = 64;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Focus {
    Search,
    Entry,
}

struct Browser<'a> {
    dict: &'a Dictionary,
    input: Input,
    focus: Focus,
    matches: Vec<Headword>,
    page_starts: Vec<Headword>,
    selection: ListState,
    suggestions: bool,
    article: Paragraph<'static>,
    scroll: u16,
    max_scroll: u16,
    page_height: u16,
}

impl<'a> Browser<'a> {
    fn new(dict: &'a Dictionary) -> Result<Self> {
        let mut app = Self {
            dict,
            input: Input::default(),
            focus: Focus::Search,
            matches: Vec::new(),
            page_starts: Vec::new(),
            selection: ListState::default(),
            suggestions: false,
            article: Paragraph::default(),
            scroll: 0,
            max_scroll: 0,
            page_height: 1,
        };
        app.search()?;
        Ok(app)
    }

    fn search(&mut self) -> Result<()> {
        self.page_starts.clear();
        self.matches = self.dict.headwords(&self.input.text, None, PAGE_SIZE)?;
        self.suggestions = self.matches.is_empty();
        if self.suggestions {
            self.matches = self.dict.suggestions(&self.input.text, 8)?;
        }
        self.selection = ListState::default();
        if !self.matches.is_empty() {
            self.selection.select(Some(0));
        }
        self.preview()
    }

    fn preview(&mut self) -> Result<()> {
        self.scroll = 0;
        self.max_scroll = 0;
        let Some(index) = self.selection.selected() else {
            self.article = Paragraph::default();
            return Ok(());
        };
        let entry = self.dict.entry(&self.matches[index])?;
        let lines: Vec<_> = article::lines(&entry, true)
            .into_iter()
            .map(|line| {
                let style = match line.kind {
                    Kind::Title => Style::new().bold().cyan(),
                    Kind::Part => Style::new().bold().yellow(),
                    Kind::Sense => Style::new(),
                    Kind::Example => Style::new().italic(),
                    Kind::Note => Style::new().dim(),
                };
                Line::styled(line.text, style)
            })
            .collect();
        self.article = Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false });
        Ok(())
    }

    fn move_selection(&mut self, delta: isize) -> Result<()> {
        let Some(current) = self.selection.selected() else {
            return Ok(());
        };
        let target = current as isize + delta;
        let mut index = target.clamp(0, self.matches.len() as isize - 1) as usize;
        if target >= self.matches.len() as isize && self.matches.len() == usize::from(PAGE_SIZE) {
            let next = self
                .dict
                .headwords(&self.input.text, self.matches.last(), PAGE_SIZE)?;
            if !next.is_empty() {
                self.page_starts.push(self.matches.pop().unwrap());
                self.matches = next;
                self.selection = ListState::default();
                index = 0;
            }
        } else if target < 0 && self.page_starts.pop().is_some() {
            self.matches =
                self.dict
                    .headwords(&self.input.text, self.page_starts.last(), PAGE_SIZE)?;
            self.selection = ListState::default();
            index = self.matches.len() - 1;
        }
        if self.selection.selected() != Some(index) {
            self.selection.select(Some(index));
            self.preview()?;
        }
        Ok(())
    }

    fn key(&mut self, key: KeyEvent) -> Result<bool> {
        if key.kind == KeyEventKind::Release {
            return Ok(true);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Ok(false);
        }
        if self.focus == Focus::Entry {
            match key.code {
                KeyCode::Esc | KeyCode::Char('/') => self.focus = Focus::Search,
                KeyCode::Char('q') => return Ok(false),
                KeyCode::Up | KeyCode::Char('k') => self.scroll = self.scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll = self.scroll.saturating_add(1),
                KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(self.page_height),
                KeyCode::PageDown | KeyCode::Char(' ') => {
                    self.scroll = self.scroll.saturating_add(self.page_height)
                }
                KeyCode::Home => self.scroll = 0,
                KeyCode::End => self.scroll = self.max_scroll,
                _ => {}
            }
            self.scroll = self.scroll.min(self.max_scroll);
        } else {
            match key.code {
                KeyCode::Esc => return Ok(false),
                KeyCode::Up => self.move_selection(-1)?,
                KeyCode::Down => self.move_selection(1)?,
                KeyCode::PageUp => self.move_selection(-(PAGE_SIZE as isize))?,
                KeyCode::PageDown => self.move_selection(PAGE_SIZE as isize)?,
                KeyCode::Enter if self.selection.selected().is_some() => self.focus = Focus::Entry,
                _ if self.input.edit(key) => self.search()?,
                _ => {}
            }
        }
        Ok(true)
    }

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area().inner(Margin::new(1, 0));
        if area.width < 12 || area.height < 7 {
            frame.render_widget(
                Paragraph::new("Enlarge terminal · Esc to return").wrap(Wrap { trim: true }),
                area,
            );
            return;
        }
        let [header, search, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        frame.render_widget(
            Line::from(vec![
                Span::styled("dfine", Style::new().bold().cyan()),
                Span::styled("   English Wiktionary", Style::new().dim()),
            ]),
            header,
        );
        self.draw_input(frame, search);
        let wide = area.width >= 66;
        if wide {
            let [list, entry] = Layout::horizontal([
                Constraint::Length((area.width / 3).clamp(20, 32)),
                Constraint::Min(1),
            ])
            .areas(body);
            self.draw_list(frame, list);
            let divider = Block::default()
                .borders(Borders::LEFT)
                .border_style(Style::new().dim())
                .padding(Padding::horizontal(1));
            let inner = divider.inner(entry);
            frame.render_widget(divider, entry);
            self.draw_entry(frame, inner);
        } else if self.focus == Focus::Search {
            self.draw_list(frame, body);
        } else {
            self.draw_entry(frame, body);
        }
        let help = match (self.focus, area.width >= 50) {
            (Focus::Search, _) => "↑↓ select   Enter read   Esc quit",
            (Focus::Entry, true) => "Esc search   ↑↓/jk scroll   PgUp/PgDn page   q quit",
            (Focus::Entry, false) => "Esc search   ↑↓ scroll   q quit",
        };
        frame.render_widget(Line::styled(help, Style::new().dim()), footer);
    }

    fn draw_input(&self, frame: &mut Frame, area: Rect) {
        let focused = self.focus == Focus::Search;
        let border_style = if focused {
            Style::new().cyan()
        } else {
            Style::new().dim()
        };
        let block = Block::bordered()
            .title(" Search ")
            .border_style(border_style)
            .padding(Padding::horizontal(1));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.is_empty() {
            return;
        }
        let (visible, column) = self.input.visible(inner.width);
        let line = if self.input.text.is_empty() {
            Line::styled("Type a word or phrase", Style::new().dim())
        } else {
            Line::raw(visible)
        };
        frame.render_widget(line, inner);
        if focused {
            frame.set_cursor_position(Position::new(inner.x + column, inner.y));
        }
    }

    fn draw_list(&mut self, frame: &mut Frame, area: Rect) {
        let [label, rows] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
        let title = if self.suggestions && !self.matches.is_empty() {
            "Did you mean?"
        } else {
            "Headwords"
        };
        frame.render_widget(Line::styled(title, Style::new().bold()), label);
        if self.matches.is_empty() {
            frame.render_widget(Paragraph::new("No matches").style(Style::new().dim()), rows);
        } else {
            let list = List::new(self.matches.iter().map(|m| m.word.as_str()))
                .highlight_symbol("› ")
                .highlight_style(Style::new().fg(Color::Black).bg(Color::Cyan).bold());
            frame.render_stateful_widget(list, rows, &mut self.selection);
        }
    }

    fn draw_entry(&mut self, frame: &mut Frame, area: Rect) {
        self.page_height = area.height.saturating_sub(1).max(1);
        self.max_scroll = self
            .article
            .line_count(area.width)
            .saturating_sub(area.height.into())
            .try_into()
            .unwrap_or(u16::MAX);
        self.scroll = self.scroll.min(self.max_scroll);
        self.article = mem::take(&mut self.article).scroll((self.scroll, 0));
        frame.render_widget(&self.article, area);
    }

    fn event_loop(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        loop {
            terminal.draw(|frame| self.draw(frame))?;
            match event::read()? {
                Event::Key(key) if !self.key(key)? => return Ok(()),
                Event::Paste(text) if self.focus == Focus::Search => {
                    let line: String = text
                        .chars()
                        .filter(|ch| !ch.is_control() || ch.is_whitespace())
                        .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
                        .collect();
                    self.input.insert(&line);
                    self.search()?;
                }
                _ => {}
            }
        }
    }
}

pub fn run(dict: &Dictionary) -> Result<()> {
    let mut app = Browser::new(dict)?;
    let result = (|| {
        let mut terminal = ratatui::try_init()?;
        crossterm::execute!(io::stdout(), EnableBracketedPaste)?;
        app.event_loop(&mut terminal)
    })();
    let paste = crossterm::execute!(io::stdout(), DisableBracketedPaste);
    let restored = ratatui::try_restore();
    result?;
    paste?;
    Ok(restored?)
}
