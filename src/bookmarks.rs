mod definitions;
mod notebook;
pub use notebook::{Note, NoteFields, PersonalWord};

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use dfine::{Entry, Language, PersonalSource, Section, Sense, SensePosition};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::storage;

#[derive(Clone, Serialize, Deserialize)]
pub struct Card {
    #[serde(default, skip_serializing_if = "Language::is_english")]
    pub language: Language,
    pub word: String,
    pub part: String,
    pub ipa: Option<String>,
    pub gloss: String,
    pub labels: Vec<String>,
    pub example: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<Box<PersonalSource>>,
}

impl Card {
    pub fn from_entry(entry: &Entry, position: SensePosition) -> Self {
        let section = &entry.sections[position.section];
        let sense = &section.senses[position.sense];
        Self {
            language: entry.language,
            word: entry.word.clone(),
            part: section.part.clone(),
            ipa: section.ipa.clone(),
            gloss: sense.gloss.clone(),
            labels: sense.labels.clone(),
            example: sense.example.clone(),
            personal: section.personal.clone(),
        }
    }

    pub fn entry(&self) -> Entry {
        Entry {
            language: self.language,
            word: self.word.clone(),
            sections: vec![Section {
                part: self.part.clone(),
                ipa: self.ipa.clone(),
                personal: self.personal.clone(),
                senses: vec![Sense {
                    gloss: self.gloss.clone(),
                    labels: self.labels.clone(),
                    example: self.example.clone(),
                    targets: vec![],
                }],
            }],
        }
    }
}

pub struct Bookmarks {
    language: Language,
    path: PathBuf,
}

impl Bookmarks {
    pub fn locate(language: Language) -> Result<Self> {
        let dir = storage::data_dir().context("cannot locate saved senses; set XDG_DATA_HOME")?;
        Ok(Self {
            language,
            path: dir.join(match language {
                Language::English => "saved.sqlite3",
                Language::Spanish => "saved-es.sqlite3",
            }),
        })
    }

    fn stores(filter: Option<Language>) -> impl Iterator<Item = Result<Self>> {
        Language::ALL
            .into_iter()
            .filter(move |&l| filter.is_none_or(|f| f == l))
            .map(Self::locate)
    }

    pub fn cards_in(filter: Option<Language>) -> Result<Vec<Card>> {
        let mut cards = Vec::new();
        for store in Self::stores(filter) {
            cards.extend(store?.list()?);
        }
        Ok(cards)
    }

    pub fn words_in(filter: Option<Language>) -> Result<Vec<(String, PersonalWord)>> {
        let mut words = Vec::new();
        for store in Self::stores(filter) {
            words.extend(store?.words()?);
        }
        words.sort_by_cached_key(|(word, data)| (dfine::lookup_key(word), data.language));
        Ok(words)
    }

    fn reader(&self) -> Result<Option<Connection>> {
        if !self.path.try_exists()? {
            return Ok(None);
        }
        Ok(Some(Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?))
    }

