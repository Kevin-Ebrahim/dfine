use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use dfine::{Dictionary, PACK_FILENAME};
use flate2::{Compression, write::GzEncoder};
use tempfile::tempdir;

fn build(input: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dfine-pack"))
        .arg(input)
        .args(["--snapshot", "2026-10-01", "--output"])
        .arg(output)
        .output()
        .unwrap()
}

fn sample(dir: &Path) -> PathBuf {
    let pack = dir.join(PACK_FILENAME);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/english.jsonl");
    let result = build(&source, &pack);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    pack
}

fn cli(pack: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dfine"))
        .arg("--dictionary")
        .arg(pack)
        .args(args)
        .output()
        .unwrap()
}

fn text(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn preview_and_full_article_cover_the_same_meanings() {
    let tmp = tempdir().unwrap();
    let pack = sample(tmp.path());
    let brief = text(cli(&pack, &["bank"]));
    let full = text(cli(&pack, &["--all", "bank"]));
    assert!(brief.contains("watercourse") && brief.contains("borrow money"));
    assert!(brief.contains("more senses") && !brief.contains('\x1b'));
    for line in brief.lines().filter(|s| s.starts_with("  ")) {
        assert!(full.contains(line));
    }
    assert!(full.contains("Wiktionary") && full.contains("“") && !full.contains("use --all"));
    assert!(text(cli(&pack, &["went"])).contains("simple past of go"));
    assert!(text(cli(&pack, &["on", "the", "fence"])).contains("prepositional phrase"));
}

#[test]
fn capitalization_prefixes_and_suggestions() {
    let tmp = tempdir().unwrap();
    let pack = sample(tmp.path());
    let dict = Dictionary::open(&pack).unwrap();
    for spelling in ["polish", "Polish"] {
        assert!(text(cli(&pack, &[spelling])).starts_with(spelling));
        assert_eq!(
            dict.headwords(spelling, None, 10).unwrap()[0].word,
            spelling
        );
    }
    let first = dict.headwords("polish", None, 1).unwrap();
    let next = dict.headwords("polish", first.last(), 1).unwrap();
    assert_eq!(next[0].word, "Polish");
    assert!(dict.headwords("polish", next.last(), 1).unwrap().is_empty());
    assert_eq!(
        dict.headwords("bank ", None, 5).unwrap()[0].word,
        "bank account"
    );
    assert!(dict.headwords("%", None, 10).unwrap().is_empty());
    assert!(dict.headwords("b_nk", None, 10).unwrap().is_empty());
    let miss = cli(&pack, &["bnak"]);
    assert_eq!(miss.status.code(), Some(1));
    assert!(miss.stdout.is_empty());
    assert!(
        String::from_utf8(miss.stderr)
            .unwrap()
            .contains("Did you mean bank")
    );
    assert_eq!(
        cli(&tmp.path().join("missing"), &["bank"]).status.code(),
        Some(2)
    );
}

#[test]
fn failed_import_preserves_previous_pack_and_ignores_other_languages() {
    let tmp = tempdir().unwrap();
    let input = tmp.path().join("extract.jsonl");
    let pack = tmp.path().join(PACK_FILENAME);
    fs::write(&input, concat!(
        "{\"lang_code\":\"de\",\"word\":\"Mond\",\"pos\":\"noun\",\"senses\":[{\"glosses\":[\"moon\"]}]}\n",
        "{\"lang_code\":\"en\",\"word\":\"café\",\"pos\":\"noun\",\"senses\":[{\"glosses\":[\"A small restaurant.\"]}]}\n",
        "{\"title\":\"Old spelling\",\"redirect\":\"Other spelling\"}\n",
    )).unwrap();
    assert!(build(&input, &pack).status.success());
    fs::write(&input, "{invalid").unwrap();
    assert!(!build(&input, &pack).status.success());
    assert_eq!(Dictionary::open(&pack).unwrap().word_count, 1);
    assert!(text(cli(&pack, &["CAFE\u{301}"])).starts_with("café"));
}

#[test]
fn clean_install_and_failed_update() {
    let tmp = tempdir().unwrap();
    let pack = sample(tmp.path());
    let gzip = tmp.path().join("pack.gz");
    let mut encoder = GzEncoder::new(fs::File::create(&gzip).unwrap(), Compression::fast());
    encoder.write_all(&fs::read(&pack).unwrap()).unwrap();
    encoder.finish().unwrap();

    let bin_dir = tmp.path().join("bin");
    fs::create_dir(&bin_dir).unwrap();
    let bin = bin_dir.join(format!("dfine{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_dfine"), &bin).unwrap();
    let data = tmp.path().join("data");
    let command = || {
        let mut cmd = Command::new(&bin);
        cmd.env_remove("DFINE_DICTIONARY")
            .env("XDG_DATA_HOME", &data);
        cmd
    };
    let missing = command().arg("bank").output().unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("--install")
    );
    assert!(
        command()
            .arg("--install")
            .arg(&gzip)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(text(command().arg("--info").output().unwrap()).contains("12 headwords"));
    let bad_pack = tmp.path().join("truncated.gz");
    fs::write(&bad_pack, &fs::read(gzip).unwrap()[..20]).unwrap();
    assert!(
        !command()
            .arg("--install")
            .arg(bad_pack)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(text(command().arg("bank").output().unwrap()).contains("watercourse"));
}
