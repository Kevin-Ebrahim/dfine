use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;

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

fn spanish_sample(dir: &Path) -> PathBuf {
    let pack = dir.join("spanish.sqlite3");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/spanish.jsonl");
    let result = Command::new(env!("CARGO_BIN_EXE_dfine-pack"))
        .arg(source)
        .args(["--lang", "es", "--snapshot", "2026-10-01", "-o"])
        .arg(&pack)
        .output()
        .unwrap();
    text(result);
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

#[cfg(target_os = "linux")]
fn offline_player(dir: &Path) -> (Command, PathBuf) {
    let device = dir.join("asound.conf");
    let capture = dir.join("speech.pcm");
    fs::write(
        &device,
        format!(
            r#"
        pcm.!default {{
            type plug
            slave {{
                pcm {{ type file slave.pcm {{ type null }} file "{}" format "raw" }}
                format S16_LE
                rate 16000
                channels 1
            }}
        }}
    "#,
            capture.display()
        ),
    )
    .unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dfine"));
    cmd.env("ALSA_CONFIG_PATH", device)
        .env("DFINE_DICTIONARY", dir.join("missing"))
        .env("XDG_CACHE_HOME", dir)
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .arg("--say");
    (cmd, capture)
}

#[cfg(target_os = "linux")]
fn audible_length(capture: &Path) -> usize {
    let pcm = fs::read(capture).unwrap();
    let (samples, _) = pcm.as_chunks::<2>();
    let audible = |bytes: &[u8; 2]| i16::from_le_bytes(*bytes).unsigned_abs() > 256;
    let first = samples
        .iter()
        .position(audible)
        .expect("expected audible speech");
    samples.iter().rposition(audible).unwrap() - first
}

#[cfg(target_os = "linux")]
#[test]
fn say_plays_the_whole_phrase_without_a_dictionary_or_sound_card() {
    let tmp = tempdir().unwrap();
    let spoken_length = |words: &[&str]| {
        let (mut cmd, capture) = offline_player(tmp.path());
        assert!(text(cmd.args(words).output().unwrap()).is_empty());
        audible_length(&capture)
    };
    let single = spoken_length(&["go"]);
    assert!(spoken_length(&["go", "go", "go", "go"]) > single * 2);
    assert!(spoken_length(&["--ipa", "/beɪs/", "bass"]) > 0);
    assert!(spoken_length(&["--ipa", "/bæs/", "bass"]) > 0);
    let unsupported = offline_player(tmp.path())
        .0
        .args(["--ipa", "/?/", "bass"])
        .output()
        .unwrap();
    assert_eq!(unsupported.status.code(), Some(2));
    assert!(
        String::from_utf8(unsupported.stderr)
            .unwrap()
            .contains("unsupported English transcription")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn offline_playback_prefers_a_cached_spain_recording_then_another_speaker() {
    use sha2::{Digest, Sha256};
    let tmp = tempdir().unwrap();
    let cache = tmp.path().join("dfine/audio");
    fs::create_dir_all(&cache).unwrap();
    let file =
        |key: &str, ext: &str| cache.join(format!("{:x}.{ext}", Sha256::digest(key.as_bytes())));
    let mut recordings = Vec::new();
    for (region, frames) in [("Mexico", 8000), ("Spain", 3200)] {
        let name = format!("{region}.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(file(&name, "audio"), spec).unwrap();
        for i in 0..frames {
            wav.write_sample(if i % 32 < 16 { 4000_i16 } else { -4000 })
                .unwrap();
        }
        wav.finalize().unwrap();
        recordings
            .push(serde_json::json!({"file": name, "accent": region, "ipa": null, "sources": []}));
    }
    let page = serde_json::json!({"groups": [{"transcriptions": [], "recordings": recordings}]});
    fs::write(file("es/gracias", "json"), page.to_string()).unwrap();
    let play = || {
        let (mut cmd, capture) = offline_player(tmp.path());
        let out = cmd
            .env("PATH", "")
            .args(["--lang", "es", "gracias"])
            .output()
            .unwrap();
        let notice = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(text(out).is_empty());
        (audible_length(&capture), notice)
    };
    let (length, notice) = play();
    assert!(
        length.abs_diff(3200) < 80 && notice.is_empty(),
        "Spain: {length} frames, {notice:?}"
    );
    fs::write(file("Spain.wav", "audio"), b"invalid audio").unwrap();
    let (length, notice) = play();
    assert!(
        length.abs_diff(8000) < 80 && notice.contains("Mexico"),
        "Mexico: {length} frames, {notice:?}"
    );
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
    let dict = Dictionary::open(&pack).unwrap();
    let went = dict.entry(&dict.exact("went").unwrap().unwrap()).unwrap();
    let links = dict.related(&went).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].word, "go");
    assert_eq!(cli(&pack, &["-i", "bank"]).status.code(), Some(2));
}

#[test]
fn pronunciation_and_reference_stay_with_their_senses() {
    let tmp = tempdir().unwrap();
    let input = tmp.path().join("words.jsonl");
    let pack = tmp.path().join(PACK_FILENAME);
    fs::write(&input, r#"{"lang_code":"en","word":"bass","pos":"noun","sounds":[{"ipa":"/beɪs/"}],"senses":[{"glosses":["A low tone."]}]}
{"lang_code":"en","word":"bass","pos":"noun","sounds":[{"ipa":"/bæs/"}],"senses":[{"glosses":["A fish."]}]}
{"lang_code":"en","word":"bass","pos":"verb","senses":[{"glosses":["To sing."]}]}
{"lang_code":"en","word":"basses","pos":"noun","senses":[{"glosses":["Plural."],"form_of":[{"word":"bass"},{"word":"missing"}]}]}
{"lang_code":"en","word":"accommodate","pos":"verb","senses":[{"glosses":["To make room."]}]}
{"lang_code":"en","word":"accomodate","pos":"verb","senses":[{"glosses":["Nonstandard spelling."],"tags":["misspelling"],"alt_of":[{"word":"accommodate"}]}]}
{"lang_code":"en","word":"serendipity","pos":"noun","senses":[{"glosses":["A lucky discovery."]}]}
"#).unwrap();
    assert!(build(&input, &pack).status.success());
    for args in [&["bass"][..], &["--all", "bass"][..]] {
        let output = text(cli(&pack, args));
        assert!(output.starts_with("bass\n"));
        assert!(output.contains("noun  /beɪs/\n  1. A low tone."));
        assert!(output.contains("noun  /bæs/\n  2. A fish."));
        assert!(output.contains("verb\n  1. To sing."));
    }
    let dict = Dictionary::open(&pack).unwrap();
    let entry = dict.entry(&dict.exact("basses").unwrap().unwrap()).unwrap();
    let links = dict.related(&entry).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].word, "bass");
    assert_eq!(
        dict.suggestions("accomodte", 5).unwrap()[0].word,
        "accommodate"
    );
    assert_eq!(
        dict.suggestions("serindipty", 5).unwrap()[0].word,
        "serendipity"
    );
    assert!(text(cli(&pack, &["accomodate"])).starts_with("accomodate\n"));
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
fn personal_phrases_join_search_and_survive_a_new_pack_entry() -> anyhow::Result<()> {
    use dfine::{DefinitionFields, Language, PersonalDefinition};
    let tmp = tempdir()?;
    let path = spanish_sample(tmp.path());
    let original = fs::read(&path)?;
    let word = "portón de alambre";
    let definition = PersonalDefinition {
        id: 17,
        revision: 0,
        word: word.into(),
        fields: DefinitionFields {
            gloss: "a gate made of wire".into(),
            ..Default::default()
        },
    };
    let mut dict = Dictionary::open(&path)?;
    assert!(dict.exact(word)?.is_none());
    dict.set_personal_definitions(vec![definition.clone()])?;
    let hit = dict.exact("¿Porton de alambre?")?.unwrap();
    assert!(!hit.in_pack());
    assert_eq!(
        dict.entry(&hit)?.sections[0].senses[0].gloss,
        "a gate made of wire"
    );
    assert_eq!(
        dict.headwords("portó", None, 1)?,
        std::slice::from_ref(&hit)
    );
    assert!(dict.headwords("portó", Some(&hit), 1)?.is_empty());
    assert!(dict.suggestions("portón de alambe", 5)?.contains(&hit));
    let terms = dict.passage("Llegaron al porton de alambre.")?;
    assert_eq!(terms.last().unwrap().word.as_ref(), Some(&hit));
    assert_eq!(fs::read(&path)?, original);
    drop(dict);

    let source = tmp.path().join("update.jsonl");
    fs::write(
        &source,
        r#"{"word":"portón de alambre","lang_code":"es","pos":"noun","senses":[{"glosses":["wire gate"]}]}"#,
    )?;
    dfine::import::build(&source, &path, "new snapshot", Language::Spanish)?;
    let mut updated = Dictionary::open(&path)?;
    updated.set_personal_definitions(vec![definition])?;
    let hits = updated.headwords("portón", None, 10)?;
    assert_eq!(hits.len(), 1);
    assert!(hits[0].in_pack());
    let entry = updated.entry(&hits[0])?;
    assert_eq!(entry.sections.len(), 2);
    assert_eq!(entry.sections[0].senses[0].gloss, "wire gate");
    assert_eq!(entry.sections[1].personal.as_ref().unwrap().id, 17);
    updated.set_personal_definitions(Vec::new())?;
    assert_eq!(updated.entry(&hits[0])?.sections.len(), 1);
    Ok(())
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
    assert!(text(command().arg("--info").output().unwrap()).contains("14 headwords"));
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

#[test]
fn download_shows_size_and_waits_for_consent_before_get() {
    let tmp = tempdir().unwrap();
    let source = sample(tmp.path());
    let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(&fs::read(&source).unwrap()).unwrap();
    let bytes = zip.finish().unwrap();
    let size = bytes.len();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/english.sqlite3.gz",
        listener.local_addr().unwrap()
    );
    let server = thread::spawn(move || {
        for method in ["HEAD", "HEAD", "GET"] {
            let (mut conn, _) = listener.accept().unwrap();
            let mut request = BufReader::new(&conn).lines().map(Result::unwrap);
            let first = request.next().unwrap();
            assert!(
                first.starts_with(&format!("{method} /english.sqlite3.gz ")),
                "{first}"
            );
            for line in request {
                if line.is_empty() {
                    break;
                }
            }
            write!(
                conn,
                "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            if method == "GET" {
                conn.write_all(&bytes).unwrap();
            }
        }
    });
    let data = tmp.path().join("data");
    let install = |answer: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dfine"))
            .args(["--install", &url])
            .env("XDG_DATA_HOME", &data)
            .env("NO_PROXY", "127.0.0.1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(answer).unwrap();
        child.wait_with_output().unwrap()
    };
    let declined = install(b"\n");
    assert_eq!(declined.status.code(), Some(1));
    assert!(
        String::from_utf8(declined.stderr)
            .unwrap()
            .contains(&format!("{size} bytes"))
    );
    assert!(!data.exists());
    let accepted = install(b"yes\n");
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    assert!(text(cli(&data.join("dfine").join(PACK_FILENAME), &["bank"])).contains("watercourse"));
    server.join().unwrap();
}

#[test]
fn reverse_lookup_matches_one_definition_and_tracks_pack_replacement() {
    let tmp = tempdir().unwrap();
    let pack = sample(tmp.path());
    let reverse = |clue: &str| {
        Command::new(env!("CARGO_BIN_EXE_dfine"))
            .args(["--dictionary", pack.to_str().unwrap(), "--reverse", clue])
            .env("XDG_CACHE_HOME", tmp.path().join("cache"))
            .output()
            .unwrap()
    };
    let first = reverse("smell after rain");
    assert!(text(first).starts_with("petrichor (noun)"));
    assert!(text(reverse("fortunate discoveries")).contains("serendipity"));
    assert_eq!(reverse("smell zebra").status.code(), Some(1));
    assert_eq!(reverse("() OR \"*").status.code(), Some(1));
    let extract = tmp.path().join("replacement.jsonl");
    fs::write(&extract, r#"{"word":"replacement","lang_code":"en","pos":"noun","senses":[{"glosses":["An odor after the rain."]}]}"#).unwrap();
    assert!(build(&extract, &pack).status.success());
    assert!(text(reverse("smell after rain")).starts_with("replacement (noun)"));
}

#[test]
fn saved_senses_can_be_read_without_installing_a_dictionary() {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let command = |arg: &str| {
        Command::new(env!("CARGO_BIN_EXE_dfine"))
            .env("XDG_DATA_HOME", &data)
            .env("DFINE_DICTIONARY", tmp.path().join("missing"))
            .arg(arg)
            .output()
            .unwrap()
    };
    assert!(text(command("--saved")).is_empty());
    assert!(text(command("--my-words")).is_empty());
    assert!(text(command("--profile")).is_empty());
    assert!(!data.exists());
    let quiz = command("--quiz");
    assert_eq!(quiz.status.code(), Some(2));
    assert!(
        String::from_utf8(quiz.stderr)
            .unwrap()
            .contains("quiz needs an interactive terminal")
    );
}

#[test]
fn spanish_forms_and_passages_preserve_grammar_phrases_and_accents() {
    let tmp = tempdir().unwrap();
    let pack = spanish_sample(tmp.path());
    let lookup = |word: &str| text(cli(&pack, &["--lang", "es", "--all", word]));
    assert!(lookup("riendas").contains("reins · plural of rienda"));
    assert!(lookup("dijo").contains("he/she said · third-person singular preterite"));
    let fueron = lookup("fueron");
    assert!(fueron.contains("they went") && fueron.contains("they were"));
    let polite = lookup("¿Mande?");
    assert!(polite.contains("Mexico") && polite.contains("polite") && polite.contains("#Spanish"));
    assert!(lookup("si").contains("if, whether"));
    assert!(lookup("si\u{301}").contains("yes, yeah"));
    assert!(lookup("senor").starts_with("señor"));
    assert!(lookup("senoria").starts_with("señoría"));
    assert!(lookup("arbol").starts_with("árbol"));
    let ambiguous = cli(&pack, &["--lang", "es", "termino"]);
    assert_eq!(ambiguous.status.code(), Some(1));
    let choices = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(choices.contains("término") && choices.contains("terminó"));
    assert!(
        text(cli(&pack, &["--lang", "es", "--line", "¿Que tal?"]))
            .starts_with("Que tal  how are you?")
    );
    let info = text(cli(&pack, &["--lang", "es", "--info"]));
    assert!(info.contains("Spanish · English Wiktionary"));
    let dict = Dictionary::open(&pack).unwrap();
    let form = dict
        .entry(&dict.exact("llegaron").unwrap().unwrap())
        .unwrap();
    assert_eq!(dict.related(&form).unwrap()[0].word, "llegar");

    let mut child = Command::new(env!("CARGO_BIN_EXE_dfine"))
        .arg("-d")
        .arg(&pack)
        .args(["--lang", "es", "--line"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all("¡Llegaron a caballo! Zzzzzz. A, caballo. A\ncaballo.".as_bytes())
        .unwrap();
    let output = text(child.wait_with_output().unwrap());
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines.len(), 7);
    assert!(lines[0].starts_with("Llegaron  they arrived · "));
    assert!(lines[1].starts_with("a caballo  on horseback"));
    assert_eq!(lines[2], "Zzzzzz  No dictionary entry");
    assert_eq!(
        &lines[3..],
        ["A  to", "caballo  horse", "A  to", "caballo  horse"]
    );
}

#[test]
fn spanish_install_coexists_with_an_older_english_pack_and_rejects_a_mixup() {
    let tmp = tempdir().unwrap();
    let english = sample(tmp.path());
    let spanish = spanish_sample(tmp.path());
    rusqlite::Connection::open(&english)
        .unwrap()
        .execute_batch("ALTER TABLE metadata DROP COLUMN language; PRAGMA user_version=1;")
        .unwrap();
    let data = tmp.path().join("data");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dfine"))
            .env_remove("DFINE_DICTIONARY")
            .env("XDG_DATA_HOME", &data)
            .args(args)
            .output()
            .unwrap()
    };
    let english = english.to_str().unwrap();
    text(run(&["--install", english]));
    text(run(&[
        "--lang",
        "es",
        "--install",
        spanish.to_str().unwrap(),
    ]));
    let wrong = run(&["--lang", "es", "--install", english]);
    assert_eq!(wrong.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&wrong.stderr).contains("expected a Spanish pack, found English")
    );
    fs::write(data.join("dfine/tui-language"), "es\n").unwrap();
    assert!(text(run(&["bank"])).contains("watercourse"));
    assert!(text(run(&["--lang", "es", "riendas"])).contains("reins"));
}
