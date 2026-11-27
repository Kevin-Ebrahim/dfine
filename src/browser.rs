mod cards;
mod editor;
mod input;
mod languages;
mod meanings;
pub(crate) mod notebook;
mod page;
mod passage;
mod pronunciations;
mod quiz;
mod recordings;
pub(crate) mod study;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListState, Padding, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use dfine::{Dictionary, Entry, Headword, Language, SensePosition};
use input::Input;
use pronunciations::Pronunciations;

use crate::bookmarks::Bookmarks;
use crate::speech::Playback;

const PAGE_SIZE: u16 = 64;

enum ReaderPanel {
    Article,
    FindingSounds,
    Sounds(Pronunciations),
    Save(Box<cards::SavePicker>),
}

struct Reader {
    page: page::Page,
    links: Vec<Headword>,
    link_index: usize,
    playback: Playback,
    recordings: Arc<recordings::Lookup>,
    panel: ReaderPanel,
    favourite: bool,
    notice: Option<(String, Instant)>,
}

impl Reader {
    fn listen(&mut self) {
        if matches!(self.playback, Playback::Playing(_))
            || matches!(self.panel, ReaderPanel::FindingSounds)
        {
            self.playback = Playback::Idle;
            self.panel = ReaderPanel::Article;
            return;
        }
        self.recordings.listen();
        self.panel = ReaderPanel::FindingSounds;
    }

    fn refresh(&mut self) -> Option<Duration> {
        if matches!(self.panel, ReaderPanel::FindingSounds) {
            let Some(audio) = self.recordings.ready() else {
                return Some(Duration::from_millis(25));
            };
            let entry = self.page.entry();
            let picker = Pronunciations::new(entry, self.page.visible_sense(), &audio);
            picker.play_default(entry, &mut self.playback);
            self.panel = if picker.needs_choice() {
                ReaderPanel::Sounds(picker)
            } else {
                ReaderPanel::Article
            };
        }
        let playback = self.playback.refresh();
        let notice = self
            .notice
            .as_ref()
            .and_then(|(_, end)| end.checked_duration_since(Instant::now()));
        if notice.is_none() {
            self.notice = None;
        }
        playback.into_iter().chain(notice).min()
    }

    fn notify(&mut self, message: impl Into<String>) {
        self.notice = Some((message.into(), Instant::now() + Duration::from_secs(2)));
    }

    fn toggle_favourite(&mut self) {
        let on = !self.favourite;
        match Bookmarks::locate(self.page.entry().language)
            .and_then(|s| s.set_favourite(self.page.entry(), on))
        {
            Ok(()) => {
                self.favourite = on;
                self.notify(if on {
                    "Added to favourites"
                } else {
                    "Removed from favourites"
                });
            }
            Err(e) => self.notify(format!("{e:#}")),
        }
    }

    fn note(
        &mut self,
        card: Option<&crate::bookmarks::Card>,
        passage: Option<&str>,
    ) -> editor::Editor {
        let entry = self.page.entry();
        let mut editor = editor::Editor::new(entry.language, &entry.word, card);
        if let Some(text) = passage {
            editor.set_passage(text);
        }
        self.playback = Playback::Idle;
        editor
    }

    fn panel_key(&mut self, key: KeyEvent, passage: Option<&str>) -> Option<editor::Editor> {
        if key.code == KeyCode::Esc {
            if let ReaderPanel::Sounds(picker) = &mut self.panel
                && picker.close_source()
            {
                return None;
            }
            self.panel = ReaderPanel::Article;
            self.playback = Playback::Idle;
            return None;
        }
        match &mut self.panel {
            ReaderPanel::Sounds(picker) => picker.key(key, self.page.entry(), &mut self.playback),
            ReaderPanel::Save(picker) => {
                if key.code == KeyCode::Char('n') {
                    if let Some((card, _)) = picker.chosen() {
                        let card = card.clone();
                        return Some(self.note(Some(&card), passage));
                    }
                } else if key.code != KeyCode::Enter {
                    picker.list.key(key.code);
                } else if let Some((card, position)) = picker.chosen() {
                    match Bookmarks::locate(card.language)
                        .and_then(|store| store.save(card, passage))
                    {
                        Ok(added) => {
                            self.page.focus(position);
                            self.panel = ReaderPanel::Article;
                            let message = if added {
                                "Sense saved"
                            } else {
                                "Already saved"
                            };
                            self.notify(message);
                        }
                        Err(e) => picker.error = Some(format!("{e:#}")),
                    }
                }
            }
            ReaderPanel::FindingSounds if key.code == KeyCode::Char('p') => {
                self.panel = ReaderPanel::Article
            }
            ReaderPanel::FindingSounds | ReaderPanel::Article => {}
        }
        None
    }

