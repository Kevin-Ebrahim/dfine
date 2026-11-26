use std::path::PathBuf;
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{
    self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use dfine::{Dictionary, Language};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::storage::{self, PackOffer};

#[derive(Default)]
pub(super) struct LanguageBar {
    buttons: [Rect; 2],
}

impl LanguageBar {
    /// Render the switch and leave room for the search field, even on narrow terminals.
    pub fn draw(&mut self, frame: &mut Frame, header: Rect, active: Language) -> Rect {
        let compact = header.width < 48;
        let width = if compact { 4 } else { 9 };
        let hint = header.width >= 16;
        let right = width * 2 + 1 + if hint { 7 } else { 0 };
        let x = header.right().saturating_sub(right).max(header.x);
        let stacked = header.width < 28;
        let y = if stacked {
            header.bottom().saturating_sub(1)
        } else {
            header.y
        };
        let field = if stacked {
            Rect::new(header.x, header.y, header.width, 1)
        } else {
            let border = Block::default()
                .borders(Borders::BOTTOM)
                .border_style(Style::new().dim());
            frame.render_widget(border, header);
            Rect::new(
                header.x,
                header.y,
                x.saturating_sub(header.x + 1),
                header.height,
            )
        };
        for (i, lang) in Language::ALL.into_iter().enumerate() {
            let label = if compact {
                lang.code().to_uppercase()
            } else {
                lang.name().into()
            };
            let area = Rect::new(x + i as u16 * (width + 1), y, width, 1).intersection(header);
            let (text, style) = if lang == active {
                (format!("[{label}]"), Style::new().bold().cyan())
            } else {
                (format!(" {label} "), Style::new())
            };
            frame.render_widget(Line::styled(text, style), area);
            self.buttons[i] = area;
        }
        if hint {
            frame.render_widget(
                Line::styled("Alt+L", Style::new().dim()),
                Rect::new(header.right() - 5, y, 5, 1),
            );
        }
        field
    }

    pub fn requested(&self, event: &Event, active: Language) -> Option<Language> {
        match event {
            Event::Key(key)
                if key.kind == KeyEventKind::Press
                    && key.modifiers == KeyModifiers::ALT
                    && key.code == KeyCode::Char('l') =>
            {
                Some(active.other())
            }
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                let pos = Position::new(mouse.column, mouse.row);
                self.buttons
                    .iter()
                    .position(|r| r.contains(pos))
                    .map(|i| Language::ALL[i])
                    .filter(|&l| l != active)
            }
            _ => None,
        }
    }
}

pub(super) struct Packs {
    custom: Option<(Language, PathBuf)>,
}

impl Packs {
    pub fn new(path: Option<PathBuf>, requested: Option<Language>) -> Result<(Self, Language)> {
        let explicit_path = path.is_some();
        let custom = storage::dictionary_override(path)
            .map(|path| {
                let dict = if explicit_path && let Some(lang) = requested {
                    Dictionary::open_for(&path, lang)?
                } else {
                    Dictionary::open(&path)?
                };
                Ok::<_, anyhow::Error>((dict.language, path))
            })
            .transpose()?;
        let custom_lang = custom.as_ref().map(|(lang, _)| *lang);
        let preferred = requested.or_else(|| {
            if explicit_path {
                custom_lang
            } else {
                storage::tui_language().or(custom_lang)
            }
        });
        let packs = Self { custom };
        let first = match preferred {
            Some(lang) => lang,
            None if packs.path(Language::English)?.is_none()
                && packs.path(Language::Spanish)?.is_some() =>
            {
                Language::Spanish
            }
            None => Language::English,
        };
        Ok((packs, first))
    }

    fn path(&self, language: Language) -> Result<Option<PathBuf>> {
        if let Some((lang, path)) = &self.custom {
            if *lang == language {
                return Ok(Some(path.clone()));
            }
            let sibling = path.with_file_name(language.pack());
            if sibling != *path && sibling.try_exists()? {
                return Ok(Some(sibling));
            }
        }
        storage::available(language)
    }
}

pub(super) enum Choice {
    Open(Dictionary, PathBuf),
    Back,
    Quit,
}

enum DialogAction {
    Select(Language),
    Back,
    Quit,
}

