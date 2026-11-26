mod input;
mod page;

use std::io;

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListState, Padding, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};
use unicode_width::UnicodeWidthStr;

use dfine::{Dictionary, Headword};
use input::Input;

const PAGE_SIZE: u16 = 64;

struct Reader {
    page: page::Page,
    links: Vec<Headword>,
    link_index: usize,
}

struct Browser<'a> {
    dict: &'a Dictionary,
    input: Input,
    matches: Vec<Headword>,
    page_starts: Vec<Headword>,
    selection: ListState,
    suggestions: bool,
    preview: Option<page::Page>,
    readers: Vec<Reader>,
}

impl<'a> Browser<'a> {
    fn new(dict: &'a Dictionary, initial: Option<&str>) -> Result<Self> {
        let mut app = Self {
            dict,
            input: Input::default(),
            matches: Vec::new(),
            page_starts: Vec::new(),
            selection: ListState::default(),
            suggestions: false,
            preview: None,
            readers: Vec::new(),
        };
        if let Some(term) = initial {
            app.input.paste(term);
        }
        app.search()?;
        if initial.is_some()
            && let Some(word) = dict.exact(&app.input.text)?
        {
            app.open(&word)?;
        }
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
        self.preview = match self.selection.selected() {
            Some(index) => Some(page::Page::new(
                self.dict.entry(&self.matches[index])?,
                false,
            )),
            None => None,
        };
        Ok(())
    }

    fn open(&mut self, word: &Headword) -> Result<()> {
        let entry = self.dict.entry(word)?;
        let links = self.dict.related(&entry)?;
        self.readers.push(Reader {
            page: page::Page::new(entry, true),
            links,
            link_index: 0,
        });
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
        if let Some(reader) = self.readers.last_mut() {
            match key.code {
                KeyCode::Esc => {
                    self.readers.pop();
                }
                KeyCode::Char('/') => self.readers.clear(),
                KeyCode::Char('q') => return Ok(false),
                KeyCode::Enter => {
                    if let Some(word) = reader.links.get(reader.link_index).cloned() {
                        self.open(&word)?;
                    }
                }
                KeyCode::Tab if !reader.links.is_empty() => {
                    reader.link_index = (reader.link_index + 1) % reader.links.len()
                }
                KeyCode::BackTab if !reader.links.is_empty() => {
                    reader.link_index =
                        (reader.link_index + reader.links.len() - 1) % reader.links.len()
                }
                KeyCode::Up | KeyCode::Char('k') => reader.page.scroll(-1),
                KeyCode::Down | KeyCode::Char('j') => reader.page.scroll(1),
                KeyCode::PageUp => reader.page.scroll(-reader.page.page_size()),
                KeyCode::PageDown | KeyCode::Char(' ') => {
                    reader.page.scroll(reader.page.page_size())
                }
                KeyCode::Home => reader.page.scroll(isize::MIN),
                KeyCode::End => reader.page.scroll(isize::MAX),
                _ => {}
            }
        } else {
            match key.code {
                KeyCode::Esc => return Ok(false),
                KeyCode::Up => self.move_selection(-1)?,
                KeyCode::Down => self.move_selection(1)?,
                KeyCode::PageUp => self.move_selection(-(PAGE_SIZE as isize))?,
                KeyCode::PageDown => self.move_selection(PAGE_SIZE as isize)?,
                KeyCode::Enter => {
                    if let Some(index) = self.selection.selected() {
                        self.open(&self.matches[index].clone())?;
                    }
                }
                _ if self.input.edit(key) => self.search()?,
                _ => {}
            }
        }
        Ok(true)
    }

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area().inner(Margin::new(1, 0));
        if area.width < 12 || area.height < 4 {
            frame.render_widget(
                Paragraph::new("Enlarge terminal").wrap(Wrap { trim: true }),
                area,
            );
            return;
        }
        let [content, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
        if let Some(reader) = self.readers.last_mut() {
            reader.page.draw(frame, content);
            let mut keys = vec![("Esc", "back")];
            let target;
            if let Some(link) = reader.links.get(reader.link_index) {
                target = format!("→ {}", link.word);
                let label =
                    if "Esc back   Enter ".width() + target.width() <= usize::from(area.width) {
                        &target
                    } else {
                        "follow"
                    };
                keys.push(("Enter", label));
                if reader.links.len() > 1 {
                    keys.push(("Tab", "link"));
                }
            }
            keys.extend([("↑↓", "scroll"), ("PgUp/PgDn", "page"), ("q", "quit")]);
            draw_controls(frame, footer, &keys);
            return;
        }

        let [search, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(content);
        self.draw_input(frame, search);
        if area.width >= 66 {
            let [list, entry] = Layout::horizontal([
                Constraint::Length((area.width / 3).clamp(20, 32)),
                Constraint::Min(1),
            ])
            .areas(body);
            self.draw_list(frame, list);
            self.draw_preview(frame, entry, Borders::LEFT);
        } else if body.height >= 9 && self.preview.is_some() {
            let [list, entry] = Layout::vertical([
                Constraint::Length((body.height / 3).clamp(3, 6)),
                Constraint::Min(1),
            ])
            .areas(body);
            self.draw_list(frame, list);
            self.draw_preview(frame, entry, Borders::TOP);
        } else {
            self.draw_list(frame, body);
        }
        let help: &[(&str, &str)] = if self.matches.is_empty() {
            &[("Esc", "quit")]
        } else {
            &[("↑↓", "select"), ("Enter", "read"), ("Esc", "quit")]
        };
        draw_controls(frame, footer, help);
    }

    fn draw_input(&self, frame: &mut Frame, area: Rect) {
        let border = Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::new().dim());
        let [label, input] = Layout::horizontal([Constraint::Length(8), Constraint::Min(1)])
            .areas(border.inner(area));
        frame.render_widget(border, area);
        frame.render_widget(Line::styled("Search", Style::new().bold().cyan()), label);
        if input.is_empty() {
            return;
        }
        let (visible, column) = self.input.visible(input.width);
        frame.render_widget(Line::raw(visible), input);
        frame.set_cursor_position(Position::new(input.x + column, input.y));
    }

