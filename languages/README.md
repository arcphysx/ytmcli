# Languages

A language is one file with everything that ytmcli says. These are part of ytmcli, and
yours can be too. You don't have to know how to program.

| File | Language | Checked by someone who speaks it |
| --- | --- | --- |
| `en.toml` | English, where all others come from | yes |
| `es.toml` | Spanish | not yet |
| `fr.toml` | French | not yet |
| `id.toml` | Indonesian | not yet |
| `pt-BR.toml` | Portuguese (Brazil) | not yet |
| `ru.toml` | Russian | not yet |
| `zh-CN.toml` | Chinese (Simplified) | not yet |

**A computer made the first translations**, and there may be words in them that nobody
would use. If you speak one of these languages, please have a look. Even one corrected
line helps.

## Correct one, or add yours

```sh
ytm languages new de
```

`de` is the [code of the language](https://en.wikipedia.org/wiki/List_of_ISO_639_language_codes).
For a kind of it that only one country uses, add the country: `pt-BR`. This puts a file
into your own folder and says where that is. It has the translation that ytmcli knows, or
the English texts for a new language.

Choose it with `L` in the player, then open the file in any editor. The player shows your
words as soon as you save.

```toml
name = "Deutsch"
english = "German"
translators = ["Your name"]

[tabs]
search = "SUCHE"

[news]
added = '"{song}" ist jetzt in {playlist}.'
```

| At the top | |
| --- | --- |
| `name` | what the people who speak the language call it |
| `english` | what it is called in English |
| `translators` | who has translated or checked it, under names that everyone may see |

Everything else has a name, and its text in quotes. Lines that begin with `#` explain
where the next texts show up.

- Only change what is **between the quotes**. The names in front stay in English.
- **Words in braces**, such as `{song}`, are filled in later. All of them have to be
  there, in any order.
- **Commands** (`ytm login`), single **keys** (press `i`) and **names** (YouTube Music) stay
  as they are.
- A text with `"` in it goes between `'`. If it has both, write `\"`.
- **Shorter is better**, above all for buttons and for the line at the bottom. English
  words are short, and most translations need more room.
- Write to people as a friendly app in your language would.
- What you leave out is shown in English, so you can start with a part.

Words that YouTube Music itself sends, such as "12 songs" in the list of your playlists,
are not in here. They are always English.

Arabic, Hebrew and languages of India such as Hindi are welcome as well, but few terminals
can show them properly. Try some lines first.

## Check it

```sh
ytm languages check de
```

This finds forgotten braces and names with a mistake, texts that are too long for their
place, and says what is still English.

## Share it

1. Copy your file into this folder. Its name is the code of the language, such as `de.toml`.
2. Put the language into the table above.
3. Open a pull request.

Nothing else has to change: every file in this folder becomes part of ytmcli. GitHub checks
it with the same rules as `ytm languages check`, and draws every screen with it to see
whether the words fit.

If you don't use Git, open an [issue](https://github.com/arcphysx/ytmcli/issues) and add
your file or your correction there.

Please only send what you may share. Languages in this folder are part of ytmcli and have
its [MIT License](../LICENSE).

## For programmers

Every text in `en.toml` becomes a function: `news.added` is
`say::news::added(song, playlist)`. So a new text only needs a new line there, and the
compiler complains about one that nobody uses. Other languages show it in English until
somebody translates it. The part `[engine]` is different: these texts have to be the same
as in `crates/engine`, and a test compares them.
