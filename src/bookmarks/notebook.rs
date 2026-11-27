use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use dfine::{Entry, Language, PersonalDefinition};
use rusqlite::{OptionalExtension, params};

use super::{Bookmarks, Card};

#[derive(Default)]
pub struct NoteFields {
    pub body: String,
    pub source: String,
    pub passage: String,
    pub sentence: String,
}

impl NoteFields {
    pub fn fields(&self) -> [(&'static str, &str); 4] {
        [
            ("Note", &self.body),
            ("Source", &self.source),
            ("Passage", &self.passage),
            ("My sentence", &self.sentence),
        ]
    }
}

pub struct Note {
    pub id: i64,
    pub revision: i64,
    pub created: String,
    pub sense: Option<Card>,
    pub fields: NoteFields,
}

#[derive(Default)]
pub struct PersonalWord {
    pub language: Language,
    pub favourite: bool,
    pub senses: Vec<Card>,
    pub notes: Vec<Note>,
    pub definitions: Vec<PersonalDefinition>,
}

impl Bookmarks {
    pub fn words(&self) -> Result<Vec<(String, PersonalWord)>> {
        let mut words = BTreeMap::<String, PersonalWord>::new();
        let Some(mut db) = self.reader()? else {
            return Ok(vec![]);
        };
        let tx = db.transaction()?;
        for definition in Self::read_definitions(&tx)? {
            words
                .entry(definition.word.clone())
                .or_default()
                .definitions
                .push(definition);
        }
        if tx.table_exists(None, "favourites")? {
            let mut stmt = tx.prepare("SELECT word FROM favourites")?;
            for row in stmt.query_map([], |r| r.get(0))? {
                words.entry(row?).or_default().favourite = true;
            }
        }
        for card in Self::read_cards(&tx)? {
            words
                .entry(card.word.clone())
                .or_default()
                .senses
                .push(card);
        }
        if tx.table_exists(None, "notes")? {
            let mut stmt = tx.prepare(
                "SELECT word, id, revision, created, sense, body, source, passage, sentence
                 FROM notes ORDER BY id DESC",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let sense: Option<String> = row.get(4)?;
                words.entry(row.get(0)?).or_default().notes.push(Note {
                    id: row.get(1)?,
                    revision: row.get(2)?,
                    created: row.get(3)?,
                    sense: sense.as_deref().map(serde_json::from_str).transpose()?,
                    fields: NoteFields {
                        body: row.get(5)?,
                        source: row.get(6)?,
                        passage: row.get(7)?,
                        sentence: row.get(8)?,
                    },
                });
            }
        }
        tx.commit()?;
        Ok(words
            .into_iter()
            .map(|(word, mut data)| {
                data.language = self.language;
                (word, data)
            })
            .collect())
    }

