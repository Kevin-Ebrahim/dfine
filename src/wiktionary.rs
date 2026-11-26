use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};

use dfine::Language;

const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
pub(crate) const COMMONS: &str = "https://upload.wikimedia.org/wikipedia/commons/";

pub fn wiki_title(title: &str) -> String {
    utf8_percent_encode(&title.replace(' ', "_"), SEGMENT).to_string()
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Recording {
    pub file: String,
    pub accent: String,
    pub ipa: Option<String>,
    pub sources: Vec<String>,
}

impl Recording {
    pub fn credit(&self) -> String {
        format!(
            "https://commons.wikimedia.org/wiki/File:{}",
            wiki_title(&self.file)
        )
    }

    pub fn label(&self) -> &str {
        if self.accent.is_empty() {
            &self.file
        } else {
            &self.accent
        }
    }

    fn is_from_spain(&self) -> bool {
        self.accent
            .split(|c: char| !c.is_alphabetic())
            .any(|region| {
                matches!(
                    region.to_lowercase().as_str(),
                    "spain"
                        | "castilian"
                        | "peninsular"
                        | "madrid"
                        | "andalusia"
                        | "andalusian"
                        | "castile"
                        | "catalonia"
                )
            })
    }
}

#[derive(Default, Deserialize, Serialize)]
pub struct Recordings {
    groups: Vec<Group>,
}

#[derive(Deserialize, Serialize)]
struct Group {
    transcriptions: Vec<String>,
    recordings: Vec<Recording>,
}

impl Recordings {
    pub fn has_recordings(&self) -> bool {
        self.groups.iter().any(|g| !g.recordings.is_empty())
    }

    /// A shared pronunciation section can cover several parts of speech.
    /// With distinct readings, only use audio from the matching section.
    pub fn for_reading(
        &self,
        language: Language,
        ipa: Option<&str>,
        single_reading: bool,
    ) -> Vec<Recording> {
        let matching = self.groups.iter().filter(|group| {
            (single_reading && self.groups.len() == 1)
                || ipa.is_some_and(|p| group.transcriptions.iter().any(|t| t == p))
        });
        let clips = matching
            .flat_map(|group| &group.recordings)
            .filter(|clip| single_reading || self.groups.len() > 1 || clip.ipa.as_deref() == ipa);
        ordered(clips, language)
    }

    pub fn for_word(&self, language: Language) -> Vec<Recording> {
        ordered(self.groups.iter().flat_map(|g| &g.recordings), language)
    }

    pub fn for_english_ipa(&self, ipa: &str) -> Vec<Recording> {
        let clips = self
            .groups
            .iter()
            .flat_map(|g| &g.recordings)
            .filter(|clip| clip.ipa.as_deref() == Some(ipa.trim()));
        ordered(clips, Language::English)
    }
}

fn ordered<'a>(clips: impl Iterator<Item = &'a Recording>, language: Language) -> Vec<Recording> {
    let mut clips: Vec<_> = clips.cloned().collect();
    if language == Language::Spanish {
        clips.sort_by_key(|r| !r.is_from_spain());
    }
    let mut seen = std::collections::HashSet::new();
    clips.retain(|clip| seen.insert(clip.file.clone()));
    clips
}

fn select(css: &str) -> Selector {
    Selector::parse(css).expect("valid Wiktionary selector")
}

fn ancestor<'a>(element: ElementRef<'a>, name: &str) -> Option<ElementRef<'a>> {
    element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|e| e.value().name() == name)
}

fn audio_sources(player: ElementRef<'_>) -> Vec<String> {
    let mut sources = Vec::new();
    for src in player
        .select(&select("source"))
        .filter_map(|s| s.attr("src"))
    {
        let url = src
            .strip_prefix("//")
            .map_or_else(|| src.to_owned(), |s| format!("https://{s}"));
        let Some(path) = url.strip_prefix(COMMONS) else {
            continue;
        };
        // Some players offer only a transcode of an otherwise playable original.
        if let Some((original, _)) = path
            .strip_prefix("transcoded/")
            .and_then(|p| p.rsplit_once('/'))
            && original.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "ogg" | "oga" | "wav" | "flac" | "mp3"
                )
            })
        {
            let original = format!("{COMMONS}{original}");
            if !sources.contains(&original) {
                sources.push(original);
            }
        }
        if !sources.contains(&url) {
            sources.push(url);
        }
    }
    sources
}