    fn draw_list(&mut self, frame: &mut Frame, mut rows: Rect) {
        if self.matches.is_empty() {
            frame.render_widget(Line::styled("No matches", Style::new().dim()), rows);
            return;
        }
        if self.suggestions {
            let [label, list] =
                Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(rows);
            frame.render_widget(Line::styled("Did you mean?", Style::new().bold()), label);
            rows = list;
        }
        let list = List::new(self.matches.iter().map(|m| m.word.as_str()))
            .highlight_symbol("› ")
            .highlight_style(Style::new().fg(Color::Black).bg(Color::Cyan).bold());
        frame.render_stateful_widget(list, rows, &mut self.selection);
    }

    fn draw_preview(&mut self, frame: &mut Frame, area: Rect, edge: Borders) {
        let divider = Block::default()
            .borders(edge)
            .padding(Padding::horizontal(1))
            .border_style(Style::new().dim());
        let inner = divider.inner(area);
        frame.render_widget(divider, area);
        if let Some(preview) = &mut self.preview {
            preview.draw(frame, inner);
        }
    }

    fn event_loop(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        loop {
            terminal.draw(|frame| self.draw(frame))?;
            match event::read()? {
                Event::Key(key) if !self.key(key)? => return Ok(()),
                Event::Paste(text) if self.readers.is_empty() => {
                    self.input.paste(&text);
                    self.search()?;
                }
                _ => {}
            }
        }
    }
}

fn draw_controls(frame: &mut Frame, area: Rect, actions: &[(&str, &str)]) {
    let mut line = Line::default();
    for &(key, label) in actions {
        let gap = if line.spans.is_empty() { "" } else { "   " };
        if line.width() + gap.len() + key.width() + 1 + label.width() <= usize::from(area.width) {
            line.push_span(gap);
            line.push_span(Span::styled(key, Style::new().bold()));
            line.push_span(Span::styled(format!(" {label}"), Style::new().dim()));
        }
    }
    frame.render_widget(line, area);
}

pub fn run(dict: &Dictionary, initial: Option<&str>) -> Result<()> {
    let mut app = Browser::new(dict, initial)?;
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
