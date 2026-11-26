mod article;
mod bookmarks;
mod browser;
mod speech;
mod storage;

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, ensure};
use clap::Parser;
use dfine::{ATTRIBUTION, DATA_LICENSE, Dictionary};

#[derive(Parser)]
#[command(
    version,
    about,
    after_help = "With no word, open the interactive browser.\nSet DFINE_DICTIONARY to use a specific SQLite pack."
)]
struct Args {
    /// Word or phrase to look up.
    #[arg(value_name = "WORD")]
    word: Vec<String>,
    /// Print every sense and available usage examples.
    #[arg(short, long, requires = "word")]
    all: bool,
    /// Open a word in the interactive reader.
    #[arg(short, long, conflicts_with_all = ["all", "info", "install"])]
    interactive: bool,
    /// Speak a word or phrase aloud with the bundled English voice.
    #[arg(long, requires = "word", conflicts_with_all = ["all", "interactive", "info", "install"])]
    say: bool,
    /// Speak this English IPA transcription instead of reading the spelling.
    #[arg(long, requires = "say", value_name = "IPA")]
    ipa: Option<String>,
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
    /// Install the English dictionary, or supply a pack file or URL.
    #[arg(long, num_args = 0..=1, value_name = "PATH|URL", conflicts_with_all = ["word", "info"])]
    install: Option<Option<PathBuf>>,
    /// Show the active dictionary, snapshot and attribution.
    #[arg(long, conflicts_with = "word")]
    info: bool,
}

fn run(args: Args) -> Result<ExitCode> {
    if let Some(source) = args.install {
        let Some(path) = storage::install(source.as_deref())? else {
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
            browser::study::run(start)?;
        } else if args.my_words {
            browser::notebook::print(io::BufWriter::new(io::stdout().lock()))?;
        } else {
            ensure!(!args.quiz, "the quiz needs an interactive terminal");
            let cards = bookmarks::Bookmarks::locate()?.list()?;
            let mut out = io::BufWriter::new(io::stdout().lock());
            for (i, card) in cards.iter().enumerate() {
                if i > 0 {
                    writeln!(out)?;
                }
                for line in article::lines(&card.entry(), true) {
                    writeln!(out, "{line}")?;
                }
            }
            out.flush()?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let term = args.word.join(" ");
    let interactive = args.interactive || (!args.info && args.word.is_empty());
    if !args.word.is_empty() {
        ensure!(!term.trim().is_empty(), "enter a word or phrase");
    }
    if args.say {
        speech::say(term.trim(), args.ipa.as_deref())?;
        return Ok(ExitCode::SUCCESS);
    }
    if interactive {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "the browser needs an interactive terminal; use dfine WORD for plain text"
        );
    }
    let path = storage::locate(args.dictionary)?;
    if args.reverse && !interactive {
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
    let dict = Dictionary::open(&path)?;
    if args.info {
        writeln!(
            io::stdout().lock(),
            "English Wiktionary · {} headwords\nSnapshot {}\n{}\n{}\n{}",
            dict.word_count,
            dict.snapshot,
            path.display(),
            ATTRIBUTION,
            DATA_LICENSE
        )?;
    } else if interactive {
        browser::run(
            &dict,
            &path,
            (!args.word.is_empty()).then_some(term.trim()),
            args.reverse,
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
