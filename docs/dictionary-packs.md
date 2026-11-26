# Dictionary packs

## Try the small sample

To skip the full dictionary download, run these commands from a clone of this repository. The sample has 14 English headwords.

```sh
cargo run --locked --bin dfine-pack -- examples/english.jsonl --snapshot 2026-10-01 -o sample.sqlite3
cargo run --locked -- -d sample.sqlite3 bank
```

Leave off `bank` to browse the sample.

## Install a pack

A pack is a SQLite file with the definitions for one language. Run `dfine --install` to install English from the shell, or `dfine --lang es --install` for Spanish. The installer looks beside the executable for a pack. For English it also checks the project's GitHub release. If a prepared pack is unavailable, dfine downloads the language extract from Kaikki and builds the dictionary locally.

If you already have a pack, give `--install` its path or URL. It accepts SQLite files and gzip copies. For example, use `dfine --install ./english.sqlite3.gz`. Run `dfine --info` to see which dictionary is active.

## File locations

| Default location | Contents |
| --- | --- |
| `~/.local/share/dfine/` | English and Spanish packs, plus your notebooks in `saved.sqlite3` and `saved-es.sqlite3`. Replacing a pack keeps your notes and saved meanings. |
| `~/.cache/dfine/` | The meaning search index and downloaded recordings in `audio/`. |

dfine respects `XDG_DATA_HOME` and `XDG_CACHE_HOME`. For a portable dictionary, put `english.sqlite3` or `spanish.sqlite3` beside the executable. To choose a file explicitly, use `-d PATH` or set `DFINE_DICTIONARY`. The command line takes priority.

## Build a pack

The pack builder reads Wiktextract JSONL, including gzip files. Download an extract and use the Wiktionary dump date listed for that download as the value of `--snapshot`. Use `-o` to name the finished pack. [English extract](https://kaikki.org/dictionary/English/index.html) · [Spanish extract](https://kaikki.org/dictionary/Spanish/index.html) · [Kaikki raw downloads](https://kaikki.org/dictionary/rawdata.html)

To try a Spanish build with the bundled sample, run these commands in the repository.

```sh
cargo run --locked --bin dfine-pack -- --lang es examples/spanish.jsonl --snapshot 2026-10-01 -o sample-es.sqlite3
cargo run --locked -- --lang es -d sample-es.sqlite3 --line 'Llegaron a caballo.'
```

For a full dictionary, substitute your downloaded file and its dump date. Use a release build for a large extract by adding `--release` after `cargo run`. To share a pack named `english.sqlite3`, run `gzip -nc english.sqlite3 > english.sqlite3.gz`. The recipient can install the compressed file directly.
