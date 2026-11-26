mod notebook;
pub use notebook::{Note, NoteFields, PersonalWord};

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use dfine::{Entry, Section, Sense, SensePosition};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::storage;

#[derive(Clone, Serialize, Deserialize)]
pub struct Card {
    pub word: String,
    pub part: String,
    pub ipa: Option<String>,
    pub gloss: String,
    pub labels: Vec<String>,
    pub example: Option<String>,
}

impl Card {
    pub fn from_entry(entry: &Entry, position: SensePosition) -> Self {
        let section = &entry.sections[position.section];
        let sense = &section.senses[position.sense];
        Self {
            word: entry.word.clone(),
            part: section.part.clone(),
            ipa: section.ipa.clone(),
            gloss: sense.gloss.clone(),
            labels: sense.labels.clone(),
            example: sense.example.clone(),
        }
    }

    pub fn entry(&self) -> Entry {
        Entry {
            word: self.word.clone(),
            sections: vec![Section {
                part: self.part.clone(),
                ipa: self.ipa.clone(),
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
    path: PathBuf,
}

impl Bookmarks {
    pub fn locate() -> Result<Self> {
        let dir = storage::data_dir().context("cannot locate saved senses; set XDG_DATA_HOME")?;
        Ok(Self {
            path: dir.join("saved.sqlite3"),
        })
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
             );"
        )?;
        let result = update(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn save(&self, card: &Card) -> Result<bool> {
        self.write(|db| {
            Ok(db.execute(
                "INSERT INTO bookmarks(card) VALUES (?1) ON CONFLICT(card) DO NOTHING",
                [serde_json::to_string(card)?],
            )? == 1)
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
    fn bookmarks_keep_distinct_examples_and_deduplicate_repeated_saves() {
        let dir = tempfile::tempdir().unwrap();
        let store = Bookmarks {
            path: dir.path().join("saved.sqlite3"),
        };
        assert!(store.list().unwrap().is_empty());
        assert!(!store.path.exists());
        let mut card = Card {
            word: "bass".into(),
            part: "noun".into(),
            gloss: "A low tone.".into(),
            ipa: Some("/beɪs/".into()),
            labels: vec![],
            example: Some("First example.".into()),
        };
        assert!(store.save(&card).unwrap());
        assert!(!store.save(&card).unwrap());
        card.example = Some("Second example.".into());
        assert!(store.save(&card).unwrap());
        assert_eq!(store.list().unwrap().len(), 2);
        store.remove(&card).unwrap();
        assert_eq!(
            store.list().unwrap()[0].example.as_deref(),
            Some("First example.")
        );
    }
}