    pub fn is_favourite(&self, word: &str) -> Result<bool> {
        let Some(db) = self.reader()? else {
            return Ok(false);
        };
        if !db.table_exists(None, "favourites")? {
            return Ok(false);
        }
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM favourites WHERE word = ?1)",
            [word],
            |r| r.get(0),
        )?)
    }

    pub fn set_favourite(&self, entry: &Entry, on: bool) -> Result<()> {
        if !on {
            return self.remove_favourite(&entry.word);
        }
        self.write(|db| {
            let packed: Vec<_> = entry.sections.iter().filter(|s| s.personal.is_none()).collect();
            db.execute(
                "INSERT INTO favourites (word, sections) VALUES (?1, ?2) ON CONFLICT(word) DO NOTHING",
                params![entry.word, serde_json::to_string(&packed)?],
            )?;
            Ok(())
        })
    }

    pub fn remove_favourite(&self, word: &str) -> Result<()> {
        self.write(|db| {
            db.execute("DELETE FROM favourites WHERE word = ?1", [word])?;
            Ok(())
        })
    }

    pub fn favourite_entry(
        &self,
        word: &str,
        definitions: &[PersonalDefinition],
    ) -> Result<Option<Entry>> {
        let Some(db) = self.reader()? else {
            return Ok(None);
        };
        if !db.table_exists(None, "favourites")? {
            return Ok(None);
        }
        let sections: Option<String> = db
            .query_row(
                "SELECT sections FROM favourites WHERE word = ?1",
                [word],
                |r| r.get(0),
            )
            .optional()?;
        sections
            .map(|json| {
                let mut sections: Vec<_> = serde_json::from_str(&json)?;
                sections.extend(definitions.iter().map(PersonalDefinition::section));
                Ok(Entry {
                    language: self.language,
                    word: word.to_owned(),
                    sections,
                })
            })
            .transpose()
    }

    pub fn save_note(
        &self,
        word: &str,
        sense: Option<&Card>,
        original: Option<(i64, i64)>,
        fields: &NoteFields,
    ) -> Result<i64> {
        ensure!(
            fields
                .fields()
                .iter()
                .any(|(_, text)| !text.trim().is_empty()),
            "Enter a note, source, passage or sentence."
        );
        self.write(|db| {
            if let Some((id, revision)) = original {
                let count = db.execute(
                    "UPDATE notes SET body = ?1, source = ?2, passage = ?3, sentence = ?4,
                     revision = revision + 1 WHERE id = ?5 AND revision = ?6 AND word = ?7",
                    params![
                        fields.body,
                        fields.source,
                        fields.passage,
                        fields.sentence,
                        id,
                        revision,
                        word
                    ],
                )?;
                ensure!(
                    count == 1,
                    "This note changed elsewhere. Reopen it before editing."
                );
                return Ok(id);
            }
            db.execute(
                "INSERT INTO notes (word, sense, body, source, passage, sentence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    word,
                    sense.map(serde_json::to_string).transpose()?,
                    fields.body,
                    fields.source,
                    fields.passage,
                    fields.sentence
                ],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn remove_note(&self, note: &Note) -> Result<()> {
        self.write(|db| {
            let count = db.execute(
                "DELETE FROM notes WHERE id=?1 AND revision=?2",
                params![note.id, note.revision],
            )?;
            ensure!(
                count == 1,
                "This note changed elsewhere. Reopen it before removing it."
            );
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn legacy_bookmarks_and_personal_notes_keep_their_own_meanings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Bookmarks {
            language: Language::English,
            path: dir.path().join("saved.sqlite3"),
        };
        let db = Connection::open(&store.path)?;
        db.execute_batch("CREATE TABLE bookmarks (card TEXT NOT NULL UNIQUE)")?;
        db.execute("INSERT INTO bookmarks VALUES (?1)", [r#"{"word":"Polish","part":"adjective","ipa":null,"gloss":"Of Poland.","labels":[],"example":"Polish music."}"#])?;
        drop(db);
        let mut words = store.words()?;
        let card = words[0].1.senses.pop().unwrap();
        assert_eq!(card.example.as_deref(), Some("Polish music."));
        let word = card.entry();
        store.set_favourite(&word, true)?;
        store.set_favourite(&word, true)?;
        assert_eq!(
            store.favourite_entry("Polish", &[])?.unwrap().sections[0].senses[0].gloss,
            "Of Poland."
        );
        let encounter = NoteFields {
            passage: "A Polish song.\nI recognised the melody.".into(),
            ..Default::default()
        };
        store.save_note("Polish", Some(&card), None, &encounter)?;
        store.save_note(
            "polish",
            None,
            None,
            &NoteFields {
                source: "Workshop".into(),
                ..Default::default()
            },
        )?;
        store.remove(&card)?;
        store.set_favourite(&word, false)?;
        let words = store.words()?;
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].0, "Polish");
        assert_eq!(words[1].0, "polish");
        assert!(!words[0].1.favourite && words[0].1.senses.is_empty());
        assert_eq!(
            words[0].1.notes[0].sense.as_ref().unwrap().gloss,
            "Of Poland."
        );
        assert_eq!(words[0].1.notes[0].fields.passage, encounter.passage);
        assert!(words[1].1.notes[0].sense.is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&store.path)?.permissions().mode() & 0o077,
                0
            );
        }
        Ok(())
    }

    #[test]
    fn stale_editors_cannot_overwrite_or_remove_a_newer_note() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Bookmarks {
            language: Language::English,
            path: dir.path().join("saved.sqlite3"),
        };
        assert!(
            store
                .save_note("wry", None, None, &NoteFields::default())
                .is_err()
        );
        assert!(!store.path.exists());
        let mut fields = NoteFields {
            source: "Book club".into(),
            ..Default::default()
        };
        store.save_note("wry", None, None, &fields)?;
        let note = store.words()?.pop().unwrap().1.notes.pop().unwrap();
        let original = Some((note.id, note.revision));
        fields.source = "Reading group".into();
        store.save_note("wry", None, original, &fields)?;
        fields.source = "Old draft".into();
        assert!(store.save_note("wry", None, original, &fields).is_err());
        assert!(store.remove_note(&note).is_err());
        let current = store.words()?.pop().unwrap().1.notes.pop().unwrap();
        assert_eq!(current.fields.source, "Reading group");
        store.remove_note(&current)?;
        assert!(store.words()?.is_empty());
        Ok(())
    }
}
