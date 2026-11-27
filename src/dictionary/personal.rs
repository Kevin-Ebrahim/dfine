use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

use super::Dictionary;
use crate::{Language, PersonalDefinition, language::unaccent, lookup_key};

impl Dictionary {
    /// Include notebook headwords in the same indexed searches as the read-only pack.
    /// Negative IDs belong to the notebook. The temporary tables live on this connection.
    pub fn set_personal_definitions(
        &mut self,
        definitions: Vec<PersonalDefinition>,
    ) -> Result<bool> {
        let mut current: Vec<_> = self.personal.values().flatten().collect();
        current.sort_unstable_by_key(|d| d.id);
        if current.into_iter().eq(&definitions) {
            return Ok(false);
        }
        let tx = self.db.transaction()?;
        tx.execute_batch(
            "DROP VIEW IF EXISTS temp.words;
             DROP VIEW IF EXISTS temp.accent_spellings;
             DROP TABLE IF EXISTS temp.personal_words;",
        )?;
        let spanish = self.language == Language::Spanish;
        let pack_accents = spanish && tx.table_exists(None, "accent_spellings")?;
        let mut personal = BTreeMap::<String, Vec<PersonalDefinition>>::new();
        if !definitions.is_empty() {
            tx.execute_batch(
                "CREATE TEMP TABLE personal_words(id INTEGER PRIMARY KEY, word TEXT NOT NULL, key TEXT NOT NULL, plain TEXT);
                 CREATE INDEX temp.personal_by_key ON personal_words(key, word);
                 CREATE TEMP VIEW words AS SELECT id, word, key FROM main.words
                    UNION ALL SELECT id, word, key FROM personal_words;",
            )?;
            if spanish {
                tx.execute_batch("CREATE INDEX temp.personal_by_accent ON personal_words(plain) WHERE plain IS NOT NULL;")?;
                tx.execute_batch(if pack_accents {
                    "CREATE TEMP VIEW accent_spellings AS SELECT key, word_id FROM main.accent_spellings
                     UNION ALL SELECT plain, id FROM personal_words WHERE plain IS NOT NULL;"
                } else {
                    "CREATE TEMP VIEW accent_spellings AS SELECT plain AS key, id AS word_id FROM personal_words WHERE plain IS NOT NULL;"
                })?;
            }
            let mut spellings = tx.prepare(
                "SELECT word FROM main.words WHERE key=?1 ORDER BY word=?2 DESC, word=?1 DESC, id LIMIT 1",
            )?;
            let mut insert = tx.prepare("INSERT INTO personal_words VALUES (?1, ?2, ?3, ?4)")?;
            for definition in definitions {
                ensure!(definition.id > 0, "invalid personal definition ID");
                let key = lookup_key(&definition.word);
                let packed: Option<String> = spellings
                    .query_row(params![key, definition.word], |row| row.get(0))
                    .optional()?;
                let spelling = packed.as_ref().unwrap_or(&definition.word);
                if packed.is_none() && !personal.contains_key(spelling) {
                    let plain = spanish
                        .then(|| key.chars().map(unaccent).collect::<String>())
                        .filter(|plain| plain != &key);
                    insert.execute(params![-definition.id, spelling, key, plain])?;
                }
                personal
                    .entry(spelling.clone())
                    .or_default()
                    .push(definition);
            }
        }
        tx.commit()?;
        self.has_accent_index = pack_accents || (spanish && !personal.is_empty());
        self.personal = personal;
        Ok(true)
    }
}
