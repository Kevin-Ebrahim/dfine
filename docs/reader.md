# Using the reader

| In your shell | What you get |
| --- | --- |
| `dfine on the fence` | A definition of the phrase. Quotes are optional. |
| `dfine --all bank` | Every meaning and available example. Pipe it to `less` for long entries. |
| `dfine -i went` | The full entry in the reader. Press `Enter` to follow the link to *go*. |
| `dfine --reverse smell after rain` | Words that match the description, such as *petrichor*. |
| `dfine --say serendipity` | A spoken pronunciation. This works without a dictionary pack. |

In the browser, type a word and use the arrow keys to preview matches. Press `Enter` to open one. Scroll with the arrow keys or `j` and `k`. Use `PgUp` and `PgDn` for a page at a time. Use `Tab` to select a related word and `Enter` to follow it. `Esc` takes you back to where you were.

If you remember the meaning but forget the word, press `Tab` in the search box. Type a description and press `Enter`. The first meaning search builds a local index. If you replace the dictionary pack, the next meaning search builds a new one.

For spelling suggestions, try `dfine -i` followed by the spelling you have. Exact spellings take priority, so *Polish* and *polish* have separate entries.

For scripts, a lookup exits with `0` for a match, `1` for a missing word and `2` for an error. Definitions go to standard output and spelling suggestions go to standard error.

## Listen to a pronunciation

Press `p` or click **Listen** in an entry. If several accents are available, the first plays automatically. Press a number or click a recording to hear another. For a word like *bass*, choose the fish or the instrument first. `Enter` plays or stops your selection. Press `i` for the recording credit. Press `Esc` to go back one level, or click outside the popup to return to the entry.

Searches and previews stay local. Opening a Wiktionary entry checks for recording links when the cached links are missing or out of date. Playing a recording caches the audio for offline use. Words found only in your notebook use the local voice, as do entries without a recording. For a specific English pronunciation, try `dfine --say --ipa '/bæs/' bass`.

## Read Spanish

Click **Spanish** in the search bar or press `Alt+L`. The browser keeps your query and remembers your language. Press `Enter` if it offers to install the Spanish dictionary. In the shell, use `--lang es` for Spanish.

```sh
dfine --lang es riendas
dfine --lang es --line 'Llegaron a caballo.'
```

*Riendas* means "reins" and links to *rienda*. The second command shows *llegaron* as "they arrived" and *a caballo* as "on horseback". Each result shows the first dictionary meaning. You can type *senor* to find *señor*, while *si* and *sí* have separate entries.

In the Spanish browser, paste a passage into an empty search box or press `Ctrl+L` to type one. Select a word or phrase with the arrow keys and press `Enter` for its other meanings. `Esc` returns you to the passage. In the shell, `--line` also accepts piped text. Add `-i` to open the passage in the reader.

For audio, dfine prefers recordings from Spain. Install `espeak-ng` for the offline Spanish voice. A portable copy needs `espeak-ng` beside `dfine` and its `espeak-ng-data` directory beside the executable. [eSpeak NG](https://github.com/espeak-ng/espeak-ng)
