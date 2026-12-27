# ytmcli

YouTube Music in your terminal, with the looks of an eighties cassette deck.

ytmcli works with free YouTube Music. Sign in with Google and it uses your own
account, including your playlists and your Premium subscription if you have one.

## How it works

ytmcli has its own browser, [Chromium](https://bitbucket.org/chromiumembedded/cef),
which opens the real music.youtube.com where nobody sees it. The terminal shows
what that page is doing and presses its buttons for you.

- **It is the official player.** Adverts play as usual on free accounts. ytmcli
  does not download music, skip adverts or unlock paid features.
- **Your password stays with Google.** You sign in on Google's own page, in a
  normal browser window with an address bar. ytmcli reads nothing in that window.
- **Everything ytmcli adds is Rust.** The part that runs inside the page is
  compiled to WebAssembly, and only a short script to load it is JavaScript.

ytmcli is not made or endorsed by Google or YouTube, whose terms of service
apply when you use it.

## Use

```sh
ytmcli                    # the full-screen player
ytmcli login              # sign in with Google, in a browser window

ytmcli play get lucky     # play the best match
ytmcli toggle             # pause or continue
ytmcli next
ytmcli volume +10
ytmcli seek 1:30
ytmcli playlist road trip # play one of your playlists by name
ytmcli status --json      # for scripts and status bars
ytmcli quit               # stop the music and the background player
```

`ytmcli --help` lists every command.

In the full-screen player, everything can be clicked, and `?` shows the keys:

| Key | Does |
| --- | --- |
| `space` | play or pause |
| `n` `b` | next, previous song |
| `←` `→` | 10 seconds back, forward |
| `+` `-` | volume |
| `s` `r` | shuffle, repeat |
| `/` | search |
| `1` `2` `3` | search, queue, playlists |
| `↑` `↓` `enter` | choose and play |
| `p` | play a whole playlist |
| `i` | sign in with Google |
| `w` | open YouTube Music in a window |
| `d` | leave, the music keeps playing |
| `q` | stop the music and quit |

The background player needs about 1.5 GB of memory, as a browser with one busy
tab does. It quits by itself after 30 minutes without music
or an open player.

## Build

You need a current [Rust](https://rustup.rs) toolchain, CMake and Ninja.

```sh
# macOS
brew install cmake ninja
# Debian and Ubuntu
sudo apt install cmake ninja-build

rustup target add wasm32-unknown-unknown
cargo xtask build
```

The first build downloads Chromium, which takes a few minutes. The result is the
folder `target/ytmcli`. Its parts belong together, so to install ytmcli, link to
it instead of copying the program alone:

```sh
ln -s "$PWD/target/ytmcli/ytmcli" ~/.local/bin/ytmcli   # or any other folder on your PATH
```

### Linux

- ytmcli needs a graphical session (X11, or Wayland with XWayland), because its
  browser does. It does not run on a server over SSH.
- Some systems, such as Ubuntu 24.04, block the sandbox that protects you from
  web pages. ytmcli refuses to start without it. Allow it once after each build:

  ```sh
  sudo chown root:root target/ytmcli/engine/chrome-sandbox
  sudo chmod 4755 target/ytmcli/engine/chrome-sandbox
  ```

## Develop

```sh
git config core.hooksPath .githooks   # once per clone
cargo test --workspace
cargo clippy --workspace --all-targets
```

The hooks need [betterleaks](https://betterleaks.com). They
stop commits that contain secrets, or your computer's or your own name.

| Folder | Contains |
| --- | --- |
| `crates/ytmcli` | the terminal program: commands, full-screen player, themes |
| `crates/engine` | the background player, built on Chromium |
| `crates/page` | runs inside the YouTube Music page. When Google changes the page, `music.rs` is the file to fix |
| `crates/protocol` | the messages between the three |
| `xtask` | builds and packages everything |

Your browser profile, including the Google session, lives in
`~/Library/Application Support/ytmcli` on macOS and `~/.local/share/ytmcli` on
Linux. `ytmcli logout` signs out.

## License

ytmcli is available under the [MIT License](LICENSE). The Chromium browser that
the build adds has its own licenses.