    fn draw_footer(&self, frame: &mut Frame, footer: Rect) -> Rect {
        let [controls, _, button] = Layout::horizontal([
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(10),
        ])
        .areas(footer);
        let label = match self.playback {
            _ if matches!(self.panel, ReaderPanel::FindingSounds) => "p Stop",
            Playback::Idle | Playback::Notice(..) => "p Listen",
            Playback::Playing(_) => "p Stop",
            Playback::Failed(_) => "p Retry",
        };
        frame.render_widget(
            Paragraph::new(label)
                .centered()
                .style(Style::new().black().on_cyan().bold()),
            button,
        );
        if matches!(self.panel, ReaderPanel::FindingSounds) {
            frame.render_widget(Line::from("Finding recordings…"), controls);
            return button;
        }
        if let Playback::Notice(message, _) = &self.playback {
            frame.render_widget(Line::from(message.as_str()), controls);
            return button;
        }
        if matches!(self.playback, Playback::Failed(_)) {
            if let Some(message) = [
                crate::speech::output_hint(self.page.entry().language),
                "No audio",
            ]
            .into_iter()
            .find(|text| text.width() <= usize::from(controls.width))
            {
                frame.render_widget(Line::styled(message, Style::new().yellow()), controls);
            }
            return button;
        }
        if let Some((message, _)) = &self.notice {
            frame.render_widget(
                Line::styled(message.as_str(), Style::new().cyan()),
                controls,
            );
            return button;
        }
        let mut keys = vec![("Esc", "back")];
        let target;
        if let Some(link) = self.links.get(self.link_index) {
            target = format!("→ {}", link.word);
            let label =
                if "Esc back   Enter ".width() + target.width() <= usize::from(controls.width) {
                    &target
                } else {
                    "follow"
                };
            keys.push(("Enter", label));
            if self.links.len() > 1 {
                keys.push(("Tab", "link"));
            }
        }
        keys.extend([
            (
                "f",
                if self.favourite {
                    "unfavourite"
                } else {
                    "favourite"
                },
            ),
            ("n", "note"),
            ("s", "save"),
            ("a", "add meaning"),
            ("m", "My words"),
            ("b", "saved"),
            ("↑↓", "scroll"),
            ("PgUp/PgDn", "page"),
            ("q", "quit"),
        ]);
        draw_controls(frame, controls, &keys);
        button
    }
}

struct Browser {
    dict: Dictionary,
    language_bar: languages::LanguageBar,
    switch_error: Option<String>,
    input: Input,
    matches: Vec<Headword>,
    page_starts: Vec<Headword>,
    selection: ListState,
    suggestions: bool,
    can_add: bool,
    editor: Option<editor::Editor>,
    preview: Option<page::Page>,
    readers: Vec<Reader>,
    recordings: recordings::Preloader,
    listen_button: Rect,
    pronunciation_popup: Rect,
    meanings: meanings::Meanings,
    by_meaning: bool,
    passage: Option<passage::Passage>,
    study: Option<study::Study>,
}

impl Browser {
    fn new(dict: Dictionary, path: &Path) -> Self {
        Self {
            dict,
            language_bar: languages::LanguageBar::default(),
            switch_error: None,
            input: Input::default(),
            matches: Vec::new(),
            page_starts: Vec::new(),
            selection: ListState::default(),
            suggestions: false,
            can_add: false,
            editor: None,
            preview: None,
            readers: Vec::new(),
            recordings: recordings::Preloader::default(),
            meanings: meanings::Meanings::new(path),
            by_meaning: false,
            passage: None,
            study: None,
            listen_button: Rect::default(),
            pronunciation_popup: Rect::default(),
        }
    }

