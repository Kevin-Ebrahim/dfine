use std::collections::HashMap;

use anyhow::Result;
use english::{English, Form, Number, Person, Tense};

use super::{Dictionary, Headword, headword};
use crate::{Entry, Sense, language::unaccent};

impl Dictionary {
    pub(super) fn accent_spellings(&self, key: &str) -> Result<Vec<Headword>> {
        if !self.has_accent_index {
            return Ok(vec![]);
        }
        let plain: String = key.chars().map(unaccent).collect();
        let mut stmt = self.db.prepare_cached(
            "SELECT w.id, w.word, w.key FROM accent_spellings a JOIN words w ON w.id = a.word_id
             WHERE a.key = ?1 ORDER BY w.word = w.key DESC, w.id",
        )?;
        let mut rows = stmt.query([plain])?;
        let mut words = Vec::new();
        while let Some(row) = rows.next()? {
            let spelling = row.get_ref(2)?.as_str()?;
            // Restore missing marks while respecting any marks the reader entered.
            if key
                .chars()
                .zip(spelling.chars())
                .all(|(q, c)| q == c || q == unaccent(c))
            {
                words.push(headword(row)?);
            }
        }
        Ok(words)
    }

    pub(super) fn spanish_readings(&self, entry: &mut Entry) -> Result<()> {
        let mut bases = HashMap::new();
        for section in &mut entry.sections {
            for sense in &mut section.senses {
                let [target] = sense.targets.as_slice() else {
                    continue;
                };
                if target == &entry.word {
                    continue;
                }
                if !bases.contains_key(target) {
                    let base = self
                        .exact(target)?
                        .map(|word| self.raw_entry(&word))
                        .transpose()?;
                    bases.insert(target.clone(), base);
                }
                let Some(base) = &bases[target] else {
                    continue;
                };
                let Some(meaning) = base
                    .sections
                    .iter()
                    .filter(|s| s.part == section.part)
                    .flat_map(|s| &s.senses)
                    .find(|s| s.targets.is_empty())
                else {
                    continue;
                };
                let gloss = reading(&section.part, sense, &meaning.gloss);
                let grammar = sense.gloss.to_lowercase().replace('-', " ");
                sense.labels.retain(|label| {
                    !matches!(
                        label.as_str(),
                        "singular"
                            | "plural"
                            | "first person"
                            | "second person"
                            | "third person"
                            | "indicative"
                            | "subjunctive"
                            | "imperative"
                            | "present"
                            | "preterite"
                            | "imperfect"
                            | "future"
                            | "conditional"
                            | "participle"
                            | "gerund"
                    ) || !grammar.contains(label)
                });
                sense.gloss = format!("{gloss} · {}", sense.gloss);
            }
        }
        Ok(())
    }
}

// Inflect only a simple English head gloss. For ambiguous grammar or a more
// complex definition, show the source meaning alongside the original form label.
fn reading(part: &str, form: &Sense, definition: &str) -> String {
    let has = |tag: &str| form.labels.iter().any(|t| t == tag);
    let first = definition
        .split([',', ';'])
        .next()
        .unwrap_or(definition)
        .trim();
    let head = first.split(" (").next().unwrap_or(first);
    let word_only = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic());
    if part == "noun" && has("plural") {
        if let Some(stem) = head.strip_suffix("(s)")
            && word_only(stem)
        {
            return format!("{stem}s");
        }
        if word_only(head) {
            return English::noun(head, &Number::Plural);
        }
    }
    if part == "verb"
        && has("indicative")
        && let Some(verb) = head.strip_prefix("to ")
        && word_only(verb)
    {
        let plural = has("plural");
        let person = match (
            has("first person"),
            has("second person"),
            has("third person"),
        ) {
            (true, false, false) => Some((Person::First, if plural { "we" } else { "I" })),
            (false, true, false) => Some((Person::Second, "you")),
            (false, false, true) => Some((Person::Third, if plural { "they" } else { "he/she" })),
            _ => None,
        };
        let tense = if has("preterite") {
            Some(Tense::Past)
        } else if has("present") {
            Some(Tense::Present)
        } else {
            None
        };
        if let (Some((person, subject)), Some(tense)) = (person, tense) {
            let number = if plural {
                Number::Plural
            } else {
                Number::Singular
            };
            let verb = English::verb(verb, &person, &number, &tense, &Form::Finite);
            let qualifier = first
                .strip_prefix(head)
                .filter(|s| s.ends_with(')'))
                .unwrap_or("");
            return format!("{subject} {verb}{qualifier}");
        }
    }
    definition.to_owned()
}
