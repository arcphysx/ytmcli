<h1 align="center">ytmcli</h1>

<p align="center">
  YouTube Music in your terminal, with the looks of an eighties stereo.
</p>

<p align="center">
  <a href="https://github.com/arcphysx/ytmcli/releases/latest"><img src="https://img.shields.io/github/v/release/arcphysx/ytmcli?style=flat-square&amp;labelColor=22143f&amp;color=ff5cab&amp;label=version" alt="Newest version"></a>
  <a href="https://github.com/arcphysx/ytmcli/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/arcphysx/ytmcli/release.yml?event=push&amp;style=flat-square&amp;labelColor=22143f" alt="Build status"></a>
  <a href="#install"><img src="https://img.shields.io/badge/runs_on-macOS_%7C_Linux_%7C_Windows-4fdfe8?style=flat-square&amp;labelColor=22143f" alt="Runs on macOS, Linux and Windows"></a>
  <a href="#how-it-works"><img src="https://img.shields.io/badge/made_with-Rust-ff8a4c?style=flat-square&amp;labelColor=22143f&amp;logo=rust&amp;logoColor=fbeed4" alt="Made with Rust"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/arcphysx/ytmcli?style=flat-square&amp;labelColor=22143f&amp;color=ffd166" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://ko-fi.com/D5S42DAJBW"><img src="https://ko-fi.com/img/githubbutton_sm.svg" alt="Support me on Ko-fi"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#benchmark">Benchmark</a> ·
  <a href="#use">Use</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#build">Build</a> ·
  <a href="CHANGELOG.md">What's new</a>
</p>

<p align="center">
  <img src="docs/demo.gif" alt="A walk through ytmcli: installing it, searching for a song, the cassette going in, the queue, karaoke, likes, playlists and shell commands">
</p>

ytmcli works with free YouTube Music. Sign in with Google and it uses your own
account, including your playlists and your Premium subscription if you have one.

Made by **Arcphysx**.

## Install

On Linux and on Macs with Apple silicon (M1 or newer):

```sh
curl -fsSL https://raw.githubusercontent.com/arcphysx/ytmcli/main/install.sh | sh
```

The script finds out which version your computer needs, checks the download and
puts everything into `~/.local`. It needs no administrator rights, except on
systems such as Ubuntu 24.04, where it asks before it allows the sign-in window to
use the sandbox that protects you from web pages.

