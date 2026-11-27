use anyhow::{Result, ensure};
use dfine::{DefinitionFields, Dictionary, Language, PersonalDefinition};
use rusqlite::{Connection, OptionalExtension, params};

use super::Bookmarks;

impl Bookmarks {
    pub fn load_definitions(dict: &mut Dictionary) -> Result<bool> {
        dict.set_personal_definitions(Self::definitions(dict.language)?)
    }

    pub fn definitions(language: Language) -> Result<Vec<PersonalDefinition>> {
        let Ok(store) = Self::locate(language) else {
            return Ok(Vec::new());
        };
        match store.reader()? {
            Some(db) => Self::read_definitions(&db),
            None => Ok(Vec::new()),
        }
    }

    pub(super) fn read_definitions(db: &Connection) -> Result<Vec<PersonalDefinition>> {
        if !db.table_exists(None, "definitions")? {
            return Ok(Vec::new());
        }
        let mut stmt = db.prepare(
            "SELECT id, revision, word, gloss, part, example, source, passage FROM definitions ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PersonalDefinition {
                id: row.get(0)?,
                revision: row.get(1)?,
                word: row.get(2)?,
                fields: DefinitionFields {
                    gloss: row.get(3)?,
                    part: row.get(4)?,
                    example: row.get(5)?,
                    source: row.get(6)?,
                    passage: row.get(7)?,
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_definition(
        &self,
        word: &str,
        original: Option<(i64, i64)>,
        fields: &DefinitionFields,
    ) -> Result<i64> {
        ensure!(!word.trim().is_empty(), "Enter a word.");
        ensure!(!fields.gloss.trim().is_empty(), "Enter a definition.");
        self.write(|db| {
            let existing: Option<i64> = db.query_row(
                "SELECT id FROM definitions WHERE word=?1 AND gloss=?2",
                params![word, fields.gloss], |row| row.get(0),
            ).optional()?;
            ensure!(existing.is_none() || existing == original.map(|(id, _)| id),
                "This definition already exists. Edit it in My words.");
            if let Some((id, revision)) = original {
                let count = db.execute(
                    "UPDATE definitions SET gloss=?1, part=?2, example=?3, source=?4, passage=?5,
                     revision=revision+1 WHERE id=?6 AND revision=?7 AND word=?8",
                    params![fields.gloss, fields.part, fields.example, fields.source, fields.passage, id, revision, word],
                )?;
                ensure!(count == 1, "This definition changed elsewhere. Reopen it before editing.");
                return Ok(id);
            }
            db.execute(
                "INSERT INTO definitions (word, gloss, part, example, source, passage) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![word, fields.gloss, fields.part, fields.example, fields.source, fields.passage],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn remove_definition(&self, definition: &PersonalDefinition) -> Result<()> {
        self.write(|db| {
            let count = db.execute(
                "DELETE FROM definitions WHERE id=?1 AND revision=?2",
                params![definition.id, definition.revision],
            )?;
            ensure!(
                count == 1,
                "This definition changed elsewhere. Reopen it before removing it."
            );
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::Card;
    use dfine::{Entry, SensePosition};

    #[test]
    fn editing_a_definition_preserves_saved_cards_and_rejects_stale_writes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Bookmarks {
            language: Language::English,
            path: dir.path().join("saved.sqlite3"),
        };
        let word = "wiregate";
        let mut fields = DefinitionFields::default();
        assert!(store.save_definition(word, None, &fields).is_err());
        assert!(!store.path.exists());
        fields.gloss = "a gate of woven wire".into();
        fields.source = "Field notes".into();
        fields.example = "She closed the wiregate.".into();
        let id = store.save_definition(word, None, &fields)?;
        assert!(store.save_definition(word, None, &fields).is_err());
        let first = store.words()?.remove(0).1.definitions.remove(0);
        let original = Some((id, first.revision));
        let entry = Entry {
            language: store.language,
            word: word.into(),
            sections: vec![first.section()],
        };
        store.set_favourite(&entry, true)?;
        store.save(&Card::from_entry(&entry, SensePosition::default()), None)?;

        fields.gloss = "a gate across the trail".into();
        store.save_definition(word, original, &fields)?;
        assert!(store.save_definition(word, original, &fields).is_err());
        assert!(store.remove_definition(&first).is_err());
        let edited = store.words()?.remove(0).1.definitions.remove(0);
        assert_eq!(edited.fields, fields);
        let favourite = store
            .favourite_entry(word, std::slice::from_ref(&edited))?
            .unwrap();
        assert_eq!(favourite.sections.len(), 1);
        assert_eq!(favourite.sections[0].senses[0].gloss, fields.gloss);
        store.remove_definition(&edited)?;
        let remaining = store.words()?.remove(0).1;
        assert!(remaining.definitions.is_empty());
        let snapshot = remaining.senses[0].entry();
        assert!(!snapshot.has_dictionary_entry());
        assert_eq!(snapshot.sections[0].senses[0].gloss, first.fields.gloss);
        assert_eq!(
            snapshot.sections[0].senses[0].example.as_deref(),
            Some("She closed the wiregate.")
        );
        Ok(())
    }
}
