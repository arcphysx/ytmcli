# Changelog

What is new for people who use ytmcli. The numbers follow
[Semantic Versioning](https://semver.org): the last one goes up for fixes, the
middle one for new features, and the first one when something works differently
from before.

## Unreleased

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
