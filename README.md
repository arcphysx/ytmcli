<h1 align="center">ytmcli</h1>

<p align="center">
  YouTube Music in your terminal, with the looks of an eighties cassette deck.
</p>

<p align="center">
  <a href="https://github.com/arcphysx/ytmcli/releases/latest"><img src="https://img.shields.io/github/v/release/arcphysx/ytmcli?style=flat-square&amp;labelColor=22143f&amp;color=ff5cab&amp;label=version" alt="Newest version"></a>
  <a href="https://github.com/arcphysx/ytmcli/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/arcphysx/ytmcli/release.yml?event=push&amp;style=flat-square&amp;labelColor=22143f" alt="Build status"></a>
  <a href="#install"><img src="https://img.shields.io/badge/runs_on-macOS_%7C_Linux-4fdfe8?style=flat-square&amp;labelColor=22143f" alt="Runs on macOS and Linux"></a>
  <a href="#how-it-works"><img src="https://img.shields.io/badge/made_with-Rust-ff8a4c?style=flat-square&amp;labelColor=22143f&amp;logo=rust&amp;logoColor=fbeed4" alt="Made with Rust"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/arcphysx/ytmcli?style=flat-square&amp;labelColor=22143f&amp;color=ffd166" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://ko-fi.com/D5S42DAJBW"><img src="https://ko-fi.com/img/githubbutton_sm.svg" alt="Support me on Ko-fi"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#use">Use</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#build">Build</a> ·
  <a href="CHANGELOG.md">What's new</a>
</p>

<p align="center">
  <img src="docs/demo.gif" alt="A walk through ytmcli: installing it, searching for a song, the cassette going in, the queue, karaoke, playlists and shell commands">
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
systems such as Ubuntu 24.04, where it asks before it allows ytmcli to use the
sandbox that protects you from web pages.

