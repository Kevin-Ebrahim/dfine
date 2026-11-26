use crossterm::event::{KeyCode, KeyEvent};
use dfine::lookup_key;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use unicode_segmentation::UnicodeSegmentation;

use super::{draw_controls, draw_input, input::Input};
use crate::bookmarks::Card;

fn clue(card: &Card) -> String {
    let answer: Vec<_> = card.word.split_word_bounds().map(lookup_key).collect();
    let tokens: Vec<_> = card.gloss.split_word_bounds().collect();
    let mut masked = String::new();
    let mut i = 0;
    while i < tokens.len() {
        if !answer.is_empty()
            && tokens.get(i..i + answer.len()).is_some_and(|window| {
                window
                    .iter()
                    .zip(&answer)
                    .all(|(token, part)| lookup_key(token) == *part)
            })
        {
            masked.push_str("____");
            i += answer.len();
        } else {
            masked.push_str(tokens[i]);
            i += 1;
        }
    }
    masked
}

#[derive(Clone, Copy)]
enum Grade {
    Correct,
    Incorrect,
    Revealed,
}

pub(super) struct Quiz {
    cards: Vec<Card>,
    index: usize,
    score: usize,
    grade: Option<Grade>,
    answer: Input,
    scroll: usize,
    height: usize,
}

impl Quiz {
    pub fn new(cards: Vec<Card>) -> Self {
        Self {
            cards,
            index: 0,
            score: 0,
            grade: None,
            answer: Input::default(),
            scroll: 0,
            height: 1,
        }
    }

    pub fn complete(&self) -> bool {
        self.index >= self.cards.len()
    }

    pub fn paste(&mut self, text: &str) {
        if !self.complete() && self.grade.is_none() {
            self.answer.paste(text);
        }
    }

    pub fn key(&mut self, key: KeyEvent) {
        if self.complete() {
            return;
        }
        match key.code {
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(self.height.max(1)),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(self.height.max(1)),
            KeyCode::Enter if self.grade.is_some() => {
                self.index += 1;
                self.grade = None;
                self.answer = Input::default();
                self.scroll = 0;
            }
            KeyCode::Enter if !self.answer.text.trim().is_empty() => {
                let correct =
                    lookup_key(&self.answer.text) == lookup_key(&self.cards[self.index].word);
                self.score += usize::from(correct);
                self.grade = Some(if correct {
                    Grade::Correct
                } else {
                    Grade::Incorrect
                });
                self.scroll = 0;
            }
            KeyCode::Tab if self.grade.is_none() => {
                self.grade = Some(Grade::Revealed);
                self.scroll = 0;
            }
            _ if self.grade.is_none() => {
                self.answer.edit(key);
            }
            _ => {}
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, content: Rect, footer: Rect) {
        if self.complete() {
            frame.render_widget(
                Line::styled(
                    format!("{} of {} correct", self.score, self.cards.len()),
                    Style::new().bold(),
                ),
                content,
            );
            draw_controls(frame, footer, &[("Enter", "quiz again"), ("Esc", "saved")]);
            return;
        }
        let card = &self.cards[self.index];
        let [heading, rest] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(content);
        frame.render_widget(
            Line::styled(
                format!("Quiz  {}/{}", self.index + 1, self.cards.len()),
                Style::new().cyan().bold(),
            ),
            heading,
        );
        let mut lines = Vec::new();
        let body = if let Some(grade) = self.grade {
            let verdict = match grade {
                Grade::Correct => "Correct",
                Grade::Incorrect => "Incorrect",
                Grade::Revealed => "Answer",
            };
            let mut heading = format!("{verdict} · {}", card.word);
            if let Some(ipa) = &card.ipa {
                heading.push_str("  ");
                heading.push_str(ipa);
            }
            lines.extend(
                textwrap::wrap(&heading, usize::from(rest.width).max(1))
                    .into_iter()
                    .map(|s| Line::styled(s.into_owned(), Style::new().bold().cyan())),
            );
            draw_controls(
                frame,
                footer,
                &[("Enter", "next"), ("Esc", "saved"), ("PgUp/PgDn", "scroll")],
            );
            rest
        } else {
            let [body, input] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).areas(rest);
            draw_input(frame, input, "Answer", &self.answer);
            draw_controls(
                frame,
                footer,
                &[("Enter", "check"), ("Tab", "reveal"), ("Esc", "saved")],
            );
            body
        };
        let width = usize::from(body.width).max(1);
        if self.grade.is_some() || lookup_key(&card.part) != lookup_key(&card.word) {
            let mut part = card.part.clone();
            if self.grade.is_some() && !card.labels.is_empty() {
                part.push_str(" · ");
                part.push_str(&card.labels.join(", "));
            }
            lines.extend(
                textwrap::wrap(&part, width)
                    .into_iter()
                    .map(|s| Line::styled(s.into_owned(), Style::new().dim())),
            );
        }
        let gloss = if self.grade.is_some() {
            card.gloss.clone()
        } else {
            clue(card)
        };
        lines.extend(
            textwrap::wrap(&gloss, width)
                .into_iter()
                .map(|s| Line::raw(s.into_owned())),
        );
        if self.grade.is_some()
            && let Some(example) = &card.example
        {
            lines.push(Line::default());
            lines.extend(
                textwrap::wrap(&format!("“{example}”"), width)
                    .into_iter()
                    .map(|s| Line::styled(s.into_owned(), Style::new().italic())),
            );
        }
        self.height = usize::from(body.height);
        self.scroll = self.scroll.min(lines.len().saturating_sub(self.height));
        frame.render_widget(Paragraph::new(lines.split_off(self.scroll)), body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(word: &str, gloss: &str) -> Card {
        Card {
            word: word.into(),
            gloss: gloss.into(),
            part: "noun".into(),
            ipa: None,
            labels: vec![],
            example: None,
        }
    }

    #[test]
    fn hide_the_saved_word_or_phrase_until_the_answer_is_checked() {
        assert_eq!(
            clue(&card("bass", "A BASS guitar or bass, unlike a bassoon.")),
            "A ____ guitar or ____, unlike a bassoon."
        );
        assert_eq!(
            clue(&card("on the fence", "Stay on the fence.")),
            "Stay ____."
        );
        let mut quiz = Quiz::new(vec![card("bass", "A fish."), card("go", "To move.")]);
        quiz.paste(" Bass ");
        quiz.key(KeyCode::Enter.into());
        assert!(matches!(quiz.grade, Some(Grade::Correct)));
        quiz.key(KeyCode::Enter.into());
        quiz.key(KeyCode::Tab.into());
        quiz.key(KeyCode::Enter.into());
        assert!(quiz.complete());
        assert_eq!(quiz.score, 1);
    }
}
