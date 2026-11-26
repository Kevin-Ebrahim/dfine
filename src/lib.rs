mod dictionary;

pub use dictionary::{Dictionary, Headword};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

pub const APPLICATION_ID: i32 = i32::from_be_bytes(*b"DFIN");
pub const FORMAT_VERSION: i32 = 1;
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

pub struct Entry {
    pub word: String,
    pub sections: Vec<Section>,
}

#[derive(Serialize, Deserialize)]
pub struct Section {
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipa: Option<String>,
    pub senses: Vec<Sense>,
}

#[derive(Serialize, Deserialize)]
pub struct Sense {
    pub gloss: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
}