pub(super) fn choose(
    terminal: &mut DefaultTerminal,
    packs: &Packs,
    mut target: Language,
    current: Option<Language>,
    mouse_enabled: &mut bool,
) -> Result<Choice> {
    loop {
        if current == Some(target) {
            return Ok(Choice::Back);
        }
        let available = packs.path(target).and_then(|path| {
            path.map(|p| Ok((Dictionary::open_for(&p, target)?, p)))
                .transpose()
        });
        let problem = match available {
            Ok(Some((dict, path))) => return Ok(Choice::Open(dict, path)),
            Ok(None) => None,
            Err(error) => Some(format!("{error:#}")),
        };
        super::capture_mouse(true, mouse_enabled)?;
        match install_prompt(terminal, target, problem, current.is_some())? {
            DialogAction::Select(language) => target = language,
            DialogAction::Back => return Ok(Choice::Back),
            DialogAction::Quit => return Ok(Choice::Quit),
        }
    }
}

enum Stage {
    Checking,
    Confirm(PackOffer),
    Installing(String),
    Failed(String),
}

enum Update {
    Offer(PackOffer),
    Progress(String),
    Installed,
}

impl Stage {
    fn draw(
        &self,
        frame: &mut Frame,
        bar: &mut LanguageBar,
        language: Language,
        can_go_back: bool,
    ) -> [Rect; 2] {
        let working = matches!(self, Self::Installing(_));
        let mut primary = Rect::default();
        let area = frame.area().inner(Margin::new(1, 0));
        if area.width < 12 || area.height < 4 {
            frame.render_widget("Enlarge terminal", area);
            return [Rect::default(); 2];
        }
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let title = if working {
            header
        } else {
            bar.draw(frame, header, language)
        };
        frame.render_widget(
            Line::styled(
                format!("{} dictionary", language.name()),
                Style::new().bold().cyan(),
            ),
            title,
        );
        let (message, action) = match self {
            Stage::Checking => ("Checking pack size…".to_owned(), None),
            Stage::Confirm(offer) => (
                format!(
                    "{} ({})\n{}",
                    offer.action(),
                    offer.size(),
                    offer.location()
                ),
                Some("Enter install"),
            ),
            Stage::Installing(message) => (message.clone(), None),
            Stage::Failed(message) => (message.clone(), Some("Enter retry")),
        };
        frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: false }), body);
        let mut x = footer.x;
        if let Some(label) = action {
            primary = Rect::new(x, footer.y, label.len() as u16, 1).intersection(footer);
            frame.render_widget(Line::styled(label, Style::new().bold().cyan()), primary);
            x = primary.right() + 2;
        }
        let label = if working {
            "Ctrl+C quit"
        } else if can_go_back {
            "Esc back"
        } else {
            "Esc quit"
        };
        let back = Rect::new(x, footer.y, label.len() as u16, 1).intersection(footer);
        frame.render_widget(Line::styled(label, Style::new().dim()), back);
        [primary, back]
    }
}