    fn start(&mut self, initial: Option<&str>, by_meaning: bool, line: bool) -> Result<()> {
        Bookmarks::load_definitions(&mut self.dict)?;
        self.by_meaning = by_meaning;
        if line {
            self.passage = Some(passage::Passage::new(
                &self.dict,
                initial.unwrap_or_default(),
            )?);
        } else if by_meaning {
            self.meanings.seed(initial.unwrap_or_default());
        } else if let Some(term) = initial {
            self.input.paste(term);
        }
        self.search()?;
        if !line
            && !by_meaning
            && initial.is_some()
            && let Some(word) = self.dict.exact(&self.input.text)?
        {
            self.open(&word)?;
        }
        Ok(())
    }

    fn switch_from(&mut self, previous: &Self) -> Result<()> {
        Bookmarks::load_definitions(&mut self.dict)?;
        self.input = previous.input.clone();
        self.by_meaning = previous.by_meaning;
        self.meanings.input = previous.meanings.input.clone();
        self.search()?;
        if self.by_meaning {
            self.meanings.submit();
        }
        Ok(())
    }

    fn at_search(&self) -> bool {
        self.editor.is_none()
            && self.study.is_none()
            && self.readers.is_empty()
            && self.passage.is_none()
    }

    fn search(&mut self) -> Result<()> {
        self.page_starts.clear();
        self.matches = self.dict.headwords(&self.input.text, None, PAGE_SIZE)?;
        self.suggestions = self.matches.is_empty();
        self.can_add = !self.input.text.trim().is_empty()
            && (self.matches.is_empty() || self.dict.exact(&self.input.text)?.is_none());
        if self.suggestions {
            self.matches = self.dict.suggestions(&self.input.text, 8)?;
        }
        self.selection = ListState::default();
        if !self.matches.is_empty() || self.can_add {
            self.selection.select(Some(0));
        }
        self.preview()
    }

    fn preview(&mut self) -> Result<()> {
        self.preview = match self.selection.selected().and_then(|i| self.matches.get(i)) {
            Some(word) => Some(page::Page::new(self.dict.entry(word)?, false)),
            None => None,
        };
        Ok(())
    }

    fn open(&mut self, word: &Headword) -> Result<()> {
        self.read(self.dict.entry(word)?, None)
    }

    fn read(&mut self, entry: Entry, focus: Option<SensePosition>) -> Result<()> {
        let links = self.dict.related(&entry)?;
        if let Some(previous) = self.readers.last_mut() {
            previous.playback = Playback::Idle;
        }
        let favourite = Bookmarks::locate(entry.language)
            .and_then(|store| store.is_favourite(&entry.word))
            .unwrap_or(false);
        let recordings = if entry.has_dictionary_entry() {
            self.recordings.prepare(entry.language, &entry.word)
        } else {
            recordings::Lookup::local(entry.language, &entry.word)
        };
        let mut page = page::Page::new(entry, true);
        if let Some(focus) = focus {
            page.focus(focus);
        }
        self.readers.push(Reader {
            recordings,
            page,
            links,
            link_index: 0,
            playback: Playback::Idle,
            panel: ReaderPanel::Article,
            notice: None,
            favourite,
        });
        Ok(())
    }

    fn refresh_definitions(&mut self) -> Result<()> {
        if !Bookmarks::load_definitions(&mut self.dict)? {
            return Ok(());
        }
        self.search()?;
        if let Some(passage) = &mut self.passage {
            passage.refresh(&self.dict)?;
        }
        for mut reader in std::mem::take(&mut self.readers) {
            let spelling = &reader.page.entry().word;
            if let Some(word) = self.dict.exact(spelling)?
                && word.word == *spelling
            {
                let entry = self.dict.entry(&word)?;
                reader.links = self.dict.related(&entry)?;
                reader.link_index = reader.link_index.min(reader.links.len().saturating_sub(1));
                reader.page.replace(entry);
                reader.panel = ReaderPanel::Article;
                self.readers.push(reader);
            }
        }
        Ok(())
    }

