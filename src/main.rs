mod article;
mod bookmarks;
mod browser;
mod speech;
mod storage;
mod wiktionary;

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, ensure};
use clap::Parser;
use dfine::{ATTRIBUTION, DATA_LICENSE, Dictionary, Language};

#[derive(Parser)]
#[command(
    version,
    about,
    after_help = "With no word, open the interactive browser.\nSet DFINE_DICTIONARY to use a specific SQLite pack."
)]
struct Args {
    /// Dictionary language. Filters saved words and quizzes when specified.
    #[arg(long, value_enum, value_name = "en|es")]
    lang: Option<Language>,
    /// Word or phrase to look up.
    #[arg(value_name = "WORD")]
    word: Vec<String>,
    /// Print every sense and available usage examples.
    #[arg(short, long, requires = "word")]
    all: bool,
    /// Open a word in the interactive reader.
    #[arg(short, long, conflicts_with_all = ["all", "info", "install"])]
    interactive: bool,
    /// Speak a word or phrase aloud in the selected language.
    #[arg(long, requires = "word", conflicts_with_all = ["all", "interactive", "info", "install"])]
    say: bool,
    /// Speak this English IPA transcription instead of reading the spelling.
    #[arg(long, requires = "say", value_name = "IPA")]
    ipa: Option<String>,
    /// Recordings already selected by the interactive reader.
    #[arg(long, hide = true, requires = "say")]
    audio_selection: bool,
    /// Explore a line as dictionary words and phrases.
    #[arg(long, conflicts_with_all = ["all", "say", "reverse", "quiz", "saved", "my_words", "info", "install"])]
    line: bool,
    /// Find words by describing their meaning.
    #[arg(short, long, conflicts_with_all = ["all", "say", "info", "install"])]
    reverse: bool,
    /// Browse saved senses, or print them when piped.
    #[arg(long, conflicts_with_all = ["word", "interactive", "quiz", "reverse", "info", "install"])]
    saved: bool,
    /// Open My words, or print your notebook when piped.
    #[arg(long, visible_alias = "profile", conflicts_with_all = ["word", "all", "say", "interactive", "saved", "quiz", "reverse", "info", "install"])]
    my_words: bool,
    /// Quiz yourself on saved senses and your own sentences.
    #[arg(long, conflicts_with_all = ["word", "interactive", "reverse", "info", "install"])]
    quiz: bool,
    /// Read this SQLite dictionary.
    #[arg(short, long, value_name = "PATH", conflicts_with = "install")]
    dictionary: Option<PathBuf>,
    /// Install the selected dictionary, or supply a pack file or URL.
    #[arg(long, num_args = 0..=1, value_name = "PATH|URL", conflicts_with_all = ["word", "info"])]
    install: Option<Option<PathBuf>>,
    /// Show the active dictionary, snapshot and attribution.
    #[arg(long, conflicts_with = "word")]
    info: bool,
}

