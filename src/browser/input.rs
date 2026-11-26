use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) fn plain_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect()
}

#[derive(Clone, Default)]
pub(super) struct Input {
    pub text: String,
    cursor: usize,
}

impl Input {
    pub fn paste(&mut self, text: &str) {
        let line: String = text
            .chars()
            .filter(|ch| !ch.is_control() || ch.is_whitespace())
            .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
            .collect();
        self.insert(&line);
    }

    pub(super) fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    fn previous(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |s| self.cursor + s.len())
    }

    /// Returns true only when the search results need refreshing.
    pub fn edit(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.text.clear();
                self.cursor = 0;
            }
            KeyCode::Char(c)
                if !c.is_control()
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.insert(c.encode_utf8(&mut [0; 4]));
            }
            KeyCode::Backspace if self.cursor > 0 => {
                let previous = self.previous();
                self.text.drain(previous..self.cursor);
                self.cursor = previous;
            }
            KeyCode::Delete if self.cursor < self.text.len() => {
                self.text.drain(self.cursor..self.next());
            }
            code => {
                self.cursor = match code {
                    KeyCode::Left => self.previous(),
                    KeyCode::Right => self.next(),
                    KeyCode::Home => 0,
                    KeyCode::End => self.text.len(),
                    _ => self.cursor,
                };
                return false;
            }
        }
        true
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, index: usize) {
        self.cursor = index;
    }

    pub fn visible(&self, width: u16) -> (&str, u16) {
        let mut start = self.cursor;
        let mut column = 0;
        for (index, grapheme) in self.text[..self.cursor].grapheme_indices(true).rev() {
            let new_column = column + grapheme.width();
            if new_column >= usize::from(width) {
                break;
            }
            column = new_column;
            start = index;
        }
        (&self.text[start..], column as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_and_scrolling_respect_grapheme_boundaries() {
        let mut input = Input::default();
        input.insert("ae\u{301}字");
        assert_eq!(input.visible(3), ("字", 2));
        input.edit(KeyCode::Left.into());
        input.edit(KeyCode::Backspace.into());
        assert_eq!(input.text, "a字");
        input.edit(KeyCode::Delete.into());
        assert_eq!(input.visible(3), ("a", 1));
    }
}