    fn definition_saved(&mut self, spelling: &str, id: i64) -> Result<()> {
        self.refresh_definitions()?;
        if self.readers.is_empty() {
            if self.passage.is_some() {
                return Ok(());
            }
            if let Some(word) = self.dict.exact(spelling)? {
                self.open(&word)?;
            }
        }
        if let Some(reader) = self.readers.last_mut() {
            reader.page.focus_definition(id);
        }
        Ok(())
    }

    fn move_selection(&mut self, delta: isize) -> Result<()> {
        let Some(current) = self.selection.selected() else {
            return Ok(());
        };
        let target = current as isize + delta;
        let count = self.matches.len() + usize::from(self.can_add);
        let mut index = target.clamp(0, count as isize - 1) as usize;
        if target >= count as isize && self.matches.len() == usize::from(PAGE_SIZE) {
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
        if let Some(editor) = &mut self.editor {
            match editor.key(key) {
                editor::Outcome::Editing => {}
                editor::Outcome::Cancelled => self.editor = None,
                editor::Outcome::Saved(editor::SavedItem::Definition(id)) => {
                    let word = std::mem::take(&mut editor.word);
                    self.editor = None;
                    self.definition_saved(&word, id)?;
                }
                editor::Outcome::Saved(editor::SavedItem::Note(_)) => {
                    self.editor = None;
                    if let Some(reader) = self.readers.last_mut() {
                        reader.panel = ReaderPanel::Article;
                        reader.notify("Note saved");
                    }
                }
            }
            return Ok(true);
        }
        if let Some(study) = &mut self.study {
            if !study.key(key) {
                self.study = None;
                self.refresh_definitions()?;
                if let Some(reader) = self.readers.last_mut()
                    && let Ok(on) = Bookmarks::locate(self.dict.language)
                        .and_then(|s| s.is_favourite(&reader.page.entry().word))
                {
                    reader.favourite = on;
                }
            }
            return Ok(true);
        }
        let article = self
            .readers
            .last()
            .is_some_and(|r| matches!(r.panel, ReaderPanel::Article));
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let start = match key.code {
            KeyCode::Char('b') if ctrl || article => Some(study::Start::Saved),
            KeyCode::Char('m') if article && !ctrl => Some(study::Start::Words),
            KeyCode::Char('n') if ctrl => Some(study::Start::Words),
            _ => None,
        };
        if let Some(start) = start {
            let word = self.readers.last_mut().map(|r| {
                r.playback = Playback::Idle;
                if matches!(r.panel, ReaderPanel::FindingSounds) {
                    r.panel = ReaderPanel::Article;
                }
                r.page.entry().word.as_str()
            });
            self.study = Some(study::Study::open(start, Some(self.dict.language), word));
            return Ok(true);
        }
        if self.readers.is_empty()
            && let Some(view) = &mut self.passage
        {
            match view.key(&self.dict, key)? {
                passage::Action::Stay => {}
                passage::Action::Close => self.passage = None,
                passage::Action::Add(word) => {
                    self.editor = Some(editor::Editor::definition(
                        self.dict.language,
                        &word,
                        Some(view.original()),
                    ));
                }
                passage::Action::Open(word, action) => {
                    self.open(&word)?;
                    if action != KeyCode::Enter {
                        return self.key(action.into());
                    }
                }
            }
            return Ok(true);
        }
        if self.readers.is_empty() && ctrl && key.code == KeyCode::Char('l') {
            self.passage = Some(passage::Passage::new(&self.dict, &self.input.text)?);
            return Ok(true);
        }
        let line = self.passage.as_ref().map(passage::Passage::original);
        if let Some(reader) = self.readers.last_mut() {
            if !matches!(reader.panel, ReaderPanel::Article) {
                if key.code == KeyCode::Char('q') {
                    return Ok(false);
                }
                self.editor = reader.panel_key(key, line);
                return Ok(true);
            }
            match key.code {
                KeyCode::Esc => {
                    self.readers.pop();
                    if let Some(reader) = self.readers.last()
                        && reader.page.entry().has_dictionary_entry()
                    {
                        self.recordings.schedule(&reader.recordings);
                    }
                }
                KeyCode::Char('/') => {
                    self.readers.clear();
                    self.passage = None;
                }
                KeyCode::Char('q') => return Ok(false),
                KeyCode::Char('f')
                    if key.kind == KeyEventKind::Press && key.modifiers.is_empty() =>
                {
                    reader.toggle_favourite()
                }
                KeyCode::Char('n')
                    if key.kind == KeyEventKind::Press && key.modifiers.is_empty() =>
                {
                    self.editor = Some(reader.note(None, line));
                }
                KeyCode::Char('a')
                    if key.kind == KeyEventKind::Press && key.modifiers.is_empty() =>
                {
                    reader.playback = Playback::Idle;
                    let entry = reader.page.entry();
                    self.editor = Some(editor::Editor::definition(
                        entry.language,
                        &entry.word,
                        line,
                    ));
                }
                KeyCode::Char('s')
                    if key.modifiers.is_empty() && key.kind == KeyEventKind::Press =>
                {
                    reader.playback = Playback::Idle;
                    reader.panel = ReaderPanel::Save(Box::new(cards::SavePicker::new(
                        reader.page.entry(),
                        reader.page.visible_sense(),
                    )));
                }
                KeyCode::Char('p')
                    if key.kind == KeyEventKind::Press && key.modifiers.is_empty() =>
                {
                    reader.listen();
                }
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
        } else if key.code == KeyCode::Tab {
            self.by_meaning = !self.by_meaning;
            if self.by_meaning {
                self.meanings.seed(&self.input.text);
            }
        } else if self.by_meaning {
            if key.code == KeyCode::Esc {
                self.by_meaning = false;
            } else if let Some(hit) = self.meanings.key(key) {
                let position = hit.position;
                if let Some(entry) = self.dict.meaning_entry(hit)? {
                    self.read(entry, Some(position))?;
                    return Ok(true);
                }
                self.meanings.pack_changed();
            }
        } else {
            match key.code {
                KeyCode::Esc => return Ok(false),
                KeyCode::Up => self.move_selection(-1)?,
                KeyCode::Down => self.move_selection(1)?,
                KeyCode::PageUp => self.move_selection(-(PAGE_SIZE as isize))?,
                KeyCode::PageDown => self.move_selection(PAGE_SIZE as isize)?,
                KeyCode::Enter => {
                    if let Some(word) = self
                        .selection
                        .selected()
                        .and_then(|i| self.matches.get(i))
                        .cloned()
                    {
                        self.open(&word)?;
                    } else if self.can_add {
                        let spelling = self
                            .input
                            .text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        self.editor = Some(editor::Editor::definition(
                            self.dict.language,
                            &spelling,
                            None,
                        ));
                    }
                }
                _ if self.input.edit(key) => self.search()?,
                _ => {}
            }
        }
        Ok(true)
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Result<()> {
        if self.at_search() {
            let key = match mouse.kind {
                MouseEventKind::ScrollUp => KeyCode::Up,
                MouseEventKind::ScrollDown => KeyCode::Down,
                _ => return Ok(()),
            };
            self.key(key.into())?;
            return Ok(());
        }
        if self.study.is_some() || self.editor.is_some() {
            return Ok(());
        }
        let Some(reader) = self.readers.last_mut() else {
            return Ok(());
        };
        if let ReaderPanel::Sounds(picker) = &mut reader.panel {
            if self
                .pronunciation_popup
                .contains(Position::new(mouse.column, mouse.row))
            {
                picker.mouse(mouse, reader.page.entry(), &mut reader.playback);
            } else if !self.pronunciation_popup.is_empty()
                && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            {
                reader.panel = ReaderPanel::Article;
                reader.playback = Playback::Idle;
            }
            return Ok(());
        }
        if !matches!(
            reader.panel,
            ReaderPanel::Article | ReaderPanel::FindingSounds
        ) {
            return Ok(());
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left)
                if self
                    .listen_button
                    .contains(Position::new(mouse.column, mouse.row)) =>
            {
                reader.listen();
            }
            MouseEventKind::ScrollDown => reader.page.scroll(3),
            MouseEventKind::ScrollUp => reader.page.scroll(-3),
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, frame: &mut Frame) {
        self.draw_content(frame);
        if let Some(editor) = &mut self.editor
            && editor.is_definition()
        {
            editor.draw_popup(frame);
        }
    }

    fn draw_content(&mut self, frame: &mut Frame) {
        self.listen_button = Rect::default();
        self.pronunciation_popup = Rect::default();
        self.language_bar = languages::LanguageBar::default();
        let area = frame.area().inner(Margin::new(1, 0));
        if area.width < 12 || area.height < 4 {
            frame.render_widget(
                Paragraph::new("Enlarge terminal").wrap(Wrap { trim: true }),
                area,
            );
            return;
        }
        if let Some(study) = &mut self.study {
            study.draw(frame);
            return;
        }
        let [content, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
        if let Some(editor) = &mut self.editor
            && !editor.is_definition()
        {
            editor.draw(frame, content, footer);
            return;
        }
        if let Some(reader) = self.readers.last_mut() {
            if let ReaderPanel::Save(picker) = &mut reader.panel {
                let [heading, body] =
                    Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(content);
                frame.render_widget(
                    Line::styled(
                        format!("{} · Save a sense", reader.page.entry().word),
                        Style::new().bold().cyan(),
                    ),
                    heading,
                );
                picker.list.draw(frame, body, false);
                if let Some(error) = &picker.error {
                    frame
                        .render_widget(Line::styled(error.as_str(), Style::new().yellow()), footer);
                } else {
                    draw_controls(
                        frame,
                        footer,
                        &[
                            ("Enter", "save"),
                            ("n", "note"),
                            ("Esc", "back"),
                            ("↑↓", "choose"),
                            ("PgUp/PgDn", "scroll"),
                        ],
                    );
                }
                return;
            }
            reader.page.draw(frame, content);
            if let ReaderPanel::Sounds(picker) = &mut reader.panel {
                self.pronunciation_popup =
                    picker.draw(frame, reader.page.entry(), &reader.playback, area);
            } else {
                self.listen_button = reader.draw_footer(frame, footer);
            }
            return;
        }

        if let Some(view) = &mut self.passage {
            view.draw(frame, content, footer);
            return;
        }
        let [header, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(content);
        let field = self.language_bar.draw(frame, header, self.dict.language);
        if self.by_meaning {
            draw_input(frame, field, "Meaning", &self.meanings.input);
            self.meanings.draw(frame, body, footer);
            return;
        }
        draw_input(frame, field, "Search", &self.input);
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
        let adding = self.can_add && self.selection.selected() == Some(self.matches.len());
        draw_controls(
            frame,
            footer,
            &[
                ("↑↓", "select"),
                ("Enter", if adding { "add word" } else { "read" }),
                ("Tab", "meaning"),
                ("Ctrl+L", "line"),
                ("Ctrl+N", "My words"),
                ("Ctrl+B", "saved"),
                ("Esc", "quit"),
            ],
        );
    }

    fn draw_list(&mut self, frame: &mut Frame, mut rows: Rect) {
        if self.suggestions {
            let [label, list] =
                Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(rows);
            let heading = if self.matches.is_empty() {
                "No matches"
            } else {
                "Did you mean?"
            };
            frame.render_widget(Line::styled(heading, Style::new().bold()), label);
            rows = list;
        }
        let add = self.can_add.then(|| {
            Line::styled(
                format!("Add “{}”", self.input.text.trim()),
                Style::new().cyan(),
            )
        });
        let list = List::new(
            self.matches
                .iter()
                .map(|m| Line::raw(m.word.as_str()))
                .chain(add),
        )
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

    fn event_loop(
        &mut self,
        terminal: &mut DefaultTerminal,
        mouse_enabled: &mut bool,
    ) -> Result<Option<Language>> {
        loop {
            let capture = self.at_search()
                || (self.editor.is_none()
                    && self.study.is_none()
                    && self
                        .readers
                        .last()
                        .is_some_and(|r| !matches!(r.panel, ReaderPanel::Save(_))));
            capture_mouse(capture, mouse_enabled)?;
            let timeout = if let Some(reader) = self.readers.last_mut() {
                reader.refresh()
            } else {
                self.passage.as_mut().and_then(|p| p.playback.refresh())
            };
            let timeout = if self.study.is_none()
                && self.by_meaning
                && self.readers.is_empty()
                && self.meanings.refresh()
            {
                Some(Duration::from_millis(80))
            } else {
                timeout
            };
            terminal.draw(|frame| {
                self.draw(frame);
                if let Some(message) = &self.switch_error {
                    let area = frame.area().inner(Margin::new(1, 0));
                    let footer = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
                    frame.render_widget(ratatui::widgets::Clear, footer);
                    frame.render_widget(Line::styled(message, Style::new().yellow()), footer);
                }
            })?;
            if let Some(timeout) = timeout
                && !event::poll(timeout)?
            {
                continue;
            }
            let event = event::read()?;
            if self.at_search()
                && let Some(lang) = self.language_bar.requested(&event, self.dict.language)
            {
                return Ok(Some(lang));
            }
            if matches!(event, Event::Key(_) | Event::Paste(_)) {
                self.switch_error = None;
            }
            match event {
                Event::Key(key) if !self.key(key)? => return Ok(None),
                Event::Mouse(mouse) => self.mouse(mouse)?,
                Event::Paste(text) => {
                    if let Some(editor) = &mut self.editor {
                        editor.paste(&text);
                    } else if let Some(study) = &mut self.study {
                        study.paste(&text);
                    } else if !self.readers.is_empty() {
                        continue;
                    } else if let Some(view) = &mut self.passage {
                        view.paste(&self.dict, &text)?;
                    } else if self.by_meaning {
                        self.meanings.paste(&text);
                    } else if self.dict.language == dfine::Language::Spanish
                        && self.input.text.is_empty()
                        && text.unicode_words().nth(1).is_some()
                    {
                        self.passage = Some(passage::Passage::new(&self.dict, &text)?);
                    } else {
                        self.input.paste(&text);
                        self.search()?;
                    }
                }
                _ => {}
            }
        }
    }
}

fn draw_input(frame: &mut Frame, area: Rect, name: &str, field: &Input) {
    let border = Block::default()
        .borders(if area.height > 1 {
            Borders::BOTTOM
        } else {
            Borders::NONE
        })
        .border_style(Style::new().dim());
    let [label, input] =
        Layout::horizontal([Constraint::Length(8), Constraint::Min(1)]).areas(border.inner(area));
    frame.render_widget(border, area);
    frame.render_widget(Line::styled(name, Style::new().bold().cyan()), label);
    if input.is_empty() {
        return;
    }
    let (visible, column) = field.visible(input.width);
    frame.render_widget(Line::raw(visible), input);
    frame.set_cursor_position(Position::new(input.x + column, input.y));
}

fn draw_controls(frame: &mut Frame, area: Rect, actions: &[(&str, &str)]) {
    let mut rows = area.rows();
    let Some(mut row) = rows.next() else {
        return;
    };
    let mut line = Line::default();
    for &(key, label) in actions {
        let width = key.width() + 1 + label.width();
        if width > usize::from(area.width) {
            continue;
        }
        if !line.spans.is_empty() {
            if line.width() + 3 + width > usize::from(area.width) {
                let Some(next) = rows.next() else {
                    continue;
                };
                frame.render_widget(std::mem::take(&mut line), row);
                row = next;
            } else {
                line.push_span("   ");
            }
        }
        line.push_span(Span::styled(key, Style::new().bold()));
        line.push_span(Span::styled(format!(" {label}"), Style::new().dim()));
    }
    frame.render_widget(line, row);
}

pub fn run(
    path: Option<PathBuf>,
    language: Option<Language>,
    initial: Option<&str>,
    by_meaning: bool,
    line: bool,
) -> Result<()> {
    let (packs, first) = languages::Packs::new(path, language)?;
    terminal_session(|terminal| {
        let mut target = first;
        let mut current: Option<Browser> = None;
        let mut mouse_enabled = false;
        loop {
            let active = current.as_ref().map(|app| app.dict.language);
            match languages::choose(terminal, &packs, target, active, &mut mouse_enabled)? {
                languages::Choice::Quit => return Ok(()),
                languages::Choice::Back => {}
                languages::Choice::Open(dict, path) => {
                    let lang = dict.language;
                    let mut next = Browser::new(dict, &path);
                    let ready = if let Some(previous) = &current {
                        next.switch_from(previous)
                    } else {
                        next.start(initial, by_meaning, line)
                    };
                    match ready {
                        Ok(()) => {
                            if (active.is_some() || lang != first)
                                && let Err(error) = crate::storage::remember_language(lang)
                            {
                                next.switch_error =
                                    Some(format!("Could not remember language · {error:#}"));
                            }
                            current = Some(next);
                        }
                        Err(error) => {
                            let Some(app) = &mut current else {
                                return Err(error);
                            };
                            app.switch_error = Some(format!("{error:#}"));
                        }
                    }
                }
            }
            let Some(app) = &mut current else {
                return Ok(());
            };
            let Some(selected) = app.event_loop(terminal, &mut mouse_enabled)? else {
                return Ok(());
            };
            target = selected;
        }
    })
}

fn capture_mouse(on: bool, enabled: &mut bool) -> Result<()> {
    if on != *enabled {
        if on {
            crossterm::execute!(io::stdout(), EnableMouseCapture)?;
        } else {
            crossterm::execute!(io::stdout(), DisableMouseCapture)?;
        }
        *enabled = on;
    }
    Ok(())
}

fn terminal_session(run: impl FnOnce(&mut DefaultTerminal) -> Result<()>) -> Result<()> {
    let result = (|| {
        let mut terminal = ratatui::try_init()?;
        crossterm::execute!(io::stdout(), EnableBracketedPaste)?;
        run(&mut terminal)
    })();
    let modes = crossterm::execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    let restored = ratatui::try_restore();
    result?;
    modes?;
    Ok(restored?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_lookup_keeps_the_best_suggestion_and_edits_the_typed_spelling() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("english.sqlite3");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/english.jsonl");
        dfine::import::build(&source, &path, "test", Language::English)?;
        let mut app = Browser::new(Dictionary::open(&path)?, &path);
        let (recordings, requests) = recordings::Preloader::observed();
        app.recordings = recordings;
        app.input.paste("bnak");
        app.search()?;
        assert_eq!(app.preview.as_ref().unwrap().entry().word, "bank");
        app.key(KeyCode::PageDown.into())?;
        app.key(KeyCode::Enter.into())?;
        assert_eq!(app.editor.as_ref().unwrap().word, "bnak");
        app.key(KeyCode::Char('q').into())?;
        app.key(KeyCode::Esc.into())?;
        assert!(app.at_search());
        assert_eq!(app.input.text, "bnak");
        assert!(app.dict.exact("bnak")?.is_none());

        app.dict
            .set_personal_definitions(vec![dfine::PersonalDefinition {
                id: 1,
                revision: 0,
                word: "bnak".into(),
                fields: dfine::DefinitionFields {
                    gloss: "our code word".into(),
                    ..Default::default()
                },
            }])?;
        app.search()?;
        app.key(KeyCode::Enter.into())?;
        let reader = app.readers.last().unwrap();
        assert_eq!(
            reader.page.entry().sections[0].senses[0].gloss,
            "our code word"
        );
        assert!(reader.recordings.ready().is_some());
        assert!(requests.try_recv().is_err());
        Ok(())
    }
}