There is no download for Macs with an Intel processor. You can still
[build ytmcli yourself](#build) on one.

The app is called ytmcli, its command is `ytm`. Type that to start it.

Most of the download is Chromium, the browser inside ytmcli. Updates are a few
megabytes, except when they come with a newer Chromium.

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
file that your shell reads when it starts.

### Uninstall

```sh
ytm uninstall
```

It shows what it will remove and asks before it does: the app and its command,
your settings, the sign-in with its keychain entry if there is one, the browser's
cache, and the lines for the tab key. Your Google account and your playlists stay
as they are. On Linux, so does an entry called "Chromium Safe Storage" in your
desktop's keyring: every Chromium on the computer shares it.

## How it works

ytmcli has its own browser, [Chromium](https://github.com/chromiumembedded/cef),
which opens the real music.youtube.com where nobody sees it. The terminal shows
what that page is doing and presses its buttons for you.

- **It is the official player.** Adverts play as usual on free accounts. ytmcli
  does not download music, skip adverts or unlock paid features.
- **Your password stays with Google.** You sign in on Google's own page, in a
  normal browser window with an address bar. ytmcli reads nothing in that window.
- **You choose how a Mac keeps your sign-in.** ytmcli asks when you sign in. A
  private folder is the default and never asks for a password. The keychain also
  protects copies of your files, such as backups, but macOS then asks for your
  password after every update of ytmcli. The settings can change it later. Neither
  protects your sign-in from a harmful program that you run yourself.
- **Signing out forgets everything.** ytmcli deletes its browser's whole profile,
  with cookies, history and cache. That works without an internet connection too.
- **It talks to two other places, and says so.** It asks GitHub whether there is
  a new version, unless you turn that off. When you open the lyrics tab, it asks
  [LRCLIB](https://lrclib.net) for the lyrics of the song.
- **Everything ytmcli adds is Rust.** The part that runs inside the page is
  compiled to WebAssembly, and only a short script to load it is JavaScript.

ytmcli is not made or endorsed by Google or YouTube, whose terms of service
apply when you use it.

## Use

```sh
ytm                    # the full-screen player
ytm login              # sign in with Google, in a browser window
ytm logout             # sign out and forget everything about the account

ytm play get lucky     # play the best match
ytm toggle             # pause or continue
ytm next
ytm volume +10
ytm seek 1:30
ytm playlist road trip # play one of your playlists by name
ytm lyrics             # print the words of the current song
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
| `f` | lyrics: follow the music again |
| `i` `o` | sign in with Google, sign out |
| `,` | settings |
| `u` | update ytmcli |
| `w` | open YouTube Music in a window |
| `d` | leave, the music keeps playing |
| `q` | stop the music and quit |
| `F1` to `F4` | the four tabs, even while typing |
| `F7` `F8` `F9` | previous, play or pause, next, even while typing |

Your keyboard's **media keys** and your headphones' buttons control the music
too, whichever window is in front. So does the **Touch Bar** of older MacBooks,
through its Now Playing button. If the Touch Bar shows function keys instead,
iTerm2 labels them with what they do in ytmcli.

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

The background player needs about half a gigabyte of memory, as a browser with one
tab does. ytmcli hides the page from Chromium whenever it can, so that nothing is
drawn that nobody sees. It quits by itself after 30 minutes without music
or an open player.

## Build

You need a current [Rust](https://rustup.rs) toolchain, CMake and Ninja.

```sh
# macOS
brew install cmake ninja
# Debian and Ubuntu. Without a desktop, Chromium's libraries are needed too:
# check_libraries in install.sh lists them.
sudo apt install cmake ninja-build

rustup target add wasm32-unknown-unknown
cargo xtask build
```

The first build downloads Chromium, which takes a few minutes, and checks that it
is exactly the one named in `xtask/chromium.sums`. The result is the folder `target/ytmcli`. Its parts belong together, so to install ytmcli, link to
it instead of copying the program alone:

```sh
mkdir -p ~/.local/bin
ln -s "$PWD/target/ytmcli/ytm" ~/.local/bin/ytm
~/.local/bin/ytm completions   # lets your shell find it, and the tab key complete it
```

### Linux

- ytmcli needs a graphical session (X11, or Wayland with XWayland), because its
  browser does. It does not run on a server over SSH.
- Some systems, such as Ubuntu 24.04, block the sandbox that protects you from
  web pages. ytmcli refuses to start without it. The installer takes care of
  that. For a copy that you build yourself, allow it once after each build:

  ```sh
  sudo chown root:root target/ytmcli/engine/chrome-sandbox
  sudo chmod 4755 target/ytmcli/engine/chrome-sandbox
  ```
- The installer's solution is a file, `/etc/apparmor.d/ytmcli`, that lets programs in
  ytmcli's folder create sandboxes of their own. The folder belongs to you, so
  every program that you run could put itself there and do the same, as on systems
  without this restriction.

## Develop

```sh
git config core.hooksPath .githooks   # once per clone
cargo xtask build                     # also gets Chromium, which the next two need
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
three kinds of computers, as a draft that nobody sees yet. Each kind gets three files:
ytmcli, its Chromium, and both in one for version 0.1.1 and older and for a Linux
without `xz`. When it is done, sign and
publish it. From then on, installed copies offer it as an update.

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
- The first installation is not covered: `install.sh` trusts GitHub.

`cargo xtask stats` shows how many people have opened, cloned and downloaded ytmcli.
GitHub counts them, ytmcli itself does not. It also needs `gh`, and write access to
the repository. GitHub deletes the views and clones after two weeks, so the command
saves them in `~/.config/ytmcli-release/stats.json`.

To move to a newer Chromium, change the version of `cef` in `Cargo.toml`, run
`cargo update --package cef`, and let `cargo xtask chromium` write down the new
checksums.

The hooks need [betterleaks](https://betterleaks.com). They
stop commits that contain secrets, or your computer's or your own name.

| Folder | Contains |
| --- | --- |
| `crates/ytmcli` | the terminal program: commands, full-screen player, themes |
| `crates/engine` | the background player, built on Chromium |
| `crates/page` | runs inside the YouTube Music page. When Google changes the page, `music.rs` is the file to fix |
| `crates/protocol` | the messages between the three |
| `xtask` | builds, packages, signs and publishes everything, and shows the statistics |

Your settings and the browser profile, including the Google session, live in
`~/Library/Application Support/ytmcli` on macOS and `~/.local/share/ytmcli` on
Linux.

## License

ytmcli is made by Arcphysx and available under the [MIT License](LICENSE).

It is made with many Rust libraries of other people. Every download lists them in
`library-licenses/LIBRARIES.txt`, with their licenses.

The browser that comes with it is not part of that. It is the
[Chromium Embedded Framework](https://github.com/chromiumembedded/cef) with
[Chromium](https://www.chromium.org), and has the licenses of those projects and of
the many others in them. Every download has them in the folder `chromium-licenses`.
The `README.txt` there also says what ytmcli leaves out of the browser and where its
source code is. If you pass ytmcli on, pass that folder on too.
