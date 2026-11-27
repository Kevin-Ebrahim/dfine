use std::io::Write;

use anyhow::Result;
use crossterm::event::KeyCode;
use dfine::{Language, PersonalDefinition};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{List, ListState, Paragraph, Wrap};

use super::{
    cards::split_detail,
    draw_controls,
    editor::{Editor, SavedItem},
    page::Page,
};
use crate::bookmarks::{Bookmarks, Card, Note, PersonalWord};

enum Item<'a> {
    Definition(&'a PersonalDefinition),
    Note(&'a Note),
    Sense(&'a Card),
    Favourite,
}

impl Item<'_> {
    fn title(&self) -> String {
        match self {
            Self::Definition(d) => format!(
                "My definition  {}",
                d.fields.gloss.lines().next().unwrap_or_default()
            ),
            Self::Favourite => "Dictionary entry".into(),
            Self::Sense(card) if card.personal.is_some() => format!("Saved sense  {}", card.gloss),
            Self::Sense(card) => format!("{}  {}", card.part, card.gloss),
            Self::Note(note) => {
                let (field, text) = note
                    .fields
                    .fields()
                    .into_iter()
                    .find(|(_, t)| !t.is_empty())
                    .unwrap_or(("Note", ""));
                format!("{field}  {}", text.lines().next().unwrap_or_default())
            }
        }
    }

    fn text(&self) -> String {
        let mut lines = Vec::new();
        let sense = match self {
            Self::Definition(d) => {
                let f = &d.fields;
                lines.push(if f.part.is_empty() {
                    "My definition".into()
                } else {
                    format!("My definition · {}", f.part)
                });
                lines.push(f.gloss.clone());
                if !f.example.is_empty() {
                    lines.push(format!("“{}”", f.example));
                }
                for (label, text) in [("Source", &f.source), ("Passage", &f.passage)] {
                    if !text.is_empty() {
                        lines.push(format!("{label}\n{text}"));
                    }
                }
                None
            }
            Self::Note(note) => {
                lines.push(note.created.clone());
                for (label, value) in note.fields.fields() {
                    if !value.is_empty() {
                        lines.push(format!("{label}\n{value}"));
                    }
                }
                note.sense.as_ref()
            }
            Self::Sense(card) => Some(*card),
            Self::Favourite => None,
        };
        if let Some(card) = sense {
            let mut head = card.part.clone();
            if let Some(ipa) = &card.ipa {
                head.push_str(&format!("  {ipa}"));
            }
            if !card.labels.is_empty() {
                head.push_str(&format!(" · {}", card.labels.join(", ")));
            }
            lines.push(format!("{head}\n{}", card.gloss));
            if let Some(example) = &card.example {
                lines.push(format!("“{example}”"));
            }
        }
        lines.join("\n\n")
    }
}

fn items(record: &PersonalWord) -> impl Iterator<Item = Item<'_>> {
    record
        .definitions
        .iter()
        .map(Item::Definition)
        .chain(record.notes.iter().map(Item::Note))
        .chain(record.senses.iter().map(Item::Sense))
        .chain(record.favourite.then_some(Item::Favourite))
}

pub fn print(mut out: impl Write, filter: Option<Language>) -> Result<()> {
    for (i, (word, record)) in Bookmarks::words_in(filter)?.iter().enumerate() {
        if i != 0 {
            writeln!(out)?;
        }
        writeln!(
            out,
            "{}{word}{}",
            if record.favourite { "★ " } else { "" },
            language_suffix(record.language)
        )?;
        for item in items(record).filter(|item| !matches!(item, Item::Favourite)) {
            writeln!(out, "{}", item.text())?;
        }
    }
    out.flush()?;
    Ok(())
}

pub(super) fn language_suffix(language: Language) -> &'static str {
    match language {
        Language::Spanish => " · Spanish",
        Language::English => "",
    }
}

struct Detail {
    selection: ListState,
    entry: Option<Page>,
    offset: usize,
    height: usize,
    confirming: bool,
}

pub(super) struct Notebook {
    filter: Option<Language>,
    words: Vec<(String, PersonalWord)>,
    favourites_only: bool,
    selection: ListState,
    detail: Option<Detail>,
}

impl Notebook {
    pub fn open(
        filter: Option<Language>,
        preselect: Option<(Language, &str)>,
        favourites_only: bool,
    ) -> Result<Self> {
        let mut words = Bookmarks::words_in(filter)?;
        if favourites_only {
            words.retain(|(_, data)| data.favourite);
        }
        let selected = preselect
            .and_then(|(lang, word)| {
                words
                    .iter()
                    .position(|(w, data)| w == word && data.language == lang)
                    .or_else(|| {
                        let key = dfine::lookup_key(word);
                        words.iter().position(|(w, data)| {
                            data.language == lang && dfine::lookup_key(w) == key
                        })
                    })
            })
            .or_else(|| (!words.is_empty()).then_some(0));
        Ok(Self {
            words,
            filter,
            favourites_only,
            selection: ListState::default().with_selected(selected),
            detail: None,
        })
    }

