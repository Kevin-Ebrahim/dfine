# Your word notebook

| In an entry | What it does |
| --- | --- |
| `f` | Add or remove a favourite word. |
| `n` | Write a note. You can record the book and page, the original passage or your own sentence. |
| `s` | Choose a meaning. Press `Enter` to save it with its example, or `n` to attach a note to it. |
| `m` | Open your word notebook. |
| `b` | Browse your saved meanings. |

When you open a word from a Spanish passage, dfine copies the passage into your note or saved meaning. In the note editor, use `Tab` or `Shift+Tab` to move between fields. Press `Enter` for a new line, `Ctrl+S` to save or `Esc` to cancel.

## Find your notes

Run `dfine --my-words` to open the notebook, or press `Ctrl+N` in search. The command also accepts `--profile`. Press `f` in the list to filter favourites. Select a note to edit it with `e` or remove it with `Delete`.

Use `dfine --saved` or press `Ctrl+B` in search for saved meanings. Press `Delete` there to remove the selected meaning. Pipe either command to print your notes or meanings as plain text.

## Quiz yourself

Run `dfine --quiz` to practise your saved meanings. You can also press `r` in the notebook list or `Enter` in saved meanings to start a round.

If one of your sentences includes the word or phrase, the quiz leaves a blank for you to fill in. Press `Enter` to check an answer or `Tab` to reveal it. Add `--lang es` to study Spanish only.

The notebook keeps a copy of each saved definition and example. You can read them even if you remove the dictionary pack.