There is no download for Macs with an Intel processor. You can still
[build ytmcli yourself](#build) on one.

On Windows 10 and 11, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/arcphysx/ytmcli/main/install.ps1 | iex
```

This puts everything into `%LOCALAPPDATA%\Programs\ytmcli` and that folder on your
PATH, without administrator rights. [Windows](#windows) says what is different there.

The app is called ytmcli, its command is `ytm`. Type that to start it.

The download has about 5 MB, and an update about 3 MB.

ytmcli keeps itself up to date. It tells you about a new version and
installs it when you choose **Update now**. In the settings (`,`) you can let it
install new versions automatically, or turn this off. `ytm update` does it
from the shell. Every update is signed by the author, and ytmcli refuses any other.

[CHANGELOG.md](CHANGELOG.md) says what is new in each version, and
`ytm --version` which one you have.

### Tab completion

The installer offers to set up your shell, so that the tab key completes ytm's
commands: `ytm pl⇥`, or `ytm ⇥⇥` to see all of them. `ytm completions` does the
same later. It works in zsh, bash and fish, and adds a few marked lines to the
file that your shell reads when it starts. For PowerShell, it prints the line that you
can add yourself.

### Uninstall

```sh
ytm uninstall
```

It shows what it will remove and asks before it does: the app and its command,
your settings, the sign-in with its keychain entry if there is one, and the lines for
the tab key or the entry in your PATH. Your Google account and your playlists stay as
they are, and so do themes and languages that you have made yourself.

## Benchmark

Many music apps for the desktop bring a whole browser along. ytmcli did that too, up to
version 0.2.1. Now it plays the music itself, and needs about 20 times less memory.

<p align="center">
  <img src="docs/memory.svg" alt="Memory while a song plays: ytmcli 0.3.0 25 MB, YouTube Music Desktop App 575 MB, YouTube Music in Chromium 591 MB, Pear Desktop 621 MB, ytmcli 0.2.1 with Chromium inside 712 MB">
</p>

| | Inside | Memory | Download | Installed |
| --- | --- | ---: | ---: | ---: |
| **ytmcli 0.3.0** | native Rust | **25 MB** | **6 MB** | **15 MB** |
| [YouTube Music Desktop App](https://github.com/ytmdesktop/ytmdesktop) 2.1.0 | Electron | 575 MB | 93 MB | 288 MB |
| YouTube Music in a browser | Chromium 156 | 591 MB | – | 355 MB |
| [Pear Desktop](https://github.com/pear-devs/pear-desktop) 3.12.1 | Electron | 621 MB | 111 MB | 321 MB |
| ytmcli 0.2.1 | Chromium | 712 MB | 152 MB | 337 MB |

This is no contest between equals. The desktop apps show all of YouTube Music, with its
pictures and videos, and can do things that ytmcli can't. ytmcli 0.2.1 is the closer
comparison: nearly the same player, but with Chromium inside. Players without a browser,
such as those that use mpv, were not measured.

<details>
<summary>How this was measured</summary>

- On 29 December 2026, with the Linux version (arm64) of each player and its usual
  settings, in Docker with Debian 12, on a Mac with Apple silicon.
- Without an account and without a graphics card. All of them played the same song. In
  the desktop apps and the browser, a script started it through their debugging port.
- The memory is the sum of all processes of a player, where shared memory counts once
  (PSS). For ytmcli, that is the background player and the open full-screen player.
- Each number is the median of four or five runs. A run watched the memory for 36 seconds
  within the first minute of the song, after the adverts if there were any.

Other computers, songs and versions give other numbers. On the same Mac without Docker,
where macOS counts memory in its own way, ytmcli 0.3.0 needed 21 to 27 MB and ytmcli 0.2.1
about 450 MB.

</details>

## How it works

ytmcli is a music player of its own, not a browser. It asks YouTube Music's servers
for songs, playlists and sound in the way that YouTube's own page and apps do, decodes
the sound and plays it.

> [!IMPORTANT]
> ytmcli is not the official player. It shows no adverts, and
> [YouTube's terms of service](https://www.youtube.com/t/terms) don't allow players
> like this. Google could block it or act against an account that uses it. Decide for
> yourself whether you want to sign in, and with which account.

- **It only plays.** ytmcli saves no music to your disk. The better sound of Premium is
  only there for accounts that have it.
- **Your password stays with Google.** You sign in on Google's own page, in your own
  browser. ytmcli only takes YouTube's cookies from it when you are done, not your
  password. Whoever has these cookies is signed in as you, so ytmcli shows them to
  nobody but YouTube. [Signing in](#signing-in) says how this works.
- **You choose how a Mac keeps your sign-in.** ytmcli asks when you sign in. A
  private folder is the default and never asks for a password. The keychain also
  protects copies of your files, such as backups, but macOS then asks for your
  password after every update of ytmcli. The settings can change it later. On Windows,
  the sign-in is always encrypted for your Windows account. None of this protects it
  from a harmful program that you run yourself.
- **Signing out forgets everything.** ytmcli deletes the sign-in and all that it
  knows about your account. That works without an internet connection too.
- **What you play counts.** If you are signed in, a song that you have listened to for
  five seconds appears in your YouTube Music history, as it does everywhere else.
- **It talks to two other places, and says so.** It asks GitHub whether there is
  a new version, unless you turn that off. When you open the lyrics tab, it asks
  [LRCLIB](https://lrclib.net) for the lyrics of the song. Covers come from Google's
  picture servers, which are not told who you are.
- **It is made with Rust.** The one exception is YouTube's: addresses of its best
  sound need codes, and the recipe for these is JavaScript. ytmcli runs it with a tiny
  engine that can calculate, but reach neither your files nor the internet.

YouTube changes its servers now and then, without telling anybody. When songs stop
playing, look for an update.

ytmcli is not made or endorsed by Google or YouTube.

## Use

```sh
ytm                    # the full-screen player
ytm login              # sign in with Google, in your browser
ytm logout             # sign out and forget everything about the account

ytm play get lucky     # play the best match
ytm toggle             # pause or continue
ytm next
ytm volume +10
ytm seek 1:30
ytm playlist road trip # play one of your playlists by name
ytm add road trip      # put the current song into it
ytm like               # like the current song
ytm lyrics             # print the words of the current song
ytm theme nord         # other colours
ytm language español   # another language
ytm status --json      # for scripts and status bars
ytm quit               # stop the music and the background player
```

The player opens like an old video tape. Any key skips that, and the settings
(`,`) can turn it off.

`ytm --help` lists every command.

In the full-screen player, everything can be clicked, and `?` shows the keys:

| Key | Does |
| --- | --- |
| `space` | play or pause |
| `n` `b` | next, previous song |
| `←` `→` | 10 seconds back, forward |
| `+` `-` | volume |
| `s` `r` | shuffle, repeat |
| `/` | search |
| `1` `2` `3` `4` | search, queue, playlists, lyrics |
| `↑` `↓` `enter` | choose and play |
| `p` | play a whole playlist |
| `v` `a` | like the chosen song, add it to a playlist |
| `V` `A` | the same for the song that is playing |
| `c` `e` | make a new playlist, change one |
| `x` `z` | take a song out of a playlist, put it back |
| `J` `K` | move a song down, up in a playlist |
| `f` | lyrics: follow the music again |
| `m` | cassette, record player, CD player, DJ board |
| `C` | show the cover of the album, or the player again |
| `t` `L` | themes, languages |
| `i` `o` | sign in with Google, sign out |
| `,` | settings |
| `u` | update ytmcli |
| `w` | open YouTube Music in your browser |
| `d` | leave, the music keeps playing |
| `q` | stop the music and quit |
| `F1` to `F4` | the four tabs, even while typing |
| `F7` `F8` `F9` | previous, play or pause, next, even while typing |

Your keyboard's **media keys** and your headphones' buttons control the music
too, whichever window is in front. So does the **Touch Bar** of older MacBooks,
through its Now Playing button. If the Touch Bar shows function keys instead,
iTerm2 labels them with what they do in ytmcli.

### Players and covers

The deck can play your music in four ways: from a **cassette** with the cover of the album
on its shell, on a **record player** whose arm follows the song, in a **CD player**, or on
a **DJ board**, where the next song already waits on the other turntable. `m` or a click on
its name changes it.

**Point at it with the mouse to see the whole cover.** `C`, the button above it or a click
on the picture keep the cover there, and send it away again. In Ghostty, Kitty, iTerm2 and
WezTerm, it is a sharp picture. Other terminals, and all of them inside tmux, get a version
made of coloured blocks. The settings (`,`) can choose that one everywhere.

The player needs a window with at least 84 columns and 24 rows, and is larger from 96
columns and 35 rows.

### Themes

`t` shows the themes, and everything takes on the colours of the selected one at once.
`enter` keeps it. In the shell, that is `ytm themes` and `ytm theme nord`.

Everybody can make a theme, because it is one small file with colours:

```sh
ytm themes new "My theme"
```

[themes/README.md](themes/README.md) says what the colours are for, and how your theme
becomes part of ytmcli for everyone.

### Languages

ytmcli speaks **English, Español, Français, Bahasa Indonesia, Português (Brasil), Русский
and 简体中文**, in the player, in its commands and in their help. It takes the language of
your computer or terminal. `L` or `ytm language` choose another one, and
`ytm language auto` goes back.

A computer made the translations, and people who speak these languages have not checked
them yet. Everybody can correct one or add another, because a language is one file with
words:

```sh
ytm languages new de
```

[languages/README.md](languages/README.md) says how, and how it becomes part of ytmcli
for everyone.

The names of commands and what `ytm status --json` prints are the same in every language.
Words that come from YouTube Music itself stay English. On a Russian keyboard, the keys of
the player work without switching to English letters.

### Signing in

`i` or `ytm login` opens Google's page in Brave, Chrome, Edge, Chromium or Vivaldi, with
an empty profile that knows nothing about you. Nothing controls the browser while you
sign in. It closes by itself within half a minute after that. Then ytmcli takes YouTube's
cookies from the profile and deletes it.

There are two other ways:

```sh
ytm login --paste     # copy the sign-in of any browser, also on another computer
ytm login --window    # use a small window of ytmcli's own
```

ytmcli uses its own window by itself if you have none of these browsers. Google refuses
such windows for some accounts and says that "this browser or app may not be secure".
Then use another way. There is no such window on Windows, where everybody has Edge.

To use another browser made from Chromium, set `YTMCLI_BROWSER` to its program.

### Playlists and likes

These change your account at YouTube Music, so you have to sign in first, and the
changes appear in its other apps too.

`a` asks which playlist a song goes into, and marks the ones that already have it.
`c` in there makes a new one with this song. Nobody but you can see a new playlist.

In a playlist of your own, `x` takes a song out, and `z` puts the last one back. `J`
and `K` move a song, and so do the arrow keys with `shift`. In the list of your
playlists, `e` changes the name of one and who can see it, and `x` deletes it.
YouTube Music can't bring a deleted playlist back, so ytmcli asks first.

The shell can do nearly all of this too:

```sh
ytm add road trip --song "get lucky"    # the best match instead of the current song
ytm remove road trip                    # take the current song out
ytm unlike

ytm playlists                           # list them
ytm playlists show road trip
ytm playlists create night drive
ytm playlists rename "night drive" "late drive"
ytm playlists share "late drive" link   # or everyone, or nobody
ytm playlists delete late drive
```

### Lyrics

The lyrics tab is a small karaoke stage. Each line lights up when it is sung, below
a ball that hops to the bass, and a click on a line plays from there.

The lyrics and their timing come from [LRCLIB](https://lrclib.net), a free community
database. While the lyrics tab is open, LRCLIB is told the title, artist and length
of each song that plays.

LRCLIB often has several timings for a song, and some are too early or too late.
ytmcli compares them with the music while it plays, by the same levels that move the
meter, and changes to a better one if it hears that. This takes at least eight lines
of singing. It records nothing, and sends nothing.

LRCLIB does not know every song, covers and remixes least of all. ytmcli then shows
the words that YouTube Music has, if there are any, and says that they have no
timing. They don't follow the music, so you scroll them yourself. `ytm lyrics`
prints the same words.

### Memory

On a Mac, the background player needs about 11 MB of memory while music plays and 9 MB
while it is paused. The full-screen player needs another 3 MB while it is open. The
[benchmark](#benchmark) compares an older version with other apps.

The background player quits by itself after 30 minutes without music or an open player.
It remembers the song, the place in it and the queue, also after `ytm quit`: `ytm` shows
them again, and `ytm play` goes on right there. They are in a file that only you can
read, and it goes when you sign out.

## Build

You need a current [Rust](https://rustup.rs) toolchain. On a Mac, the command line tools
of Xcode are the only other thing. [Windows](#windows) needs the C++ tools of Visual
Studio, and Linux these packages:

```sh
# Debian and Ubuntu
sudo apt install gcc pkg-config libasound2-dev libwebkitgtk-6.0-dev
# Fedora
sudo dnf install gcc pkgconf alsa-lib-devel webkitgtk6.0-devel
# Arch
sudo pacman -S base-devel alsa-lib webkitgtk-6.0
```

```sh
cargo xtask build
```

The result is the folder `target/ytmcli`. Its parts belong together, so to install
ytmcli, link to it instead of copying the program alone:

```sh
mkdir -p ~/.local/bin
ln -s "$PWD/target/ytmcli/ytm" ~/.local/bin/ytm
~/.local/bin/ytm completions   # lets your shell find it, and the tab key complete it
```

### Windows

- **The programs are not signed with a certificate**, because these cost money every
  year. If Windows says that it "protected your PC" from a file that you have downloaded
  yourself, "More info" and "Run anyway" start it. The installer compares its download
  with the checksum of the release, and updates have to be signed by the author.
- **Smart App Control blocks ytmcli.** Some new computers with Windows 11 have this
  turned on, and it allows no exceptions. Without it, Windows checks no other program
  this way either, and some versions of Windows can't turn it on again. So think twice
  before you turn it off for ytmcli.
- It looks best in Windows Terminal, which Windows 11 opens by itself. Windows 10 has it
  in the Microsoft Store.
- To build it, you need the C++ tools of
  [Visual Studio](https://visualstudio.microsoft.com/downloads/#build-tools-for-visual-studio-2022).
  Start `target\ytmcli\ytm.exe` then.

### Linux

- The music plays through PipeWire or PulseAudio, and through ALSA without them.
- ytmcli needs no graphical session, except for signing in. Without one, use
  `ytm login --paste`.
- Browsers from Snap can't be used to sign in, because they can't see ytmcli's folder.
- Its own sign-in window needs WebKitGTK: `libwebkitgtk-6.0-4` on Debian and Ubuntu,
  `webkitgtk6.0` on Fedora, `webkitgtk-6.0` on Arch.
- Some systems, such as Ubuntu 24.04, block the sandbox that protects you from
  web pages, and the sign-in window does not open without it. The installer offers a
  solution: a file, `/etc/apparmor.d/ytmcli`, that lets programs in ytmcli's folder
  create sandboxes of their own. The folder belongs to you, so every program that you
  run could put itself there and do the same, as on systems without this restriction.

## Develop

```sh
git config core.hooksPath .githooks   # once per clone
cargo test --workspace
cargo clippy --workspace --all-targets
```

Write what you change for users into `CHANGELOG.md`, below "Unreleased". To publish
a version, let `xtask` raise the number:

```sh
cargo xtask version minor   # or major, patch, or a version such as 1.2.3
```

It puts the new number into `Cargo.toml`, `Cargo.lock` and the changelog, and
prints the commands to commit, tag and push it. GitHub then builds that tag for all
four kinds of computers, as a draft that nobody sees yet. Each kind gets one file for
the installer and a smaller one for updates. Macs and Linux also get a nearly empty one
called `chromium`, without which version 0.2 can't update. When it is done, sign and publish
it. From then on, installed copies offer it as an update.

```sh
cargo xtask publish
```

This needs [gh](https://cli.github.com) and the author's secret key, which
`cargo xtask key` has put into `~/.config/ytmcli-release/signing-key`. Installed
copies know its public half, `crates/ytmcli/release-key.pub`.

- **Keep a copy of the secret key** in a password manager. Without it, nobody who
  has ytmcli gets updates any more, and everybody has to run the installer again.
- **Never store it on GitHub.** It is what keeps somebody who gets into the
  repository from sending an update to everybody. They could still change what the
  next draft is built from, so look at the commits before you sign.
- The first installation is not covered: `install.sh` and `install.ps1` trust GitHub.

`cargo xtask stats` shows how many people have opened, cloned and downloaded ytmcli.
GitHub counts them, ytmcli itself does not. It also needs `gh`, and write access to
the repository. GitHub deletes the views and clones after two weeks, so the command
saves them in `~/.config/ytmcli-release/stats.json`.

GitHub runs the tests for every push, on macOS, Linux and Windows. They also install
ytmcli, update it and remove it like a user. Once a day, macOS and Linux also ask the
real servers of YouTube Music and LRCLIB, without an account, whether ytmcli still works
with them. If something fails twice on both systems, an issue says what, and closes
itself when everything works again. You can ask at any time, too:

```sh
cargo test -p ytmcli -p ytmcli-engine -- --ignored    # on your computer
gh workflow run youtube.yml                           # on GitHub's
```

- **GitHub can't check whether songs play**, because YouTube takes its computers for
  robots. The first command does that on yours.
- **None of this uses an account.** Signing in, whole songs in the sound of Premium and
  real changes to playlists still need a person to try them.
- **GitHub stops the daily check after 60 days without a commit.** Its page below
  "Actions" has a button to start it again.

The hooks need [betterleaks](https://betterleaks.com). They
stop commits that contain secrets, or your computer's or your own name.

| Folder | Contains |
| --- | --- |
| `crates/ytmcli` | the terminal program: commands, full-screen player, covers |
| `crates/engine` | the background player. When YouTube changes something, `youtube.rs` and `parse.rs` are the files to fix |
| `crates/signin` | ytmcli's own window to sign in with Google |
| `crates/protocol` | the messages between ytmcli and its background player |
| `themes` | the colours. [Add yours!](themes/README.md) |
| `languages` | everything that ytmcli says. [Correct or add one!](languages/README.md) |
| `xtask` | builds, packages, signs and publishes everything, and shows the statistics |

Your settings, your own themes and languages and your Google session live in
`~/Library/Application Support/ytmcli` on macOS, `~/.local/share/ytmcli` on Linux and
`%LOCALAPPDATA%\ytmcli` on Windows.

## License

ytmcli is made by Arcphysx and available under the [MIT License](LICENSE).

It is made with many libraries of other people. Every download lists them in
`library-licenses/LIBRARIES.txt`, with their licenses and where their source code is.