fn install_prompt(
    terminal: &mut DefaultTerminal,
    language: Language,
    problem: Option<String>,
    can_go_back: bool,
) -> Result<DialogAction> {
    let (tx, mut updates) = mpsc::channel::<Result<Update>>();
    let mut stage = match problem {
        Some(message) => Stage::Failed(message),
        None => {
            thread::spawn(move || {
                let _ = tx.send(PackOffer::prepare(language).map(Update::Offer));
            });
            Stage::Checking
        }
    };
    loop {
        while matches!(stage, Stage::Checking | Stage::Installing(_)) {
            stage = match updates.try_recv() {
                Ok(Ok(Update::Offer(offer))) => Stage::Confirm(offer),
                Ok(Ok(Update::Progress(message))) => Stage::Installing(message),
                Ok(Ok(Update::Installed)) => return Ok(DialogAction::Select(language)),
                Ok(Err(e)) => Stage::Failed(format!("{e:#}")),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => Stage::Failed("Installation interrupted".into()),
            };
        }
        let mut buttons = [Rect::default(); 2];
        let mut bar = LanguageBar::default();
        terminal.draw(|frame| buttons = stage.draw(frame, &mut bar, language, can_go_back))?;
        let [primary, back] = buttons;
        let working = matches!(stage, Stage::Installing(_));
        if matches!(stage, Stage::Checking | Stage::Installing(_))
            && !event::poll(Duration::from_millis(80))?
        {
            continue;
        }
        let event = event::read()?;
        if !working && let Some(next) = bar.requested(&event, language) {
            return Ok(DialogAction::Select(next));
        }
        let accept = match event {
            Event::Key(k) if k.kind == KeyEventKind::Press => match k.code {
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Ok(DialogAction::Quit);
                }
                KeyCode::Esc | KeyCode::Char('n') if !working => return Ok(DialogAction::Back),
                KeyCode::Enter | KeyCode::Char('y') => true,
                _ => false,
            },
            Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
                let p = Position::new(m.column, m.row);
                if back.contains(p) {
                    return Ok(if working {
                        DialogAction::Quit
                    } else {
                        DialogAction::Back
                    });
                }
                primary.contains(p)
            }
            _ => false,
        };
        if accept {
            match stage {
                Stage::Failed(_) => return Ok(DialogAction::Select(language)),
                Stage::Confirm(offer) => {
                    stage =
                        Stage::Installing(format!("Installing {} dictionary…", language.name()));
                    let (tx, rx) = mpsc::channel();
                    updates = rx;
                    thread::spawn(move || {
                        let result = offer.install(|s| {
                            let _ = tx.send(Ok(Update::Progress(s.into())));
                        });
                        let _ = tx.send(result.map(|_| Update::Installed));
                    });
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{Browser, draw_input, input::Input};
    use crossterm::event::{KeyEvent, MouseEvent};
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn language_buttons_leave_the_query_visible_and_accept_clicks_at_each_size() -> Result<()> {
        for width in [80, 38, 24, 14] {
            let mut terminal = Terminal::new(TestBackend::new(width, 3))?;
            let mut bar = LanguageBar::default();
            let mut query = Input::default();
            query.paste("pie");
            terminal.draw(|frame| {
                let field = bar.draw(frame, Rect::new(0, 0, width, 2), Language::English);
                draw_input(frame, field, "Search", &query);
            })?;
            let buffer = terminal.backend().buffer();
            let rows: Vec<String> = (0..2)
                .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
                .collect();
            assert!(rows[0].contains("pie"));
            let english = if width >= 48 { "[English]" } else { "[EN]" };
            let spanish = if width >= 48 { "Spanish" } else { "ES" };
            let (row, label) = rows
                .iter()
                .enumerate()
                .find(|(_, s)| s.contains(english))
                .unwrap();
            let click = Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: label.find(spanish).unwrap() as u16,
                row: row as u16,
                modifiers: KeyModifiers::NONE,
            });
            assert_eq!(
                bar.requested(&click, Language::English),
                Some(Language::Spanish)
            );
        }
        let bar = LanguageBar::default();
        let alt_l = Event::Key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::ALT));
        assert_eq!(
            bar.requested(&alt_l, Language::Spanish),
            Some(Language::English)
        );
        let letter = Event::Key(KeyCode::Char('l').into());
        assert_eq!(bar.requested(&letter, Language::English), None);
        Ok(())
    }

    #[test]
    fn switching_reopens_a_shared_word_in_the_new_language_and_keeps_the_caret() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("words.jsonl");
        std::fs::write(
            &source,
            concat!(
                r#"{"word":"pie","lang_code":"en","pos":"noun","senses":[{"glosses":["pastry"]}]}"#,
                "\n",
                r#"{"word":"pan","lang_code":"es","pos":"noun","senses":[{"glosses":["bread"]}]}"#,
                "\n",
                r#"{"word":"pie","lang_code":"es","pos":"noun","senses":[{"glosses":["foot"]}]}"#,
                "\n",
            ),
        )?;
        let browser = |language: Language| -> Result<_> {
            let path = dir.path().join(language.pack());
            dfine::import::build(&source, &path, "sample", language)?;
            let mut browser = Browser::new(Dictionary::open_for(&path, language)?, &path);
            let (preloader, requests) = crate::browser::recordings::Preloader::observed();
            browser.recordings = preloader;
            Ok((browser, requests))
        };
        let (mut english, english_requests) = browser(Language::English)?;
        english.start(None, false, false)?;
        for letter in "pie".chars() {
            english.key(KeyCode::Char(letter).into())?;
        }
        english.key(KeyCode::Left.into())?;
        assert_eq!(
            english.preview.as_ref().unwrap().entry().sections[0].senses[0].gloss,
            "pastry"
        );
        assert!(english_requests.try_recv().is_err());
        let (mut spanish, spanish_requests) = browser(Language::Spanish)?;
        spanish.switch_from(&english)?;
        assert_eq!(spanish.input.text, "pie");
        assert_eq!(spanish.input.cursor(), 2);
        assert!(spanish_requests.try_recv().is_err());
        spanish.key(KeyCode::Enter.into())?;
        let reader = spanish.readers.last().unwrap();
        let request = spanish_requests.try_recv()?.upgrade().unwrap();
        assert!(std::sync::Arc::ptr_eq(&request, &reader.recordings));
        let entry = reader.page.entry();
        assert_eq!(entry.language, Language::Spanish);
        assert_eq!(entry.sections[0].senses[0].gloss, "foot");
        Ok(())
    }
}
