use dfine::{Entry, Section};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

pub enum Kind {
    Title,
    Part,
    Sense,
    Example,
    Note,
}

pub struct ArticleLine {
    pub kind: Kind,
    pub text: String,
}

impl ArticleLine {
    fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
}

pub fn lines(entry: &Entry, full: bool) -> Vec<ArticleLine> {
    let mut groups: Vec<Vec<&Section>> = Vec::new();
    let mut pronunciations = Vec::new();
    for section in &entry.sections {
        if let Some(ipa) = &section.ipa
            && !pronunciations.contains(&ipa.as_str())
        {
            pronunciations.push(ipa.as_str());
        }
        if let Some(group) = groups.iter_mut().find(|g| g[0].part == section.part) {
            group.push(section);
        } else {
            groups.push(vec![section]);
        }
    }
    let title = if pronunciations.is_empty() {
        entry.word.clone()
    } else {
        format!("{}  {}", entry.word, pronunciations.join(" · "))
    };
    let mut out = vec![ArticleLine::new(Kind::Title, title)];
    let total: usize = entry.sections.iter().map(|s| s.senses.len()).sum();
    let mut shown = 0;
    for group in groups.iter().take(if full { groups.len() } else { 3 }) {
        out.push(ArticleLine::new(Kind::Note, ""));
        out.push(ArticleLine::new(Kind::Part, &group[0].part));
        let mut number = 0;
        for (i, section) in group.iter().enumerate() {
            for (j, sense) in section.senses.iter().enumerate() {
                number += 1;
                // When a spelling has unrelated origins, preview more than one.
                // Keep the full article's numbering so each sense is easy to find.
                let preview = if group.len() == 1 {
                    j < 2
                } else {
                    i < 2 && j == 0
                };
                if !full && !preview {
                    continue;
                }
                let label = if sense.labels.is_empty() {
                    String::new()
                } else {
                    format!("({}) ", sense.labels.join(", "))
                };
                out.push(ArticleLine::new(
                    Kind::Sense,
                    format!("  {number}. {label}{}", sense.gloss),
                ));
                if full && let Some(example) = &sense.example {
                    out.push(ArticleLine::new(Kind::Example, format!("     “{example}”")));
                }
                shown += 1;
            }
        }
    }
    if full {
        const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
            .remove(b'_')
            .remove(b'-')
            .remove(b'.')
            .remove(b'~');
        let page = entry.word.replace(' ', "_");
        out.push(ArticleLine::new(Kind::Note, ""));
        out.push(ArticleLine::new(
            Kind::Note,
            format!(
                "Wiktionary · https://en.wiktionary.org/wiki/{}#English",
                utf8_percent_encode(&page, SEGMENT)
            ),
        ));
    } else if total > shown {
        let more = total - shown;
        let noun = if more == 1 { "sense" } else { "senses" };
        out.push(ArticleLine::new(Kind::Note, ""));
        out.push(ArticleLine::new(
            Kind::Note,
            format!("{more} more {noun} · use --all"),
        ));
    }
    out
}
