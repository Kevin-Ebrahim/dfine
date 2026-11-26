use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use dfine::{
    APPLICATION_ID, ATTRIBUTION, DATA_LICENSE, Dictionary, FORMAT_VERSION, Section, Sense,
    lookup_key,
};
use flate2::bufread::MultiGzDecoder;
use rusqlite::{Connection, params};
use serde::Deserialize;
use tempfile::NamedTempFile;

#[derive(Parser)]
#[command(
    version,
    about = "Build an offline English dictionary from Wiktextract JSONL"
)]
struct Args {
    /// English Wiktionary extract (.jsonl or .jsonl.gz).
    input: PathBuf,
    /// Date of the upstream Wiktionary dump, e.g. 2026-10-01.
    #[arg(long, value_name = "YYYY-MM-DD")]
    snapshot: String,
    /// Destination SQLite pack.
    #[arg(short, long, default_value = "english.sqlite3")]
    output: PathBuf,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Record {
    lang_code: String,
    word: String,
    pos: String,
    sounds: Vec<Sound>,
    senses: Vec<RawSense>,
}

#[derive(Deserialize)]
struct Sound {
    ipa: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSense {
    glosses: Vec<String>,
    tags: Vec<String>,
    examples: Vec<Example>,
    form_of: Vec<Reference>,
    alt_of: Vec<Reference>,
}

#[derive(Deserialize)]
struct Reference {
    word: String,
}

#[derive(Deserialize)]
struct Example {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn part_name(short: &str) -> &str {
    match short {
        "adj" => "adjective",
        "adv" => "adverb",
        "conj" => "conjunction",
        "det" => "determiner",
        "intj" => "interjection",
        "name" => "proper noun",
        "num" => "numeral",
        "prep" => "preposition",
        "prep_phrase" => "prepositional phrase",
        "postp" => "postposition",
        "pron" => "pronoun",
        "punct" => "punctuation",
        other => other,
    }
}

impl Record {
    fn english_section(self) -> Option<(String, Section)> {
        if self.lang_code != "en" || self.pos.is_empty() {
            return None;
        }
        let word = clean(&self.word);
        if word.is_empty() {
            return None;
        }
        let senses: Vec<_> = self
            .senses
            .into_iter()
            .filter_map(|sense| {
                let gloss = clean(&sense.glosses.join(" "));
                if gloss.is_empty() {
                    return None;
                }
                let labels = sense
                    .tags
                    .into_iter()
                    .filter(|tag| !matches!(tag.as_str(), "form-of" | "alt-of"))
                    .map(|tag| clean(&tag.replace('-', " ")))
                    .collect();
                let example = sense
                    .examples
                    .into_iter()
                    .filter(|e| e.kind.as_deref().is_none_or(|kind| kind == "example"))
                    .filter_map(|e| e.text)
                    .map(|text| clean(&text))
                    .find(|s| !s.is_empty());
                Some(Sense {
                    gloss,
                    labels,
                    example,
                    targets: sense
                        .form_of
                        .into_iter()
                        .chain(sense.alt_of)
                        .map(|reference| clean(&reference.word))
                        .filter(|w| !w.is_empty())
                        .collect(),
                })
            })
            .collect();
        if senses.is_empty() {
            return None;
        }
        let ipa = self
            .sounds
            .into_iter()
            .filter_map(|s| s.ipa)
            .map(|ipa| clean(&ipa))
            .find(|s| !s.is_empty());
        let part = clean(part_name(&self.pos));
        Some((word, Section { part, ipa, senses }))
    }
}

fn build(args: &Args) -> Result<i64> {
    let mut source = BufReader::new(
        File::open(&args.input).with_context(|| format!("opening {}", args.input.display()))?,
    );
    let mut input: Box<dyn BufRead> = if source.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        Box::new(BufReader::new(MultiGzDecoder::new(source)))
    } else {
        Box::new(source)
    };

    let parent = args
        .output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    if args.output.try_exists()? {
        Dictionary::open(&args.output)
            .context("refusing to replace a file that is not a dfine pack")?;
    }
    let tmp = NamedTempFile::new_in(parent)?;
    let mut db = Connection::open(tmp.path())?;
    // This private temporary file is only published after a complete import.
    db.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-65536;")?;
    db.pragma_update(None, "application_id", APPLICATION_ID)?;
    db.pragma_update(None, "user_version", FORMAT_VERSION)?;
    let tx = db.transaction()?;
    tx.execute_batch("
        CREATE TABLE words(id INTEGER PRIMARY KEY, word TEXT NOT NULL UNIQUE, key TEXT NOT NULL);
        CREATE TABLE sections(id INTEGER PRIMARY KEY, word_id INTEGER NOT NULL, body TEXT NOT NULL);
        CREATE TABLE metadata(snapshot TEXT, headwords INTEGER, attribution TEXT, license TEXT, source TEXT);
    ")?;
    {
        let mut add = tx
            .prepare("INSERT INTO words(word, key) VALUES (?1, ?2) ON CONFLICT(word) DO NOTHING")?;
        let mut find = tx.prepare("SELECT id FROM words WHERE word = ?1")?;
        let mut section = tx.prepare("INSERT INTO sections(word_id, body) VALUES (?1, ?2)")?;
        let mut line = String::new();
        let mut line_number = 0_u64;
        while input.read_line(&mut line)? > 0 {
            line_number += 1;
            let record: Record = serde_json::from_str(&line)
                .with_context(|| format!("invalid Wiktextract record on line {line_number}"))?;
            line.clear();
            let Some((word, body)) = record.english_section() else {
                continue;
            };
            let id = if add.execute(params![word, lookup_key(&word)])? == 1 {
                tx.last_insert_rowid()
            } else {
                find.query_row([word], |row| row.get(0))?
            };
            section.execute(params![id, serde_json::to_string(&body)?])?;
        }
    }
    let count: i64 = tx.query_row("SELECT count(*) FROM words", [], |r| r.get(0))?;
    ensure!(count > 0, "input contains no English definitions");
    tx.execute_batch(
        "
        CREATE INDEX words_by_key ON words(key, word);
        CREATE INDEX sections_by_word ON sections(word_id);
    ",
    )?;
    tx.execute(
        "INSERT INTO metadata VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            args.snapshot,
            count,
            ATTRIBUTION,
            DATA_LICENSE,
            "https://kaikki.org/dictionary/rawdata.html"
        ],
    )?;
    tx.commit()?;
    drop(db);
    tmp.as_file().sync_all()?;
    tmp.persist(&args.output)?;
    Ok(count)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let count = build(&args)?;
    eprintln!("Built {} with {count} headwords.", args.output.display());
    Ok(())
}
