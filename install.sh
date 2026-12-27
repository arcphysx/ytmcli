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
# ytmcli updates itself inside the same folders. To remove it, delete them.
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

# The browser needs libraries that every desktop has, but a small system may not.
check_libraries() {
  has ldd || return 0
  missing=$(ldd "$1/engine/libcef.so" 2>/dev/null | awk '/not found/ { print "  " $1 }' | sort -u)
  [ -n "$missing" ] || return 0
  say ''
  say "These libraries are missing on this system, and ytmcli does not start without them:"
  say "$missing"
  if has apt-get; then
    say "This usually installs all of them:"
    say "  sudo apt install libnss3 libatk-bridge2.0-0 libcups2 libgbm1 libasound2 libxkbcommon0 libxcomposite1 libxdamage1 libxrandr2 libpango-1.0-0 libcairo2"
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
  say "not start without it. One file, /etc/apparmor.d/ytmcli, allows it for ytmcli"
  say "alone, also after updates. Creating it needs your administrator password."
  answer=n
  if [ -r /dev/tty ] && [ -w /dev/tty ] && has sudo; then
    printf 'Create it now? [Y/n] ' >/dev/tty
    read -r answer </dev/tty || answer=n
  fi
  case $answer in
    '' | [Yy]*)
      printf '%s\n' "$profile" | sudo tee /etc/apparmor.d/ytmcli >/dev/null &&
        sudo apparmor_parser -r /etc/apparmor.d/ytmcli && return
      ;;
  esac
  say ''
  say "To do it yourself, put this into /etc/apparmor.d/ytmcli:"
  say ''
  say "$profile"
  say ''
  say "Then run: sudo apparmor_parser -r /etc/apparmor.d/ytmcli"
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
  archive=ytmcli-$platform.tar.gz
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
    expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1 }' "$work/sums")
    [ -n "$expected" ] || fail "version $version is not available for $platform."
    download "download/v$version/$archive" "$work/$archive" progress || fail "the download failed."
    [ "$(hash_of "$work/$archive")" = "$expected" ] || fail "the download is damaged. Please try again."
    say "Unpacking..."
    tar -xzf "$work/$archive" -C "$work"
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
