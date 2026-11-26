use std::fmt::{self, Display};

use dfine::{Entry, Section, Sense, SensePosition};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

pub enum ArticleLine<'a> {
    Word(&'a str, Option<&'a str>),
    Part(&'a str, Option<&'a str>),
    Sense(usize, SensePosition, &'a Sense),
    Example(usize, &'a str),
    More(usize),
    Source(String),
    Blank,
}

impl Display for ArticleLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Word(name, ipa) | Self::Part(name, ipa) => {
                f.write_str(name)?;
                if let Some(ipa) = ipa {
                    write!(f, "  {ipa}")?;
                }
                Ok(())
            }
            Self::Sense(number, _, sense) => {
                write!(f, "  {number}. ")?;
                if !sense.labels.is_empty() {
                    write!(f, "({}) ", sense.labels.join(", "))?;
                }
                f.write_str(&sense.gloss)
            }
            Self::Example(_, example) => write!(f, "     “{example}”"),
            Self::More(count) => write!(
                f,
                "{count} more {} · use --all",
                if *count == 1 { "sense" } else { "senses" }
            ),
            Self::Source(source) => write!(f, "Wiktionary · {source}"),
            Self::Blank => Ok(()),
        }
    }
}

pub fn lines(entry: &Entry, full: bool) -> Vec<ArticleLine<'_>> {
    let mut groups: Vec<Vec<(usize, &Section)>> = Vec::new();
    for (index, section) in entry.sections.iter().enumerate() {
        if let Some(group) = groups.iter_mut().find(|g| g[0].1.part == section.part) {
            group.push((index, section));
        } else {
            groups.push(vec![(index, section)]);
        }
    }
    let common_ipa = entry
        .sections
        .first()
        .and_then(|s| s.ipa.as_deref())
        .filter(|ipa| {
            entry
                .sections
                .iter()
                .all(|s| s.ipa.as_deref() == Some(*ipa))
        });
    let mut out = vec![ArticleLine::Word(&entry.word, common_ipa)];
    let total: usize = entry.sections.iter().map(|s| s.senses.len()).sum();
    let mut shown = 0;

    for group in groups.iter().take(if full { groups.len() } else { 3 }) {
        let alternate = group
            .iter()
            .position(|(_, s)| s.ipa.is_some() && s.ipa != group[0].1.ipa)
            .unwrap_or(1);
        let mut last_heading = None;
        let mut number = 0;
        for (i, &(section_index, section)) in group.iter().enumerate() {
            let ipa = section.ipa.as_deref().filter(|_| common_ipa.is_none());
            for (j, sense) in section.senses.iter().enumerate() {
                number += 1;
                let preview = if group.len() == 1 {
                    j < 2
                } else {
                    (i == 0 || i == alternate) && j == 0
                };
                if !full && !preview {
                    continue;
                }
                if last_heading != Some(ipa) {
                    out.push(ArticleLine::Blank);
                    out.push(ArticleLine::Part(&section.part, ipa));
                    last_heading = Some(ipa);
                }
                out.push(ArticleLine::Sense(
                    number,
                    SensePosition {
                        section: section_index,
                        sense: j,
                    },
                    sense,
                ));
                if full && let Some(example) = &sense.example {
                    out.push(ArticleLine::Example(number, example));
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
        out.push(ArticleLine::Blank);
        out.push(ArticleLine::Source(format!(
            "https://en.wiktionary.org/wiki/{}#{}",
            utf8_percent_encode(&page, SEGMENT),
            entry.language.name()
        )));
    } else if total > shown {
        out.push(ArticleLine::Blank);
        out.push(ArticleLine::More(total - shown));
    }
    out
}