    pub fn is_index(&self) -> bool {
        self.detail.is_none()
    }

    fn open_detail(&mut self, saved: Option<SavedItem>, fallback: usize) -> Result<()> {
        let Some(idx) = self.selection.selected() else {
            return Ok(());
        };
        let (word, record) = &self.words[idx];
        let index = saved
            .and_then(|saved| {
                items(record).position(|item| match (saved, item) {
                    (SavedItem::Note(id), Item::Note(n)) => n.id == id,
                    (SavedItem::Definition(id), Item::Definition(d)) => d.id == id,
                    _ => false,
                })
            })
            .unwrap_or(fallback)
            .min(items(record).count().saturating_sub(1));
        let entry = if record.favourite {
            Bookmarks::locate(record.language)?
                .favourite_entry(word, &record.definitions)?
                .map(|e| Page::new(e, true))
        } else {
            None
        };
        self.detail = Some(Detail {
            selection: ListState::default().with_selected(Some(index)),
            entry,
            offset: 0,
            height: 1,
            confirming: false,
        });
        Ok(())
    }

    fn selected_word(&self) -> Option<(Language, &str)> {
        self.selection
            .selected()
            .map(|i| (self.words[i].1.language, self.words[i].0.as_str()))
    }

    pub fn reload(&mut self, saved: Option<SavedItem>) -> Result<()> {
        let selected = self.selected_word();
        let detail_index = self.detail.as_ref().and_then(|d| d.selection.selected());
        let mut next = Self::open(self.filter, selected, self.favourites_only)?;
        if let Some(index) = detail_index
            && selected == next.selected_word()
        {
            next.open_detail(saved, index)?;
        }
        *self = next;
        Ok(())
    }

    pub fn key(&mut self, key: KeyCode) -> Result<Option<Editor>> {
        if key == KeyCode::Char('f') && self.is_index() {
            *self = Self::open(self.filter, self.selected_word(), !self.favourites_only)?;
            return Ok(None);
        }
        let Some(index) = self.selection.selected() else {
            return Ok(None);
        };
        let (word, record) = &self.words[index];
        let Some(detail) = &mut self.detail else {
            match key {
                KeyCode::Enter => self.open_detail(None, 0)?,
                KeyCode::Char('n') => {
                    return Ok(Some(Editor::new(record.language, word, None)));
                }
                _ => move_list(&mut self.selection, key, self.words.len()),
            }
            return Ok(None);
        };
        let selected = detail.selection.selected().unwrap_or(0);
        let Some(item) = items(record).nth(selected) else {
            return Ok(None);
        };
        if detail.confirming {
            detail.confirming = false;
            if key == KeyCode::Char('y') {
                let store = Bookmarks::locate(record.language)?;
                match item {
                    Item::Definition(definition) => store.remove_definition(definition)?,
                    Item::Note(note) => store.remove_note(note)?,
                    Item::Sense(card) => store.remove(card)?,
                    Item::Favourite => store.remove_favourite(word)?,
                }
                self.reload(None)?;
            }
            return Ok(None);
        }
        match key {
            KeyCode::Esc => self.detail = None,
            KeyCode::Char('n') => {
                let sense = match item {
                    Item::Sense(card) => Some(card),
                    _ => None,
                };
                return Ok(Some(Editor::new(record.language, word, sense)));
            }
            KeyCode::Char('e') => {
                return Ok(match item {
                    Item::Definition(d) => Some(Editor::edit_definition(record.language, d)),
                    Item::Note(note) => Some(Editor::edit(record.language, word, note)),
                    _ => None,
                });
            }
            KeyCode::Delete => detail.confirming = true,
            KeyCode::PageDown | KeyCode::PageUp => {
                let step =
                    detail.height.max(1) as isize * if key == KeyCode::PageUp { -1 } else { 1 };
                if matches!(item, Item::Favourite)
                    && let Some(page) = &mut detail.entry
                {
                    page.scroll(step);
                } else {
                    detail.offset = detail.offset.saturating_add_signed(step);
                }
            }
            _ => {
                move_list(&mut detail.selection, key, items(record).count());
                if detail.selection.selected() != Some(selected) {
                    detail.offset = 0;
                }
            }
        }
        Ok(None)
    }

