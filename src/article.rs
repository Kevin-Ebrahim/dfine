use std::fmt::{self, Display};

use crate::wiktionary::wiki_title;
use dfine::{Entry, Section, Sense, SensePosition};

pub enum ArticleLine<'a> {
    Word(&'a str, Option<&'a str>),
    Part(&'a str, Option<&'a str>),
    Personal(&'a str),
    Context(&'static str, &'a str),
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
            Self::Personal("") => f.write_str("My definition"),
            Self::Personal(part) => write!(f, "My definition · {part}"),
            Self::Context(label, value) => write!(f, "{label} · {value}"),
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
        if section.personal.is_some() {
            continue;
        }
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
                .filter(|s| s.personal.is_none())
                .all(|s| s.ipa.as_deref() == Some(*ipa))
        });
    let mut out = vec![ArticleLine::Word(&entry.word, common_ipa)];
    let total: usize = entry.sections.iter().map(|s| s.senses.len()).sum();
    let mut shown = 0;
    let has_personal = entry.sections.iter().any(|s| s.personal.is_some());
    if has_personal && !groups.is_empty() {
        out.push(ArticleLine::Blank);
        out.push(ArticleLine::Part("Wiktionary", None));
    }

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
    if full && !groups.is_empty() {
        out.push(ArticleLine::Blank);
        out.push(ArticleLine::Source(format!(
            "https://en.wiktionary.org/wiki/{}#{}",
            wiki_title(&entry.word),
            entry.language.name()
        )));
    }
    for (index, section, personal) in entry
        .sections
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, s, s.personal.as_ref()?)))
        .take(if full { usize::MAX } else { 2 })
    {
        out.push(ArticleLine::Blank);
        out.push(ArticleLine::Personal(&section.part));
        for (j, sense) in section.senses.iter().enumerate() {
            out.push(ArticleLine::Sense(
                j + 1,
                SensePosition {
                    section: index,
                    sense: j,
                },
                sense,
            ));
            if full && let Some(example) = &sense.example {
                out.push(ArticleLine::Example(j + 1, example));
            }
            shown += 1;
        }
        if full {
            for (label, text) in [("Source", &personal.source), ("Passage", &personal.passage)] {
                if !text.is_empty() {
                    out.push(ArticleLine::Context(label, text));
                }
            }
        }
    }
    if !full && total > shown {
        out.push(ArticleLine::Blank);
        out.push(ArticleLine::More(total - shown));
    }
    out
}
