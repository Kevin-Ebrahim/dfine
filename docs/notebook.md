# Your word notebook

| In an entry | What it does |
| --- | --- |
| `f` | Add or remove a favourite word. |
| `n` | Write a note. You can record the book and page, the original passage or your own sentence. |
| `a` | Add your own meaning to the word. |
| `s` | Choose a meaning. Press `Enter` to save it with its example, or `n` to attach a note to it. |
| `m` | Open your word notebook. |
| `b` | Browse your saved meanings. |

When you open a word from a Spanish passage, dfine copies the passage into your note or saved meaning. In the note editor, use `Tab` or `Shift+Tab` to move between fields. Press `Enter` for a new line, `Ctrl+S` to save or `Esc` to cancel.

## Add a missing word

Type the word or phrase in search and select **Add “…”**. If there are spelling suggestions, use the down arrow to reach **Add**. Type a definition and press `Ctrl+S`. Use `Tab` to include a part of speech, an example, a source or the passage where you found it. `Esc` cancels the draft.

The entry opens under **My definition**. You can look it up in the same language from the shell, for example `dfine --lang es "portón de alambre"`. If a dictionary update adds the same word, the entry shows both meanings.

In a passage, press `Enter` on a missing word. The editor keeps the original passage and returns you to that word when you save.

## Find your notes and definitions

Run `dfine --my-words` to open the notebook, or press `Ctrl+N` in search. The command also accepts `--profile`. Press `f` in the list to filter favourites. Open a word and select a note or definition. Press `e` to edit it or `Delete` and then `y` to remove it.

Use `dfine --saved` or press `Ctrl+B` in search for saved meanings. Press `Delete` there to remove the selected meaning. Pipe either command to print your notes or meanings as plain text.

## Quiz yourself

Run `dfine --quiz` to practise your saved meanings. You can also press `r` in the notebook list or `Enter` in saved meanings to start a round.

If one of your sentences includes the word or phrase, the quiz leaves a blank for you to fill in. Press `Enter` to check an answer or `Tab` to reveal it. Add `--lang es` to study Spanish only.

The notebook keeps a copy of each saved definition and example. You can read them even if you remove the dictionary pack.