    pub fn draw(&mut self, frame: &mut Frame, content: Rect, footer: Rect) {
        let [title, body] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(content);
        if let Some(detail) = &mut self.detail
            && let Some(index) = self.selection.selected()
        {
            let (word, record) = &self.words[index];
            let star = if record.favourite { "★ " } else { "" };
            frame.render_widget(
                Line::styled(
                    format!(
                        "My words · {star}{word}{}",
                        language_suffix(record.language)
                    ),
                    Style::new().bold().cyan(),
                ),
                title,
            );
            let (list, preview) = split_detail(frame, body);
            let rows = items(record).map(|i| i.title());
            frame.render_stateful_widget(
                List::new(rows)
                    .highlight_symbol("› ")
                    .highlight_style(Style::new().black().on_cyan()),
                list,
                &mut detail.selection,
            );
            let selected = detail
                .selection
                .selected()
                .and_then(|i| items(record).nth(i));
            let editable = matches!(selected, Some(Item::Note(_) | Item::Definition(_)));
            detail.height = usize::from(preview.height);
            if let Some(item) = &selected {
                if matches!(item, Item::Favourite) {
                    if let Some(page) = &mut detail.entry {
                        page.draw(frame, preview);
                    }
                } else {
                    let text = item.text();
                    let lines = textwrap::wrap(&text, usize::from(preview.width).max(1));
                    detail.offset = detail.offset.min(lines.len().saturating_sub(detail.height));
                    let visible: Vec<_> = lines
                        .into_iter()
                        .skip(detail.offset)
                        .take(detail.height)
                        .map(Line::raw)
                        .collect();
                    frame.render_widget(Paragraph::new(visible), preview);
                }
            }
            if detail.confirming {
                let label = match selected {
                    Some(Item::Definition(_)) => "definition",
                    Some(Item::Note(_)) => "note",
                    Some(Item::Sense(_)) => "saved sense",
                    _ => "favourite",
                };
                frame.render_widget(
                    Line::styled(
                        format!("Remove {label}?  y confirm   Esc cancel"),
                        Style::new().yellow(),
                    ),
                    footer,
                );
            } else {
                let mut controls = vec![("n", "note")];
                if editable {
                    controls.push(("e", "edit"));
                }
                controls.extend([
                    ("Esc", "back"),
                    ("Del", "remove"),
                    ("↑↓", "select"),
                    ("PgUp/PgDn", "scroll"),
                ]);
                draw_controls(frame, footer, &controls);
            }
            return;
        }
        let heading = if self.favourites_only {
            "My words · Favourites"
        } else {
            "My words"
        };
        frame.render_widget(
            Line::styled(
                format!(
                    "{heading}{}",
                    self.filter.map(language_suffix).unwrap_or("")
                ),
                Style::new().bold().cyan(),
            ),
            title,
        );
        let filter = (
            "f",
            if self.favourites_only {
                "all words"
            } else {
                "favourites"
            },
        );
        if self.words.is_empty() {
            let hint = if self.favourites_only {
                "Press f in a dictionary entry to add a favourite."
            } else {
                "Press f to favourite a word or n to add a note in the reader."
            };
            frame.render_widget(Paragraph::new(hint).wrap(Wrap { trim: false }), body);
            draw_controls(
                frame,
                footer,
                &[filter, ("Tab", "saved senses"), ("Esc", "back")],
            );
            return;
        }
        let list = List::new(self.words.iter().map(|(word, record)| {
            let mut line = Line::raw(format!(
                "{} {word}",
                if record.favourite { "★" } else { " " }
            ));
            line.push_span(language_suffix(record.language));
            let mut counts = Vec::new();
            for (n, label) in [
                (record.definitions.len(), "definition"),
                (record.notes.len(), "note"),
                (record.senses.len(), "sense"),
            ] {
                if n != 0 {
                    counts.push(format!("{n} {label}{}", if n == 1 { "" } else { "s" }));
                }
            }
            if !counts.is_empty() {
                line.push_span(ratatui::text::Span::styled(
                    format!("  {}", counts.join(" · ")),
                    Style::new().dim(),
                ));
            }
            line
        }))
        .highlight_style(Style::new().black().on_cyan())
        .highlight_symbol("› ");
        frame.render_stateful_widget(list, body, &mut self.selection);
        draw_controls(
            frame,
            footer,
            &[
                ("Enter", "open"),
                filter,
                ("n", "note"),
                ("r", "quiz"),
                ("Tab", "saved senses"),
                ("Esc", "back"),
            ],
        );
    }
}

fn move_list(state: &mut ListState, key: KeyCode, count: usize) {
    let Some(index) = state.selected() else {
        return;
    };
    let last = count.saturating_sub(1);
    match key {
        KeyCode::Up | KeyCode::Char('k') => state.select(Some(index.saturating_sub(1))),
        KeyCode::Down | KeyCode::Char('j') => state.select(Some((index + 1).min(last))),
        KeyCode::Home => state.select(Some(0)),
        KeyCode::End => state.select(Some(last)),
        _ => {}
    }
}
