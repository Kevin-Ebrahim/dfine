mod passage;
mod personal;
pub use passage::PassageTerm;
mod reverse;
mod spanish;
pub use reverse::{Meaning, ReverseLookup};

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};

use crate::{APPLICATION_ID, Entry, FORMAT_VERSION, Language, PersonalDefinition, lookup_key};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Headword {
    id: i64,
    pub word: String,
}

impl Headword {
    pub fn in_pack(&self) -> bool {
        self.id > 0
    }
}

fn headword(row: &Row<'_>) -> rusqlite::Result<Headword> {
    Ok(Headword {
        id: row.get(0)?,
        word: row.get(1)?,
    })
}

pub struct Dictionary {
    db: Connection,
    has_accent_index: bool,
    personal: BTreeMap<String, Vec<PersonalDefinition>>,
    pub language: Language,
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
            version == 1 || version == FORMAT_VERSION,
            "unsupported dictionary format {version} (expected {FORMAT_VERSION})"
        );
        let (snapshot, word_count) =
            db.query_row("SELECT snapshot, headwords FROM metadata", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        ensure!(word_count > 0, "dictionary has no headwords");
        let language = if version == 1 {
            Language::English
        } else {
            let code: String = db.query_row("SELECT language FROM metadata", [], |r| r.get(0))?;
            Language::ALL
                .into_iter()
                .find(|l| l.code() == code)
                .context("unsupported dictionary language")?
        };
        let has_accent_index =
            language == Language::Spanish && db.table_exists(None, "accent_spellings")?;
        Ok(Self {
            db,
            has_accent_index,
            personal: BTreeMap::new(),
            language,
            snapshot,
            word_count,
        })
    }

    pub fn open_for(path: &Path, language: Language) -> Result<Self> {
        let dict = Self::open(path)?;
        ensure!(
            dict.language == language,
            "expected a {} pack, found {}",
            language.name(),
            dict.language.name()
        );
        Ok(dict)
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

    fn unquoted<'a>(&self, query: &'a str) -> &'a str {
        if self.language == Language::Spanish {
            query
                .trim()
                .trim_matches(|c| "¿¡?!.,;:…«»“”‘’()[]—\"".contains(c))
                .trim()
        } else {
            query
        }
    }

    pub fn exact(&self, query: &str) -> Result<Option<Headword>> {
        if let Some(word) = self.exact_spelling(query)? {
            return Ok(Some(word));
        }
        let bare = self.unquoted(query);
        if !bare.is_empty()
            && bare != query
            && let Some(word) = self.exact_spelling(bare)?
        {
            return Ok(Some(word));
        }
        let mut choices = self.accent_spellings(&lookup_key(bare))?.into_iter();
        let Some(first) = choices.next() else {
            return Ok(None);
        };
        let spelling = lookup_key(&first.word);
        Ok(choices
            .all(|w| lookup_key(&w.word) == spelling)
            .then_some(first))
    }

    fn exact_spelling(&self, query: &str) -> Result<Option<Headword>> {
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
        self.complete_entry(self.raw_entry(word)?)
    }

    fn complete_entry(&self, mut entry: Entry) -> Result<Entry> {
        if self.language == Language::Spanish {
            self.spanish_readings(&mut entry)?;
        }
        if let Some(definitions) = self.personal.get(&entry.word) {
            entry
                .sections
                .extend(definitions.iter().map(PersonalDefinition::section));
        }
        Ok(entry)
    }

    pub fn meaning_entry(&self, hit: &Meaning) -> Result<Option<Entry>> {
        let Some(word) = self.exact(&hit.word.word)? else {
            return Ok(None);
        };
        if word.word != hit.word.word {
            return Ok(None);
        }
        let raw = self.raw_entry(&word)?;
        let pos = hit.position;
        let matches = raw.sections.get(pos.section).is_some_and(|section| {
            section.part == hit.part
                && section
                    .senses
                    .get(pos.sense)
                    .is_some_and(|s| s.gloss == hit.gloss)
        });
        if !matches {
            return Ok(None);
        }
        self.complete_entry(raw).map(Some)
    }

    fn raw_entry(&self, word: &Headword) -> Result<Entry> {
        let mut stmt = self
            .db
            .prepare_cached("SELECT body FROM sections WHERE word_id = ?1 ORDER BY id")?;
        let mut rows = stmt.query([word.id])?;
        let mut sections = Vec::new();
        while let Some(row) = rows.next()? {
            sections.push(serde_json::from_str(row.get_ref(0)?.as_str()?)?);
        }
        ensure!(
            !sections.is_empty() || (!word.in_pack() && self.personal.contains_key(&word.word)),
            "missing entry for {}",
            word.word
        );
        Ok(Entry {
            language: self.language,
            word: word.word.clone(),
            sections,
        })
    }

    pub fn related(&self, entry: &Entry) -> Result<Vec<Headword>> {
        let mut seen = HashSet::new();
        let mut related = Vec::new();
        for target in entry
            .sections
            .iter()
            .filter(|section| section.personal.is_none())
            .flat_map(|section| &section.senses)
            .flat_map(|sense| sense.references())
        {
            if seen.insert(target)
                && let Some(word) = self.exact(target)?
                && word.word != entry.word
                && !related.contains(&word)
            {
                related.push(word);
            }
        }
        Ok(related)
    }

    pub fn headwords(
        &self,
        query: &str,
        after: Option<&Headword>,
        limit: u16,
    ) -> Result<Vec<Headword>> {
        let mut key = lookup_key(self.unquoted(query));
        if key.is_empty() {
            let mut stmt = self
                .db
                .prepare_cached("SELECT id, word FROM words WHERE id > ?1 ORDER BY id LIMIT ?2")?;
            return Ok(stmt
                .query_map(params![after.map_or(i64::MIN, |w| w.id), limit], headword)?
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
        let key = lookup_key(self.unquoted(query));
        let letters: Vec<char> = key.chars().collect();
        if limit == 0 || !(2..=48).contains(&letters.len()) {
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
            for ch in ('a'..='z').chain([' ', '-', '\'']).chain(
                if self.language == Language::Spanish {
                    "áéíóúüñ"
                } else {
                    ""
                }
                .chars(),
            ) {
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
        let variants: Vec<_> = edits.keys().collect();
        let mut stmt = self.db.prepare_cached(
            "SELECT id, word, key FROM words WHERE key IN (SELECT value FROM json_each(?1))",
        )?;
        let mut ranked: Vec<_> = stmt
            .query_map([serde_json::to_string(&variants)?], |row| {
                let word = headword(row)?;
                let spelling = row.get_ref(2)?.as_str()?;
                let case_mismatch = (word.word == spelling) != (query.trim() == key);
                Ok(((edits[spelling], case_mismatch, word.id), word))
            })?
            .collect::<rusqlite::Result<_>>()?;
        ranked.sort_unstable_by_key(|(rank, _)| *rank);
        let mut candidates: Vec<_> = ranked
            .into_iter()
            .take(usize::from(limit) * 2)
            .map(|(_, word)| word)
            .collect();
        if candidates.is_empty() && letters.len() >= 5 {
            candidates = self.nearby_spellings(&key, letters.len())?;
        }
        let mut results = self.accent_spellings(&key)?;
        results.truncate(usize::from(limit));
        for word in candidates {
            if results.len() == usize::from(limit) {
                break;
            }
            let word = self.standard_spelling(word)?;
            if !results.contains(&word) {
                results.push(word);
            }
        }
        Ok(results)
    }

    fn standard_spelling(&self, mut word: Headword) -> Result<Headword> {
        let mut visited = HashSet::new();
        while visited.insert(word.id) {
            let entry = self.entry(&word)?;
            let Some(sense) = entry
                .sections
                .first()
                .filter(|section| section.personal.is_none())
                .and_then(|s| s.senses.first())
                .filter(|sense| sense.is_misspelling())
            else {
                break;
            };
            let mut next = None;
            for target in sense.references() {
                next = self.exact(target)?;
                if next.is_some() {
                    break;
                }
            }
            let Some(corrected) = next else {
                break;
            };
            word = corrected;
        }
        Ok(word)
    }

    fn nearby_spellings(&self, key: &str, length: usize) -> Result<Vec<Headword>> {
        // Compare a bounded neighbourhood around the insertion point. Both
        // halves seek into words_by_key even when a typed prefix is very common.
        let mut stmt = self.db.prepare_cached(
            "SELECT * FROM (SELECT id, word, key FROM words WHERE key < ?1 ORDER BY key DESC LIMIT 512)
             UNION ALL SELECT * FROM (SELECT id, word, key FROM words WHERE key >= ?1 ORDER BY key LIMIT 512)"
        )?;
        let mut rows = stmt.query([key])?;
        let mut matches = Vec::new();
        while let Some(row) = rows.next()? {
            let candidate = row.get_ref(2)?.as_str()?;
            if length.abs_diff(candidate.chars().count()) <= 2 {
                let distance = strsim::osa_distance(key, candidate);
                if distance <= 2 {
                    matches.push((distance, headword(row)?));
                }
            }
        }
        matches.sort_by_key(|(distance, word)| (*distance, word.id));
        Ok(matches.into_iter().map(|(_, word)| word).collect())
    }
}