fn recording(player: ElementRef<'_>, transcriptions: &[String]) -> Option<Recording> {
    let table = ancestor(player, "table")?;
    let file = table
        .select(&select(".audiometa a[title]"))
        .next()
        .and_then(|a| a.attr("title")?.strip_prefix("File:"))
        .or_else(|| player.attr("resource")?.strip_prefix("./File:"))?
        .replace(' ', "_");
    let sources = audio_sources(player);
    if sources.is_empty() {
        return None;
    }
    let caption = table
        .select(&select("tr > td:first-child"))
        .next()
        .map(|e| e.text().collect::<String>())
        .unwrap_or_default();
    let caption = caption
        .trim()
        .trim_start_matches("Audio")
        .trim_end_matches(':')
        .trim();
    let mut accent = caption
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(caption)
        .to_owned();
    if accent.is_empty() && file.to_ascii_lowercase().starts_with("es-es-") {
        accent = "Spain".into();
    }
    // Wiktionary sometimes nests an audio row underneath its own IPA line.
    let ipa = player
        .ancestors()
        .filter_map(ElementRef::wrap)
        .take_while(|e| e.value().name() != "section")
        .filter(|e| e.value().name() == "li")
        .find_map(|li| {
            li.select(&select(".IPA"))
                .find(|e| ancestor(*e, "li") == Some(li))
        })
        .map(|e| e.text().collect())
        .or_else(|| match transcriptions {
            [only] => Some(only.clone()),
            _ => None,
        });
    Some(Recording {
        file,
        accent,
        ipa,
        sources,
    })
}

pub fn parse(html: &str, language: Language) -> Recordings {
    let doc = Html::parse_document(html);
    let Some(language_section) = doc
        .select(&select("section > h2"))
        .find(|h| h.attr("id") == Some(language.name()))
        .and_then(|h| ancestor(h, "section"))
    else {
        return Recordings::default();
    };
    let mut groups = Vec::new();
    for section in language_section.select(&select("section")) {
        let Some(heading) = section.child_elements().next() else {
            continue;
        };
        if !matches!(heading.value().name(), "h3" | "h4" | "h5" | "h6")
            || heading.text().collect::<String>().split_whitespace().next() != Some("Pronunciation")
        {
            continue;
        }
        // A numbered pronunciation may contain definitions and other subsections.
        let in_section = |e: &ElementRef<'_>| ancestor(*e, "section") == Some(section);
        let transcriptions: Vec<_> = section
            .select(&select(".IPA"))
            .filter(in_section)
            .map(|e| e.text().collect::<String>())
            .filter(|s| s.starts_with(['/', '[']))
            .collect();
        let recordings = section
            .select(&select("table.audiotable audio"))
            .filter(in_section)
            .filter_map(|player| recording(player, &transcriptions))
            .collect();
        groups.push(Group {
            transcriptions,
            recordings,
        });
    }
    Recordings { groups }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(file: &str, accent: &str) -> String {
        format!(
            r#"<table class="audiotable"><tr><td>Audio {accent}:</td><td>
            <audio resource="./File:{file}"><source src="//upload.wikimedia.org/wikipedia/commons/transcoded/a/ab/{file}/{file}.mp3"></audio>
            </td></tr></table>"#
        )
    }

    #[test]
    fn spanish_audio_prefers_spain_and_stays_inside_the_pronunciation_section() {
        let page = format!(
            r#"
            <section><h2 id="English">English</h2><section><h3>Pronunciation</h3>{}</section></section>
            <section><h2 id="Spanish">Spanish</h2><section><h3>Pronunciation</h3>
            {}{}{}<section><h4>Usage notes</h4>{}</section></section></section>"#,
            audio("English.ogg", "(US)"),
            audio("Es-word.ogg", ""),
            audio("Colombia.ogg", "(Colombia)"),
            audio("Madrid.ogg", "(Spain)"),
            audio("Example.ogg", "")
        );
        let recordings = parse(&page, Language::Spanish);
        for clips in [
            recordings.for_word(Language::Spanish),
            recordings.for_reading(Language::Spanish, None, true),
        ] {
            let files: Vec<_> = clips.iter().map(|c| c.file.as_str()).collect();
            assert_eq!(files, ["Madrid.ogg", "Es-word.ogg", "Colombia.ogg"]);
            assert_eq!(clips[0].sources[0], format!("{COMMONS}a/ab/Madrid.ogg"));
            assert_eq!(
                clips[0].credit(),
                "https://commons.wikimedia.org/wiki/File:Madrid.ogg"
            );
            assert!(clips[1].accent.is_empty());
        }
    }

    #[test]
    fn heteronyms_only_offer_recordings_for_their_own_reading() {
        let html = format!(
            r#"<section><h2 id="English">English</h2>
            <section><h3>Etymology 1</h3>{}<section><h4>Pronunciation</h4><span class="IPA">/beɪs/</span>{}</section></section>
            <section><h3>Etymology 2</h3><section><h4>Pronunciation</h4><span class="IPA">/bæs/</span>{}</section></section></section>"#,
            audio("Song.ogg", ""),
            audio("Low.ogg", "(US)"),
            audio("Fish.ogg", "(US)")
        );
        let page = parse(&html, Language::English);
        for (ipa, file) in [("/bæs/", "Fish.ogg"), ("/beɪs/", "Low.ogg")] {
            let clips = page.for_reading(Language::English, Some(ipa), false);
            assert_eq!(clips.len(), 1);
            assert_eq!(clips[0].file, file);
            assert_eq!(page.for_english_ipa(ipa)[0].file, file);
        }
        assert!(page.for_reading(Language::English, None, false).is_empty());
    }
}