    fn write<T>(&self, update: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        fs::create_dir_all(self.path.parent().context("missing notebook directory")?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&self.path)?;
            let permissions = file.metadata()?.permissions();
            if permissions.mode() & 0o077 != 0 {
                file.set_permissions(fs::Permissions::from_mode(permissions.mode() & !0o077))?;
            }
        }
        let mut db = Connection::open(&self.path)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS bookmarks (card TEXT NOT NULL UNIQUE);
             CREATE TABLE IF NOT EXISTS favourites (word TEXT PRIMARY KEY, sections TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT, word TEXT NOT NULL, sense TEXT,
                body TEXT NOT NULL, source TEXT NOT NULL, passage TEXT NOT NULL, sentence TEXT NOT NULL,
                created TEXT NOT NULL DEFAULT (date('now', 'localtime')), revision INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS definitions (
                id INTEGER PRIMARY KEY AUTOINCREMENT, revision INTEGER NOT NULL DEFAULT 0,
                word TEXT NOT NULL, gloss TEXT NOT NULL, part TEXT NOT NULL, example TEXT NOT NULL,
                source TEXT NOT NULL, passage TEXT NOT NULL, UNIQUE(word, gloss)
             );"
        )?;
        let result = update(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn save(&self, card: &Card, passage: Option<&str>) -> Result<bool> {
        self.write(|db| {
            let json = serde_json::to_string(card)?;
            let added = db.execute(
                "INSERT INTO bookmarks(card) VALUES (?1) ON CONFLICT(card) DO NOTHING",
                [&json],
            )?;
            let encounter = if let Some(line) = passage.filter(|s| !s.trim().is_empty()) {
                db.execute(
                    "INSERT INTO notes(word,sense,body,source,passage,sentence)
                    SELECT ?1,?2,'','',?3,'' WHERE NOT EXISTS
                    (SELECT 1 FROM notes WHERE word=?1 AND sense=?2 AND passage=?3)",
                    rusqlite::params![card.word, json, line],
                )?
            } else {
                0
            };
            Ok(added + encounter > 0)
        })
    }

    pub fn list(&self) -> Result<Vec<Card>> {
        match self.reader()? {
            Some(db) => Self::read_cards(&db),
            None => Ok(vec![]),
        }
    }

    fn read_cards(db: &Connection) -> Result<Vec<Card>> {
        if !db.table_exists(None, "bookmarks")? {
            return Ok(vec![]);
        }
        let mut stmt = db.prepare("SELECT card FROM bookmarks ORDER BY rowid DESC")?;
        let mut rows = stmt.query([])?;
        let mut cards = Vec::new();
        while let Some(row) = rows.next()? {
            cards.push(serde_json::from_str(row.get_ref(0)?.as_str()?)?);
        }
        Ok(cards)
    }

    pub fn remove(&self, card: &Card) -> Result<()> {
        self.write(|db| {
            db.execute(
                "DELETE FROM bookmarks WHERE card = ?1",
                [serde_json::to_string(card)?],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_spanish_sense_keeps_each_distinct_encounter_once() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Bookmarks {
            language: Language::Spanish,
            path: tmp.path().join("saved-es.sqlite3"),
        };
        let card = Card {
            personal: None,
            language: Language::Spanish,
            word: "a caballo".into(),
            part: "adverb".into(),
            ipa: None,
            gloss: "on horseback".into(),
            labels: vec![],
            example: None,
        };
        let first = "Llegaron a caballo.";
        let second = "Voy a caballo.";
        assert!(store.save(&card, Some(first)).unwrap());
        assert!(!store.save(&card, Some(first)).unwrap());
        assert!(store.save(&card, Some(second)).unwrap());
        let words = store.words().unwrap();
        let (_, saved) = &words[0];
        assert_eq!(saved.language, Language::Spanish);
        assert_eq!(saved.senses.len(), 1);
        assert_eq!(saved.notes.len(), 2);
        assert_eq!(saved.notes[0].fields.passage, second);
        assert_eq!(saved.notes[1].fields.passage, first);
        assert_eq!(saved.notes[0].sense.as_ref().unwrap().gloss, card.gloss);
    }

    #[test]
    fn bookmarks_keep_distinct_examples_and_deduplicate_repeated_saves() {
        let dir = tempfile::tempdir().unwrap();
        let store = Bookmarks {
            language: Language::English,
            path: dir.path().join("saved.sqlite3"),
        };
        assert!(store.list().unwrap().is_empty());
        assert!(!store.path.exists());
        let mut card = Card {
            personal: None,
            language: Language::English,
            word: "bass".into(),
            part: "noun".into(),
            gloss: "A low tone.".into(),
            ipa: Some("/beɪs/".into()),
            labels: vec![],
            example: Some("First example.".into()),
        };
        assert!(store.save(&card, None).unwrap());
        assert!(!store.save(&card, None).unwrap());
        card.example = Some("Second example.".into());
        assert!(store.save(&card, None).unwrap());
        assert_eq!(store.list().unwrap().len(), 2);
        store.remove(&card).unwrap();
        assert_eq!(
            store.list().unwrap()[0].example.as_deref(),
            Some("First example.")
        );
    }
}
