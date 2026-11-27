# dfine

Look up English and Spanish words in your terminal. Definitions are in English. Once you install a dictionary, you can read it offline.

## Quick start

You'll need [stable Rust and Cargo](https://www.rust-lang.org/tools/install). On Linux, you also need a C compiler, `pkg-config` and the ALSA development files. The ALSA package is `libasound2-dev` on Debian or Ubuntu and `alsa-lib` on Arch.

```sh
cargo install --git https://github.com/Kevin-Ebrahim/dfine --locked --bin dfine
dfine
```

On first launch, dfine shows the dictionary download size. Press `Enter` to install it. When the search box appears, type `bank` and press `Enter` to read the entry. Press `q` to quit.

Next time, run `dfine bank` for a definition right in your shell, or `dfine` to browse.

To try a lookup before downloading a full dictionary, use the [14-word sample](docs/dictionary-packs.md#try-the-small-sample).

## Everyday commands

| Command | What it does |
| --- | --- |
| `dfine --all bank` | Show every meaning and available example. |
| `dfine --reverse smell after rain` | Find a word by its meaning, such as *petrichor*. |
| `dfine --lang es riendas` | Look up a Spanish word. |
| `dfine --say serendipity` | Hear the word aloud. |
| `dfine --my-words` | Open your favourites, notes and saved meanings. |

In the search box, press `Alt+L` to switch languages and install Spanish on first use. In an entry, press `p` to listen, `f` to favourite the word or `n` to write a note.

Missing a word? Select **Add** in the search results, type your definition and press `Ctrl+S`. You can then look it up from the browser or the shell.

## Guides

- [Using the reader](docs/reader.md) covers search, pronunciation and Spanish passages.
- [Your word notebook](docs/notebook.md) explains how to save a meaning, record where you saw it and quiz yourself.
- [Dictionary packs](docs/dictionary-packs.md) covers samples, downloads and storage.
- [Credits and licenses](docs/credits.md) lists the sources for the dictionary and audio.
