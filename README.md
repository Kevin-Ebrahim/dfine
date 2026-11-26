# dfine

Look up English or Spanish words from your shell, or open a keyboard-driven dictionary to explore. Definitions are in English. Each language has a local pack for offline reading.

```sh
dfine bank                 # compact definition
dfine --all bank | less    # every sense and available examples
dfine on the fence         # phrases work with or without quotes
dfine --reverse smell after rain   # find words by their definitions
dfine -i went              # open an entry in the reader
dfine --say serendipity    # hear a word without opening the reader
dfine --my-words           # open your personal word notebook
dfine --saved              # browse saved senses
dfine --quiz               # practice saved meanings and your own sentences
dfine                      # interactive browser
```

## Try it from source

Build with stable Rust and try the included 14-headword sample. Linux builds need `pkg-config` and the ALSA development files (`alsa-lib` on Arch, `libasound2-dev` on Debian or Ubuntu).

```sh
cargo build --release --locked
target/release/dfine-pack examples/english.jsonl --snapshot 2026-10-01 -o target/sample.sqlite3
target/release/dfine -d target/sample.sqlite3 bank
target/release/dfine -d target/sample.sqlite3
```

Type to search and use **↑/↓** to preview a headword. **Enter** opens the full entry. Scroll with **↑/↓** or **j/k**, or page with **PgUp/PgDn**. An entry such as *went* offers **Enter → go** to follow its base word. **Tab** cycles through additional links. **Esc** returns to the previous reading position or search selection. **q** quits the reader and **Esc** quits search.

Press **Alt+L** in word or meaning search, or click **English** or **Spanish** in the search bar. Your query stays in place and the results switch languages. The browser remembers the language you select. Shell lookups such as `dfine bank` default to English.

Click **Listen** or press **p** to hear the recording from Wiktionary. The pronunciations open in a popup over the entry. When several accents are available, the first plays automatically. Press a number or click a row to hear another. For words with distinct readings, such as `dfine -i bass`, choose the meaning first. **Enter** plays or stops the selection. **i** shows the recording’s Wikimedia Commons credit and license page. Press **Esc** to go back one level, or click outside the popup to return to the entry.

Opening a full entry prepares its recording links in the background. dfine uses cached links when available and checks Wiktionary for missing or outdated ones. Typing, previewing search results, and plain-text definitions stay local. Playing a recording downloads the audio once to `$XDG_CACHE_HOME/dfine/audio` (normally `~/.cache/dfine/audio`) for offline replay.

When a recording is unavailable, dfine uses the local voice. From the shell, `dfine --say bass` prefers a recording and `dfine --say --ipa '/bæs/' bass` plays a recording matched to that exact English transcription when available. The bundled US English voice handles supported transcriptions offline. Both work without a pack.

**Tab** in search switches between word and meaning lookup. In **Meaning**, type a description and press **Enter**. Choose a result with **↑/↓** and press **Enter** to read the matching sense. The first meaning lookup builds an offline index under `$XDG_CACHE_HOME/dfine` (normally `~/.cache/dfine`). It searches individual definitions using word stems and a small set of common synonyms. Replacing the pack builds a fresh index on the next meaning lookup.

Exact spelling takes priority, so `Polish` and `polish` open different entries. A compact entry shows up to two senses for each of the first three parts of speech. Pronunciations appear beside the meanings they apply to. Suggestions prefer standard spellings and can recover some two-letter mistakes in longer words. With `-i`, an unknown word opens the search results so you can edit it or choose a suggestion.

## Read Spanish

Open `dfine` and click **Spanish** or press **Alt+L**. If the pack is missing, the browser shows its source and size. Press **Enter** to install it or **Esc** to return to your search.

```sh
dfine --lang es riendas
dfine --lang es --line 'Llegaron a caballo.'
```

*Riendas* shows “reins” and links to *rienda*. The line above gives two readings, *llegaron* (“they arrived”, from *llegar*) and *a caballo* (“on horseback”). A line shows the first dictionary meaning for each word or recognised expression. Open an entry for other senses and usage labels, such as the polite Mexican use of *¿Mande?*. If you type `senor`, dfine can restore the missing mark and find *señor*. Exact spellings take precedence, so *si* (“if”) and *sí* (“yes”) have separate entries.

In the Spanish browser, paste a line into an empty search field or press **Ctrl+L** to type one. Use **↑/↓** to choose a word or phrase, **Enter** to open it and **Esc** to return to the same place in the line. To start there from the shell, use `dfine --lang es -i --line 'Llegaron a caballo.'`. To read from a pipe, use `dfine --lang es --line`.

