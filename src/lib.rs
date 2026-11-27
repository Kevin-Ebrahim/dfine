mod dictionary;
pub mod import;
mod language;
pub use language::Language;

pub use dictionary::{Dictionary, Headword, Meaning, PassageTerm, ReverseLookup};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

pub const APPLICATION_ID: i32 = i32::from_be_bytes(*b"DFIN");
pub const FORMAT_VERSION: i32 = 2;
pub const PACK_FILENAME: &str = "english.sqlite3";
pub const ATTRIBUTION: &str =
    "English Wiktionary contributors · extracted by Wiktextract via Kaikki";
pub const DATA_LICENSE: &str = "CC BY-SA 4.0 · https://creativecommons.org/licenses/by-sa/4.0/";

/// The importer and both search modes must agree on the indexed spelling.
pub fn lookup_key(word: &str) -> String {
    word.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('’', "'")
        .to_lowercase()
        .nfc()
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SensePosition {
    pub section: usize,
    pub sense: usize,
}

pub struct Entry {
    pub language: Language,
    pub word: String,
    pub sections: Vec<Section>,
}

impl Entry {
    pub fn has_dictionary_entry(&self) -> bool {
        self.sections
            .iter()
            .any(|section| section.personal.is_none())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefinitionFields {
    pub gloss: String,
    pub part: String,
    pub example: String,
    pub source: String,
    pub passage: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalDefinition {
    pub id: i64,
    pub revision: i64,
    pub word: String,
    pub fields: DefinitionFields,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PersonalSource {
    pub id: i64,
    pub source: String,
    pub passage: String,
}

impl PersonalDefinition {
    pub fn section(&self) -> Section {
        let fields = &self.fields;
        Section {
            part: fields.part.clone(),
            ipa: None,
            personal: Some(Box::new(PersonalSource {
                id: self.id,
                source: fields.source.clone(),
                passage: fields.passage.clone(),
            })),
            senses: vec![Sense {
                gloss: fields.gloss.clone(),
                labels: Vec::new(),
                example: (!fields.example.is_empty()).then(|| fields.example.clone()),
                targets: Vec::new(),
            }],
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Section {
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipa: Option<String>,
    pub senses: Vec<Sense>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<Box<PersonalSource>>,
}

#[derive(Serialize, Deserialize)]
pub struct Sense {
    pub gloss: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
}

impl Sense {
    fn references(&self) -> impl Iterator<Item = &str> {
        self.targets
            .iter()
            .map(String::as_str)
            .chain(self.legacy_reference())
    }

    // Early packs contain only glosses. Match complete Wiktionary form labels
    // so ordinary definitions containing "of" do not turn into links.
    fn legacy_reference(&self) -> Option<&str> {
        if !self.targets.is_empty() {
            return None;
        }
        let (relation, target) = self.gloss.split_once(" of ")?;
        match relation.to_ascii_lowercase().as_str() {
            "simple past"
            | "past tense"
            | "past participle"
            | "simple past and past participle"
            | "present participle"
            | "present participle and gerund"
            | "third-person singular simple present indicative"
            | "plural"
            | "comparative form"
            | "superlative form"
            | "alternative form"
            | "alternative spelling"
            | "misspelling" => Some(target.trim_end_matches('.').trim()),
            _ => None,
        }
    }

    fn is_misspelling(&self) -> bool {
        self.labels.iter().any(|label| label == "misspelling")
            || self.gloss.starts_with("Misspelling of ")
    }
}
