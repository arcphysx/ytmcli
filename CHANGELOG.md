# Changelog

What is new for people who use ytmcli. The numbers follow
[Semantic Versioning](https://semver.org): the last one goes up for fixes, the
middle one for new features, and the first one when something works differently
from before.

## Unreleased

## 0.6.0 (2026-12-31)

- **ytmcli remembers your music.** When the background player quits, after 30 minutes
  without music or with `ytm quit`, the song, the place in it and the queue are still there
  the next time. `ytm play` goes on where you stopped.
- **It needs less than half of the memory.** On a Mac, the background player went from
  29 MB to 11 MB while music plays, and from 24 MB to 9 MB while it is paused. The
  full-screen player went from 8 MB to 3 MB. Linux and Windows get a part of this, which
  has not been measured.
- With Premium, the background player keeps another 4 MB on the disk instead of in memory.

## 0.5.0 (2026-12-30)

- **ytmcli runs on Windows**, with the same player and commands as on macOS and Linux. One
  line in PowerShell installs it: the README has it. The media keys work, and the song
  is in the volume panel. It needs Windows 10 (version 1803 or newer) or Windows 11.
- **ytmcli speaks seven languages**: English, Spanish, French, Indonesian, Portuguese
  (Brazil), Russian and Chinese (Simplified). It takes the language of your computer.
  `L` in the player or `ytm language` choose another one, and `ytm language english` is
  the way back if you liked it as it was.
- These translations come from a computer. If you speak one of the languages, you can
  correct it, and everybody can add another one with `ytm languages new`.
- Mistakes in a command are explained in simpler words.
- On a Russian keyboard, the keys of the player work without switching to English letters.

## 0.4.0 (2026-12-30)

- **Three more players**: a record player, a CD player and a DJ board. `m` or a click on
  the name changes it.
- **The cover of the album** is on the cassette and on the labels of the records. Point at
  the player with the mouse to see all of it, and press `C` or click to keep it there. It
  is a sharp picture in Ghostty, Kitty, iTerm2 and WezTerm, and made of coloured blocks in
  other terminals.
- **Themes.** `t` shows ten of them, five new ones in the style of ytmcli and well-known
  ones such as Dracula, Nord, Gruvbox and Catppuccin. A theme is one small file, so
  everybody can make one with `ytm themes new` and share it.
- **The sign-in works for more people.** Google refused ytmcli's own window for some
  accounts, because "this browser or app may not be secure". The sign-in now opens in
  Brave, Chrome, Edge, Chromium or Vivaldi if you have one of them. `ytm login --window`
  still uses the window.
- The settings fit on smaller screens.

## 0.3.0 (2026-12-29)

- ytmcli plays the music itself now, and no longer has a browser inside. It downloads
  about 5 MB instead of more than 100 MB, and needs about 30 MB of memory while music
  plays instead of about 450 MB.
- This also means that ytmcli is not the official player any more. It shows no
  adverts, and YouTube's terms of service don't allow such a player. "How it works" in
  the README says what that means for you.
- **Please sign in once more**, with `i` or `ytm login`. The old sign-in was inside the
  browser, which goes with the first start of this version.
- **Your playlists can be changed.** Add songs to them with `a`, make new ones with `c`,
  and take songs out, move them, rename and delete playlists, or choose who can see
  them. The shell can do it with `ytm add`, `ytm remove` and `ytm playlists`.
- Songs can be liked, with `v` or `ytm like`. A heart marks them.
- With YouTube Music Premium, songs play with 256 kbit/s.
- The sign-in opens in a small window. `ytm login --paste` takes the sign-in of your
  own browser instead, on computers without a screen for example.
- The songs that you play appear in your YouTube Music history, if you are signed in.
- On Linux, ytmcli no longer needs a graphical session. The sign-in window needs
  WebKitGTK.
- `w` and `ytm window` open YouTube Music in your own browser.
- `ytm status --json` no longer has the field `ad`. The song has a new one, `liked`.
- On Linux, the old browser may leave an entry called "Chromium Safe Storage" in your
  keyring. Every Chromium on the computer shares it, so ytmcli leaves it alone.

## 0.2.1 (2026-12-28)

- Lyrics fit the singing better. A line now lights up as a whole when it begins,
  because nobody knows when its single words are sung. The colour used to crawl
  through it, far behind the singer if a break followed.
- LRCLIB often has several timings for a song, and some are too early or too late.
  ytmcli now listens which one fits the music, and changes to it while the song plays.
- Notes light up in turn during long breaks between verses, as they always should have.

## 0.2.0 (2026-12-28)

- Lyrics follow the music exactly. The estimated timing and its setting are gone.
  The timing comes from LRCLIB, which is told which songs play while the lyrics tab is
  open. For songs without timing, ytmcli shows the words that YouTube Music has, and
  says that they don't follow the music.
- Updates are a few megabytes, because Chromium is only downloaded again when it has
  changed. The first installation is a third smaller too.
- The background player needs less memory while music plays: about 40% less on a Mac
  and about 20% less on Linux.
- The downloads come with the licenses of the Chromium Embedded Framework and of the
  Rust libraries in ytmcli, which were missing, and say where the source code of the
  browser is.

## 0.1.1 (2026-12-27)

- No more downloads for Macs with an Intel processor. You can still build ytmcli
  yourself on one.

## 0.1.0 (2026-12-27)

The first version.

- A full-screen player in the looks of an eighties cassette deck, with search,
  queue, playlists and lyrics. Everything works by key and by mouse.
- Plays through the official web player in a built-in browser that nobody sees.
- Signing in with Google in a browser window. Signing out deletes everything that
  the browser knew. YouTube Music Premium shows as a badge.
- Lyrics on a karaoke stage, with exact timing from LRCLIB for those who want it.
- Commands such as `ytm play`, `ytm next` and `ytm status` for the shell and for
  scripts, completed by the tab key.
- Media keys, headphone buttons and the Touch Bar control the music.
- An opening from the days of video tapes. The settings can turn it off.
- Installing with one line on macOS and Linux, and `ytm uninstall` to remove
  everything again.
- Updates from inside the player. Each one is signed, and nothing else is installed.
