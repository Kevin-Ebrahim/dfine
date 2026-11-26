use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

use crate::{APPLICATION_ID, Entry, FORMAT_VERSION, lookup_key};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Headword {
    id: i64,
    pub word: String,
}

fn headword(row: &Row<'_>) -> rusqlite::Result<Headword> {
    Ok(Headword {
        id: row.get(0)?,
        word: row.get(1)?,
    })
}

pub struct Dictionary {
    db: Connection,
    pub snapshot: String,
    pub word_count: i64,
}

impl Dictionary {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("could not open {}", path.display()))?;
        db.pragma_update(None, "trusted_schema", false)?;
        let app_id: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
        ensure!(
            app_id == APPLICATION_ID,
            "{} is not a dfine dictionary",
            path.display()
        );
        let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        ensure!(
            version == FORMAT_VERSION,
            "unsupported dictionary format {version} (expected {FORMAT_VERSION})"
        );
        let (snapshot, word_count) =
            db.query_row("SELECT snapshot, headwords FROM metadata", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        ensure!(word_count > 0, "dictionary has no headwords");
        Ok(Self {
            db,
            snapshot,
            word_count,
        })
    }

    pub fn check_integrity(&self) -> Result<()> {
        let result: String = self
            .db
            .pragma_query_value(None, "quick_check", |row| row.get(0))?;
        ensure!(result == "ok", "damaged dictionary: {result}");
        let first = self
            .headwords("", None, 1)?
            .pop()
            .context("dictionary has no entries")?;
        self.entry(&first)?;
        Ok(())
    }

    pub fn exact(&self, query: &str) -> Result<Option<Headword>> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT id, word FROM words WHERE key = ?1
             ORDER BY word = ?2 DESC, word = ?1 DESC, id LIMIT 1",
            )?
            .query_row(params![lookup_key(query), query.trim()], headword)
            .optional()?)
    }

    pub fn entry(&self, word: &Headword) -> Result<Entry> {
        let mut stmt = self
            .db
            .prepare_cached("SELECT body FROM sections WHERE word_id = ?1 ORDER BY id")?;
        let mut rows = stmt.query([word.id])?;
        let mut sections = Vec::new();
        while let Some(row) = rows.next()? {
            sections.push(serde_json::from_str(row.get_ref(0)?.as_str()?)?);
        }
        ensure!(!sections.is_empty(), "missing entry for {}", word.word);
        Ok(Entry {
            word: word.word.clone(),
            sections,
        })
    }

    pub fn headwords(
        &self,
        query: &str,
        after: Option<&Headword>,
        limit: u16,
    ) -> Result<Vec<Headword>> {
        let mut key = lookup_key(query);
        if key.is_empty() {
            let mut stmt = self
                .db
                .prepare_cached("SELECT id, word FROM words WHERE id > ?1 ORDER BY id LIMIT ?2")?;
            return Ok(stmt
                .query_map(params![after.map_or(0, |w| w.id), limit], headword)?
                .collect::<rusqlite::Result<_>>()?);
        }
        let exact = if query.ends_with(char::is_whitespace) {
            key.push(' ');
            None
        } else {
            self.exact(query)?
        };
        let mut words = Vec::new();
        if after.is_none()
            && limit > 0
            && let Some(word) = &exact
        {
            words.push(word.clone());
        }
        // The preferred spelling is pinned before the alphabetical results.
        // When paging past it, start at the beginning of the regular index.
        let anchor = after.filter(|word| Some(*word) != exact.as_ref());
        let (start_key, start_word) = match anchor {
            Some(word) => (lookup_key(&word.word), word.word.as_str()),
            None => (key.clone(), ""),
        };
        let mut stmt = self.db.prepare_cached(
            "SELECT id, word, key FROM words WHERE (key, word) > (?1, ?2) AND id != ?3
             ORDER BY key, word LIMIT ?4",
        )?;
        let mut rows = stmt.query(params![
            start_key,
            start_word,
            exact.map_or(0, |w| w.id),
            limit
        ])?;
        while words.len() < usize::from(limit)
            && let Some(row) = rows.next()?
        {
            if !row.get_ref(2)?.as_str()?.starts_with(&key) {
                break;
            }
            words.push(headword(row)?);
        }
        Ok(words)
    }

    pub fn suggestions(&self, query: &str, limit: u16) -> Result<Vec<Headword>> {
        let letters: Vec<char> = lookup_key(query).chars().collect();
        if !(2..=48).contains(&letters.len()) {
            return Ok(Vec::new());
        }

        // One indexed probe per possible spelling, independent of dictionary size.
        // Prefer a transposition, e.g. "bnak", over an unrelated substitution.
        let mut edits = BTreeMap::new();
        let mut record = |chars: &[char], rank: u8| {
            edits
                .entry(chars.iter().collect::<String>())
                .and_modify(|best: &mut u8| *best = (*best).min(rank))
                .or_insert(rank);
        };
        for i in 0..=letters.len() {
            if i + 1 < letters.len() {
                let mut swapped = letters.clone();
                swapped.swap(i, i + 1);
                record(&swapped, 0);
            }
            if i < letters.len() {
                let mut shorter = letters.clone();
                shorter.remove(i);
                record(&shorter, 1);
            }
            for ch in ('a'..='z').chain([' ', '-', '\'']) {
                let mut longer = letters.clone();
                longer.insert(i, ch);
                record(&longer, 1);
                if i < letters.len() && letters[i] != ch {
                    let mut changed = letters.clone();
                    changed[i] = ch;
                    record(&changed, 2);
                }
            }
        }
        let variants: Vec<_> = edits.into_iter().collect();
        let mut stmt = self.db.prepare_cached(
            "SELECT w.id, w.word FROM json_each(?1) AS edit
             CROSS JOIN words AS w ON w.key = json_extract(edit.value, '$[0]')
             ORDER BY json_extract(edit.value, '$[1]'), w.id LIMIT ?2",
        )?;
        Ok(stmt
            .query_map(params![serde_json::to_string(&variants)?, limit], headword)?
            .collect::<rusqlite::Result<_>>()?)
    }
}
