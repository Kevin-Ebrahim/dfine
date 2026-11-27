use anyhow::Result;
use rusqlite::OptionalExtension;
use unicode_segmentation::UnicodeSegmentation;

use super::{Dictionary, Headword};
use crate::lookup_key;

pub struct PassageTerm {
    pub start: usize,
    pub text: String,
    pub word: Option<Headword>,
}

impl Dictionary {
    /// Prefer the longest attested expression at each position. Stop extending a
    /// span as soon as its prefix disappears from the indexed vocabulary.
    pub fn passage(&self, line: &str) -> Result<Vec<PassageTerm>> {
        let words: Vec<_> = line.unicode_word_indices().collect();
        let mut terms = Vec::new();
        let mut prefix = self
            .db
            .prepare_cached("SELECT key FROM words WHERE key >= ?1 ORDER BY key LIMIT 1")?;
        let mut start = 0;
        while start < words.len() {
            let (offset, first) = words[start];
            let mut matched = None;
            let mut end = start;
            loop {
                let stop = words[end].0 + words[end].1.len();
                let span = &line[offset..stop];
                if let Some(word) = self.exact(span)? {
                    matched = Some((end + 1, span, word));
                }
                let Some(&(next, _)) = words.get(end + 1) else {
                    break;
                };
                let gap = &line[stop..next];
                let separator =
                    if gap.chars().all(char::is_whitespace) && !gap.contains(['\n', '\r']) {
                        " "
                    } else if matches!(gap, "-" | "'" | "’") {
                        gap
                    } else {
                        break;
                    };
                let key = format!("{}{separator}", lookup_key(span));
                let next_key: Option<String> = prefix.query_row([&key], |r| r.get(0)).optional()?;
                if !next_key.is_some_and(|k| k.starts_with(&key)) {
                    if !self.has_accent_index {
                        break;
                    }
                    let plain: String = key.chars().map(crate::language::unaccent).collect();
                    let next: Option<String> = self
                        .db
                        .prepare_cached(
                            "SELECT key FROM accent_spellings WHERE key >= ?1 ORDER BY key LIMIT 1",
                        )?
                        .query_row([&plain], |r| r.get(0))
                        .optional()?;
                    if !next.is_some_and(|k| k.starts_with(&plain)) {
                        break;
                    }
                }
                end += 1;
            }
            if let Some((next, span, word)) = matched {
                terms.push(PassageTerm {
                    start: offset,
                    text: span.into(),
                    word: Some(word),
                });
                start = next;
            } else {
                terms.push(PassageTerm {
                    start: offset,
                    text: first.into(),
                    word: None,
                });
                start += 1;
            }
        }
        Ok(terms)
    }
}
