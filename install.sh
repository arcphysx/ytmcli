#!/bin/sh
# Installs ytmcli, YouTube Music in your terminal, for the current user:
#
#   curl -fsSL https://raw.githubusercontent.com/arcphysx/ytmcli/main/install.sh | sh
#
# It finds out which download this computer needs, checks it, and puts it here:
#
#   ~/.local/lib/ytmcli/<version>/          one folder per version
#   ~/.local/lib/ytmcli/current             link to the version in use
#   ~/.local/bin/ytm                        link to the program
#
# ytmcli updates itself inside the same folders. `ytm uninstall` removes them and
# everything else that ytmcli has stored.
set -eu

releases=${YTMCLI_RELEASES:-https://github.com/arcphysx/ytmcli/releases}
folder=$HOME/.local/lib/ytmcli
programs=$HOME/.local/bin

say() { printf '%s\n' "$*"; }
fail() {
  printf 'ytmcli: %s\n' "$*" >&2
  exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }
# Prints a question and reads the answer. The script itself may come through a
# pipe, so this needs the terminal, and fails without one.
ask() {
  (: </dev/tty >/dev/tty) 2>/dev/null || return 1
  printf '%s [Y/n] ' "$1" >/dev/tty
  read -r answer </dev/tty || return 1
  case $answer in '' | [Yy]*) ;; *) return 1 ;; esac
}

platform() {
  case $(uname -s) in
    Darwin) system=macos ;;
    Linux) system=linux ;;
    MINGW* | MSYS* | CYGWIN*) fail "there is no Windows version yet. It should work inside WSL 2." ;;
    *) fail "there is no version for $(uname -s) yet." ;;
  esac
  case $(uname -m) in
    arm64 | aarch64) processor=arm64 ;;
    x86_64 | amd64) processor=x64 ;;
    *) fail "there is no version for $(uname -m) processors." ;;
  esac
  # A shell that Rosetta translates calls an Apple processor x86_64.
  if [ "$system" = macos ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
    processor=arm64
  fi
  if [ "$system-$processor" = macos-x64 ]; then
    fail "there is no version for Macs with an Intel processor. You can build it yourself: https://github.com/arcphysx/ytmcli#build"
  fi
  if [ "$system" = linux ] && [ -z "$(getconf GNU_LIBC_VERSION 2>/dev/null || true)" ]; then
    fail "it needs a Linux system with glibc, such as Ubuntu, Debian, Fedora or Arch."
  fi
  echo "$system-$processor"
}

# download <file of the releases page> <where to put it> [progress]
download() {
  if has curl; then
    if [ "${3:-}" = progress ] && [ -t 2 ]; then look=--progress-bar; else look=-sS; fi
    curl -fL $look --connect-timeout 15 -o "$2" "$releases/$1"
  elif has wget; then
    if [ "${3:-}" = progress ] && [ -t 2 ]; then look=-nv; else look=-q; fi
    wget $look -O "$2" "$releases/$1"
  else
    fail "please install curl first."
  fi && [ -s "$2" ]
}

