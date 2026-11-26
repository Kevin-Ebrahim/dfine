use anyhow::Result;
use clap::Parser;
use dfine::{Language, import};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Build an offline dictionary from Wiktextract JSONL")]
struct Args {
    /// English Wiktionary extract (.jsonl or .jsonl.gz).
    input: PathBuf,
    /// Language of the entries to import.
    #[arg(long, value_enum, default_value = "en")]
    lang: Language,
    /// Date of the upstream Wiktionary dump, e.g. 2026-10-01.
    #[arg(long, value_name = "YYYY-MM-DD")]
    snapshot: String,
    /// Destination SQLite pack.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let output = args
        .output
        .unwrap_or_else(|| PathBuf::from(args.lang.pack()));
    let count = import::build(&args.input, &output, &args.snapshot, args.lang)?;
    eprintln!("Built {} with {count} headwords.", output.display());
    Ok(())
}