Press **p** in a Spanish entry or passage, or try `dfine --lang es --say gracias`. dfine prefers a recording labeled **Spain**, then other Spanish recordings. Its offline fallback also uses the Spain Spanish voice. For that fallback, place `espeak-ng` on your PATH or beside `dfine`. A portable copy needs its `espeak-ng-data` directory beside the executable. [eSpeak NG](https://github.com/espeak-ng/espeak-ng)

Press **s**, choose a sense and press **Enter** to save it with the original line. Press **n** to add a note with the passage already filled in. Use *Source* for the book and page. **f** favourites the word. `dfine --my-words` shows both languages, and `dfine --lang es --my-words` or `dfine --lang es --quiz` selects Spanish. From inside the reader, the notebook and quiz use the active language.

## My words

Press **f** in an entry to favourite it. Press **m** in the reader, **Ctrl+N** in search, or run `dfine --my-words` (also `dfine --profile`) to open your notebook. Choose a word with **↑/↓** and **Enter**. The **f** key in the notebook list shows only favourites, and pressing it again shows all words.

Press **n** in an entry for a word note. To attach a note to a particular meaning, press **s**, choose the sense, then press **n**. Use **Tab** or **Shift+Tab** to move between *Note*, *Source*, *Passage*, and *My sentence*. Fill in any of them and press **Ctrl+S** to save. **Enter** inserts a line break and **Esc** cancels.

Each word can hold several dated notes. In the notebook, select a note to read it, press **e** to edit it, or **Delete** to remove it. Favourite entries, notes, and saved senses live together in the local notebook and remain readable without the pack. Piping `dfine --my-words` prints your word list, notes, and saved senses.

## Save a sense and quiz yourself

Press **s** in an entry, choose the definition with **↑/↓**, and press **Enter** to save it. The preview includes its example when one is available. Bookmarks keep a copy of the word, part of speech, IPA, labels, definition and example. The notebook lives under `$XDG_DATA_HOME/dfine` (normally `~/.local/share/dfine`), in `saved.sqlite3` for English and `saved-es.sqlite3` for Spanish. Both remain readable after replacing or removing a dictionary pack.

Press **b** in the reader, press **Ctrl+B** in search, or run `dfine --saved` to browse bookmarks. **Delete** removes the selected sense. Piping `dfine --saved` prints the saved entries as plain text.

Press **r** in the notebook list, **Enter** in saved senses, or run `dfine --quiz` to start a shuffled round. The quiz includes your own sentences when they contain the headword or the complete saved phrase. It blanks out each occurrence and restores the sentence when you check your answer. Type the headword and press **Enter** to check it, or **Tab** to reveal it. Answers ignore case and extra spaces. The answer screen shows the saved example, and the round ends with your score.

## Install a dictionary pack

Install the command and a prepared SQLite or gzipped SQLite pack.

```sh
cargo install --path . --locked --bin dfine
dfine --install ./english.sqlite3.gz
dfine --info
dfine bank
```

Bare `dfine --install` offers to install `english.sqlite3.gz` or `english.sqlite3` from beside the executable. Otherwise it checks for the GitHub release asset `dictionary-v1/english.sqlite3.gz`. If the asset is missing, it offers to download Kaikki’s English extract and build the pack locally. To use a separately hosted pack, pass its HTTP or HTTPS URL to `--install`. The installer shows the size when available and asks before downloading. A local file given explicitly installs immediately. [Kaikki’s English dictionary](https://kaikki.org/dictionary/English/index.html)

The installer checks the new pack before replacing the current one. It stores the dictionary in `$XDG_DATA_HOME/dfine/english.sqlite3` (normally `~/.local/share/dfine/english.sqlite3`). For a portable installation, place `english.sqlite3` next to the executable. To select a different pack, use `--dictionary PATH` or set `DFINE_DICTIONARY`. The command-line option takes priority.

Spanish uses `spanish.sqlite3` in the same locations. If there is no portable Spanish pack, `dfine --lang es --install` offers to download the Spanish extract from Kaikki and builds the pack locally. You can also supply a prepared SQLite pack with `dfine --lang es --install PATH`. [Kaikki’s Spanish dictionary](https://kaikki.org/dictionary/Spanish/index.html)

A successful lookup exits with status **0**. A missing word exits with **1** and writes suggestions to stderr when available. Usage, pack, audio and terminal errors exit with **2**. Definition output is plain text.

## Build a full pack

Download the English-language edition from Kaikki. It contains many languages with English glosses. The pack builder streams the extract and indexes just the English entries. Set `snapshot` to the **Wiktionary dump date** listed for your download. [Kaikki raw data downloads](https://kaikki.org/dictionary/rawdata.html)

```sh
cargo build --release --locked
curl -fL --retry 2 -o target/wiktextract.jsonl.gz \
  https://kaikki.org/dictionary/raw-wiktextract-data.jsonl.gz
snapshot=2026-10-01
target/release/dfine-pack target/wiktextract.jsonl.gz --snapshot "$snapshot" \
  -o target/release/english.sqlite3
target/release/dfine bank
```

To distribute the pack, run `gzip -nc target/release/english.sqlite3 > english.sqlite3.gz`. Recipients can install that file with `dfine --install`.

The same builder accepts `--lang es` for either the full extract above or the Spanish-only extract. You can try it with the included Spanish sample.

```sh
target/release/dfine-pack --lang es examples/spanish.jsonl --snapshot 2026-10-01 -o target/sample-es.sqlite3
target/release/dfine --lang es -d target/sample-es.sqlite3 --line 'Llegaron a caballo.'
```

## Credits

The samples and dictionary packs contain material by English Wiktionary contributors, extracted by Wiktextract and distributed by Kaikki. The samples come from the October 1, 2026 dump. The pack keeps definitions, grammatical labels, a pronunciation when available, and up to one usage example per sense. Full entries link to the original page and its contributor history. The adapted dictionary data is available under CC BY-SA 4.0. [Wiktionary copyrights](https://en.wiktionary.org/wiki/Wiktionary:Copyrights) · [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) · [Wiktextract](https://github.com/tatuylonen/wiktextract)

Pronunciation recordings are hosted on Wikimedia Commons. Each file’s page identifies its contributor and license. The offline English voice uses flite-rs and speech data from Carnegie Mellon University and the University of Edinburgh. Include the speech license and notices when distributing the binary. [Speech license and notices](licenses/flite-rs/)

English readings for Spanish word forms use inflection data derived from Wiktionary by the `english` crate. [english](https://github.com/gold-silver-copper/english)