fn run(args: Args) -> Result<ExitCode> {
    let lang = args.lang.unwrap_or_default();
    if let Some(source) = args.install {
        let Some(path) = storage::install(source.as_deref(), lang)? else {
            eprintln!("Installation cancelled.");
            return Ok(ExitCode::from(1));
        };
        writeln!(io::stdout().lock(), "Installed {}", path.display())?;
        return Ok(ExitCode::SUCCESS);
    }
    if args.saved || args.quiz || args.my_words {
        let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
        if terminal {
            use browser::study::Start;
            let start = if args.my_words {
                Start::Words
            } else if args.quiz {
                Start::Quiz
            } else {
                Start::Saved
            };
            browser::study::run(start, args.lang)?;
        } else if args.my_words {
            browser::notebook::print(io::BufWriter::new(io::stdout().lock()), args.lang)?;
        } else {
            ensure!(!args.quiz, "the quiz needs an interactive terminal");
            let cards = bookmarks::Bookmarks::cards_in(args.lang)?;
            let mut out = io::BufWriter::new(io::stdout().lock());
            for (i, card) in cards.iter().enumerate() {
                if i > 0 {
                    writeln!(out)?;
                }
                if !card.language.is_english() {
                    writeln!(out, "{}", card.language.name())?;
                }
                for line in article::lines(&card.entry(), true) {
                    writeln!(out, "{line}")?;
                }
            }
            out.flush()?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let piped_line = args.line && args.word.is_empty() && !io::stdin().is_terminal();
    let mut term = args.word.join(" ");
    if piped_line {
        io::stdin().lock().read_to_string(&mut term)?;
    }
    let interactive = args.interactive || (!args.info && args.word.is_empty() && !piped_line);
    if !args.word.is_empty() {
        ensure!(!term.trim().is_empty(), "enter a word or phrase");
    }
    if args.say {
        ensure!(
            args.ipa.is_none() || lang.is_english(),
            "--ipa is available for English pronunciation"
        );
        let word = term.trim();
        let mut spelling = word.to_owned();
        let selection: Option<Vec<_>> = if args.audio_selection {
            serde_json::from_reader(io::stdin().lock())?
        } else {
            None
        };
        let clips = if let Some(clips) = selection {
            clips
        } else {
            let mut local = false;
            let definitions = bookmarks::Bookmarks::definitions(lang)?;
            if let Ok(path) = storage::locate(args.dictionary, lang)
                && let Ok(mut dict) = Dictionary::open_for(&path, lang)
            {
                dict.set_personal_definitions(definitions)?;
                if let Some(hit) = dict.exact(word)? {
                    local = !hit.in_pack();
                    spelling = hit.word;
                }
            } else {
                let key = dfine::lookup_key(word);
                if let Some(found) = definitions
                    .into_iter()
                    .find(|d| dfine::lookup_key(&d.word) == key)
                {
                    local = true;
                    spelling = found.word;
                }
            }
            if local {
                Vec::new()
            } else {
                let recordings =
                    speech::recordings::discover(lang, &spelling, |_| {}).unwrap_or_default();
                match &args.ipa {
                    Some(ipa) => recordings.for_english_ipa(ipa),
                    None => recordings.for_word(lang),
                }
            }
        };
        if let Some(notice) = speech::say(lang, &spelling, args.ipa.as_deref(), &clips)? {
            if args.audio_selection {
                println!("{}", notice.chars().take(160).collect::<String>());
            } else if args.ipa.is_none() || !clips.is_empty() {
                eprintln!("{notice}");
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    if interactive {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "the browser needs an interactive terminal; use dfine WORD for plain text"
        );
        browser::run(
            args.dictionary,
            args.lang,
            (!args.word.is_empty()).then_some(term.trim()),
            args.reverse,
            args.line,
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    let path = storage::locate(args.dictionary, lang)?;
    let mut dict = Dictionary::open_for(&path, lang)?;
    if !args.info && !args.reverse {
        bookmarks::Bookmarks::load_definitions(&mut dict)?;
    }
    if args.line {
        let mut out = io::BufWriter::new(io::stdout().lock());
        for term in dict.passage(&term)? {
            let gloss = if let Some(word) = term.word {
                let entry = dict.entry(&word)?;
                entry
                    .sections
                    .into_iter()
                    .flat_map(|s| s.senses)
                    .next()
                    .map(|s| s.gloss)
            } else {
                None
            };
            writeln!(
                out,
                "{}  {}",
                term.text,
                gloss.as_deref().unwrap_or("No dictionary entry")
            )?;
        }
        out.flush()?;
        return Ok(ExitCode::SUCCESS);
    }
    if args.reverse {
        let index = dfine::ReverseLookup::open(&path, || eprintln!("Indexing definitions…"))?;
        let hits = index.search(&term, 12)?;
        if hits.is_empty() {
            eprintln!("No matching definitions for {term:?}.");
            return Ok(ExitCode::from(1));
        }
        let mut out = io::BufWriter::new(io::stdout().lock());
        for hit in hits {
            writeln!(out, "{} ({})  {}", hit.word.word, hit.part, hit.gloss)?;
        }
        out.flush()?;
        return Ok(ExitCode::SUCCESS);
    }
    if args.info {
        writeln!(
            io::stdout().lock(),
            "{} · {} headwords\nSnapshot {}\n{}\n{}\n{}",
            if lang.is_english() {
                "English Wiktionary"
            } else {
                "Spanish · English Wiktionary"
            },
            dict.word_count,
            dict.snapshot,
            path.display(),
            ATTRIBUTION,
            DATA_LICENSE
        )?;
    } else if let Some(word) = dict.exact(&term)? {
        let entry = dict.entry(&word)?;
        let stdout = io::stdout();
        let mut out = io::BufWriter::new(stdout.lock());
        for line in article::lines(&entry, args.all) {
            writeln!(out, "{line}")?;
        }
        out.flush()?;
    } else {
        let mut matches = dict.suggestions(&term, 5)?;
        if matches.is_empty() {
            matches = dict.headwords(&term, None, 5)?;
        }
        let mut err = io::stderr().lock();
        writeln!(err, "No entry for {term:?}.")?;
        if !matches.is_empty() {
            let names: Vec<_> = matches.iter().map(|word| word.word.as_str()).collect();
            writeln!(err, "Did you mean {}?", names.join(", "))?;
        }
        writeln!(err, "Open this lookup with -i to add a definition.")?;
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(status) => status,
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("dfine: {error:#}");
            ExitCode::from(2)
        }
    }
}
