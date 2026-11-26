use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};

use super::{Dictionary, Headword, headword};
use crate::SensePosition;

pub struct Meaning {
    pub word: Headword,
    pub part: String,
    pub gloss: String,
    pub position: SensePosition,
}

pub struct ReverseLookup {
    dictionary: Dictionary,
    index: Connection,
}

fn pack_key(path: &Path) -> Result<u64> {
    let metadata = fs::metadata(path)?;
    let mut key = DefaultHasher::new();
    path.hash(&mut key);
    metadata.len().hash(&mut key);
    metadata.modified()?.hash(&mut key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.dev().hash(&mut key);
        metadata.ino().hash(&mut key);
        metadata.ctime().hash(&mut key);
        metadata.ctime_nsec().hash(&mut key);
    }
    Ok(key.finish())
}

fn expression(description: &str) -> String {
    let mut terms = Vec::new();
    let lower = description.to_lowercase();
    for word in lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        let alternatives = match word {
            "a" | "an" | "the" | "of" | "in" | "is" | "to" | "for" | "that" | "which" | "and"
            | "or" | "with" => continue,
            "smell" | "scent" | "odor" | "odour" | "aroma" => {
                "(smell OR scent OR odor OR odour OR aroma)".to_owned()
            }
            "noise" | "sound" => "(noise OR sound)".to_owned(),
            "color" | "colour" => "(color OR colour)".to_owned(),
            _ => format!("\"{word}\""),
        };
        if !terms.contains(&alternatives) {
            terms.push(alternatives);
        }
    }
    terms.join(" AND ")
}

impl ReverseLookup {
    pub fn open(path: &Path, on_build: impl FnOnce()) -> Result<Self> {
        let path = fs::canonicalize(path)?;
        let key = pack_key(&path)?;
        let dictionary = Dictionary::open(&path)?;
        ensure!(
            pack_key(&path)? == key,
            "dictionary changed during open; retry the search"
        );
        let cache = env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::home_dir().map(|home| home.join(".cache")))
            .context("cannot locate the definition index; set XDG_CACHE_HOME")?
            .join("dfine");
        fs::create_dir_all(&cache)?;
        let mut index = Connection::open(cache.join(format!("meanings-v1-{key:016x}.sqlite3")))?;
        index.pragma_update(None, "trusted_schema", false)?;
        index.busy_timeout(Duration::from_secs(120))?;
        if !index.table_exists(None, "definitions")? {
            on_build();
            let tx = index.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if !tx.table_exists(None, "definitions")? {
                tx.execute_batch(
                    "CREATE VIRTUAL TABLE definitions USING fts5(
                    gloss, section UNINDEXED, sense UNINDEXED,
                    content='', contentless_unindexed=1, tokenize='porter unicode61'
                )",
                )?;
                let mut add =
                    tx.prepare("INSERT INTO definitions(gloss, section, sense) VALUES (?1,?2,?3)")?;
                let mut source = dictionary.db.prepare(
                    "SELECT j.value->>'gloss', s.id, j.key
                    FROM sections s, json_each(s.body, '$.senses') j",
                )?;
                let mut rows = source.query([])?;
                while let Some(row) = rows.next()? {
                    add.execute(params![
                        row.get_ref(0)?.as_str()?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?
                    ])?;
                }
            }
            tx.commit()?;
        }
        Ok(Self { dictionary, index })
    }

    pub fn search(&self, description: &str, limit: u16) -> Result<Vec<Meaning>> {
        let query = expression(description);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut ranked = self.index.prepare_cached(
            "SELECT section, sense FROM definitions WHERE definitions MATCH ?1 ORDER BY rank LIMIT ?2"
        )?;
        let mut source = self.dictionary.db.prepare_cached(
            "SELECT w.id, w.word, s.body->>'part', json_extract(s.body, '$.senses[' || ?2 || '].gloss'),
                (SELECT count(*) FROM sections p WHERE p.word_id = s.word_id AND p.id < s.id)
             FROM sections s JOIN words w ON w.id = s.word_id WHERE s.id = ?1"
        )?;
        let mut rows = ranked.query(params![query, limit])?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next()? {
            let section: i64 = row.get(0)?;
            let sense: u32 = row.get(1)?;
            hits.push(source.query_row(params![section, sense], |r| {
                Ok(Meaning {
                    word: headword(r)?,
                    part: r.get(2)?,
                    gloss: r.get(3)?,
                    position: SensePosition {
                        section: r.get::<_, u32>(4)? as usize,
                        sense: sense as usize,
                    },
                })
            })?);
        }
        Ok(hits)
    }
}
