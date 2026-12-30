# Themes

A theme is one small file with colours. These are part of ytmcli, and yours can be too.

## Make one

```sh
ytm themes new "My theme" --author "Your name"
```

This puts a copy of the first theme into your own folder and says where that is. Choose
it with `t` in the player, then open the file in any editor. The player shows the new
colours as soon as you save.

```toml
#:schema https://raw.githubusercontent.com/arcphysx/ytmcli/main/themes/schema.json
name = "Sunset Drive"
author = "Arcphysx"
about = "Neon lights on a warm evening in 1985"

[colors]
background = "#1a1033"
panel = "#22143f"
line = "#5f4594"
text = "#fbeed4"
muted = "#a594cb"
accent = "#ff5cab"
detail = "#4fdfe8"
display = "#ffb84a"
good = "#7df0a0"
warning = "#ff8570"
selection = "#4d2780"
gradient = ["#ffd166", "#ff8a4c", "#ff4fa3", "#8a5cff"]
```

| At the top | |
| --- | --- |
| `name` | what people see in the list, up to 24 characters |
| `author` | who made it, under a name that everyone may see |
| `about` | one sentence about its mood. You can leave it out |
| `source` | a link to where the colours come from, if they are someone else's |

| Colour | Is for |
| --- | --- |
| `background` | behind everything |
| `panel` | the deck, the lists and the dialogs |
| `line` | borders and unlit lamps |
| `text` | titles and everything else that matters |
| `muted` | text that steps back, such as hints |
| `accent` | headings, the text cursor, the selected tab, the head of the tone arm |
| `detail` | artists and other details worth noticing |
| `display` | the clock and everything else that glows on the deck |
| `good` | something works: playing, signed in |
| `warning` | something went wrong |
| `selection` | behind the selected row |
| `gradient` | four colours from left to right: progress bar, level meter, logo |

All of these are needed. The rest follows from them, unless you choose it yourself:

| Colour | Is for | Without it |
| --- | --- | --- |
| `hover` | behind what the mouse points at | between `panel` and `selection` |
| `key` | the deck's keys, the cassette's label, the tone arm | `text` |
| `key_hover` | a key below the mouse | a stronger `key` |
| `key_shadow` | the lower edge of a key | between `key` and `ink` |
| `ink` | what is printed on the keys | `background` |
| `gold` | the Premium badge, two colours | made from `display` |
| `sky` | behind the lyrics and the opening: the top and the horizon | made from `background` and `accent` |
| `grid` | the floor below the lyrics | `accent` |

Editors that know TOML schemas complete and check the names while you type.

## Check it

```sh
ytm themes check my-theme
```

This says what is missing, and which colours are too close to each other to be read.

## Share it

1. Copy your file into this folder. Its name is the name of the theme in small letters,
   with a `-` between the words: "My theme" is `my-theme.toml`.
2. Open a pull request. A picture of the player with your theme helps.

Nothing else has to change: every file in this folder becomes part of ytmcli. GitHub
checks it with the same rules as `ytm themes check`.

- With somebody else's colours, name them as the `author`, and put their page into `source`.
- Please only send what you may share. Themes in this folder are part of ytmcli and have
  its [MIT License](../LICENSE).