hash_of() {
  if has sha256sum; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Prints the hash that the release names for a file, or nothing.
listed() { awk -v name="$1" '$2 == name || $2 == "*" name { print $1 }' "$work/sums"; }

# Downloads a file of the release, checks it and unpacks it.
fetch() {
  expected=$(listed "$1")
  [ -n "$expected" ] || fail "version $version is not available for $platform."
  download "download/v$version/$1" "$work/$1" progress || fail "the download failed."
  [ "$(hash_of "$work/$1")" = "$expected" ] || fail "the download is damaged. Please try again."
  tar -xf "$work/$1" -C "$work" || fail "the download can't be unpacked."
  rm "$work/$1"
}

# Uses the Chromium of a version that is already here, if it is the right one.
# Both then share the files, which chromium.txt lists after its first line.
share_chromium() {
  for old in "$folder"/[0-9]*; do
    cmp -s "$old/chromium.txt" "$work/ytmcli/chromium.txt" 2>/dev/null || continue
    sed 1d "$old/chromium.txt" | while IFS= read -r part; do
      cp -Rl "$old/$part" "$work/ytmcli/$part" 2>/dev/null || return 1
    done && return
  done
  return 1
}

# The browser needs libraries that every desktop has, but a small system may not.
check_libraries() {
  has ldd || return 0
  missing=$(ldd "$1/engine/libcef.so" 2>/dev/null | awk '/not found/ { print "  " $1 }' | sort -u)
  [ -n "$missing" ] || return 0
  say ''
  say "These libraries are missing on this system, and ytmcli does not start without them:"
  say "$missing"
  if has apt-get; then
    # Newer systems have another name for this one, and some don't know the old one.
    sound=libasound2
    if apt-cache show libasound2t64 >/dev/null 2>&1; then sound=libasound2t64; fi
    say "This usually installs all of them:"
    say "  sudo apt install libnss3 libatk-bridge2.0-0 libcups2 libgbm1 $sound libxkbcommon0 libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libpango-1.0-0 libcairo2"
  fi
}

# Ubuntu and some others only let named programs use the sandbox that protects
# the user from web pages. Prints whether this system does.
restricts_sandbox() {
  [ "$(sysctl -n kernel.apparmor_restrict_unprivileged_userns 2>/dev/null || true)" = 1 ] &&
    [ ! -e /etc/apparmor.d/ytmcli ]
}

allow_sandbox() {
  profile="abi <abi/4.0>,
include <tunables/global>
profile ytmcli $folder/*/engine/ytmcli-engine flags=(unconfined) {
  userns,
  include if exists <local/ytmcli>
}"
  say ''
  say "This system blocks the sandbox that protects you from web pages. ytmcli does"
  say "not start without it. One file, /etc/apparmor.d/ytmcli, allows it for programs"
  say "in ytmcli's folder, also after updates. Other programs that you run could use"
  say "that folder too. Creating the file needs your administrator password."
  if has sudo && ask "Create it now?"; then
    printf '%s\n' "$profile" | sudo tee /etc/apparmor.d/ytmcli >/dev/null &&
      sudo apparmor_parser -r /etc/apparmor.d/ytmcli && return
  fi
  say ''
  say "To do it yourself, put this into /etc/apparmor.d/ytmcli:"
  say ''
  say "$profile"
  say ''
  say "Then run: sudo apparmor_parser -r /etc/apparmor.d/ytmcli"
}

# Lets ytm add a few lines to the startup file of the user's shell, which put it
# on the PATH and complete its commands with the tab key. Fails if the user does
# not want that.
set_up_shell() {
  case ${SHELL:-} in
    */zsh | */bash | */fish) ;;
    *) return 1 ;;
  esac
  for file in "${ZDOTDIR:-$HOME}/.zshrc" "$HOME/.bashrc" "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile" \
    "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/ytmcli.fish"; do
    if grep -qs '>>> ytmcli >>>' "$file"; then return 0; fi
  done
  say ''
  say "A few lines in the startup file of ${SHELL##*/} let it find ytm, and complete its"
  say "commands when you press the tab key."
  ask "Add them now?" && "$folder/current/ytm" completions
}

# The line that puts a folder on the PATH of the user's shell.
path_hint() {
  # shellcheck disable=SC2016 # Meant for the user's shell, not for this one.
  line='export PATH="$HOME/.local/bin:$PATH"'
  case ${SHELL:-} in
    */zsh) say "  echo '$line' >> ~/.zshrc && source ~/.zshrc" ;;
    */bash) say "  echo '$line' >> ~/.bashrc && source ~/.bashrc" ;;
    */fish) say "  fish_add_path ~/.local/bin" ;;
    *) say "  $line" ;;
  esac
}

main() {
  platform=$(platform)
  has tar || fail "please install tar first."
  link=$programs/ytm
  [ ! -e "$link" ] || [ -L "$link" ] || fail "$link already exists and is not a link. Please move it away first."

  mkdir -p "$folder" "$programs"
  work=$(mktemp -d "$folder/.install.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  trap 'exit 1' HUP INT TERM

  download latest/download/VERSION "$work/version" || fail "no release was found at $releases"
  version=$(cat "$work/version")
  # It becomes a folder name, so it has to look like 1.2.3.
  case $version in
    '' | *[!0-9.]* | .* | *. | *..*) fail "the release has an unknown version." ;;
  esac

  if [ -x "$folder/$version/ytm" ]; then
    say "ytmcli $version is already here."
  else
    say "Downloading ytmcli $version for $platform..."
    download "download/v$version/SHA256SUMS" "$work/sums" || fail "the list of checksums is missing."
    # Not every Linux can unpack xz. For the others, there is one file with everything.
    if { [ "${platform%-*}" = macos ] || has xz; } && [ -n "$(listed "ytmcli-$platform.tar.xz")" ]; then
      fetch "ytmcli-$platform.tar.xz"
      if ! share_chromium; then
        say "Downloading Chromium, the browser that ytmcli is built on..."
        fetch "chromium-$platform.tar.xz"
      fi
    else
      fetch "ytmcli-$platform.tar.gz"
    fi
    [ "$("$work/ytmcli/ytm" -V)" = "ytmcli $version" ] || fail "it does not run on this computer."
    rm -rf "${folder:?}/$version"
    mv "$work/ytmcli" "$folder/$version"
  fi

  if [ -d "$folder/current" ] && [ ! -L "$folder/current" ]; then fail "$folder/current is not a link."; fi
  ln -sfn "$version" "$folder/current"
  ln -sfn "$folder/current/ytm" "$link"

  if [ "${platform%-*}" = linux ]; then
    check_libraries "$folder/$version"
    if restricts_sandbox; then allow_sandbox; fi
  fi

  say ''
  say "ytmcli $version is installed. Start it with: ytm"
  if set_up_shell; then return; fi
  case :$PATH: in
    *:"$programs":*) ;;
    *)
      say ''
      say "Your shell does not look into $programs yet. Run this once:"
      path_hint
      ;;
  esac
}

# Everything is in functions, so half a download of this script does nothing.
main
