#!/usr/bin/env bash
# Installs ytmcli, updates it and removes it, the way a user does. Works on macOS, Linux
# and Windows (there in Git's bash).
#
# It makes two small releases for that, and a key to sign them, which nobody else trusts.
# So it changes files of the repository, and it is meant for GitHub's computers.
set -euo pipefail
cd "$(dirname "$0")/.."
# ytmcli answers in the language of the computer, and this looks for English words.
export LC_ALL=C

fail() {
  printf 'try-install: %s\n' "$*" >&2
  exit 1
}
[ "${CI:-}" = true ] || fail "this changes the repository and your PATH. Only use it in a copy, with CI=true."

# A short name, because the path of the engine's socket can't be long.
work=$(mktemp -d /tmp/ytm.XXXXXX)
site=$work/site
home=$work/home
mkdir -p "$home" "$site/latest/download"

# Runs a program as a new user, who has nothing yet.
case $(uname -s) in
  MINGW* | MSYS*)
    python=python
    versions=$home/AppData/Local/Programs/ytmcli
    data=$home/AppData/Local/ytmcli
    program=$versions/current/ytm.exe
    mkdir -p "$home/AppData/Local/Temp"
    local_data=$(cygpath -w "$home/AppData/Local")
    as_user() {
      env USERPROFILE="$(cygpath -w "$home")" LOCALAPPDATA="$local_data" TEMP="$local_data\\Temp" \
        TMP="$local_data\\Temp" "$@"
    }
    install() { as_user powershell.exe -NoProfile -ExecutionPolicy Bypass -File install.ps1; }
    # The way of the README. This also tries the newer PowerShell.
    install_again() { as_user pwsh.exe -NoProfile -Command 'Get-Content -Raw install.ps1 | Invoke-Expression; ytm -V'; }
    user_path() { powershell.exe -NoProfile -Command '[Environment]::GetEnvironmentVariable("Path", "User")'; }
    ;;
  *)
    python=python3
    versions=$home/.local/lib/ytmcli
    data=$home/data
    program=$home/.local/bin/ytm
    # With a folder of its own, ytm also leaves the keychain of macOS alone.
    as_user() { env -u XDG_CONFIG_HOME HOME="$home" YTMCLI_HOME="$data" SHELL=/bin/sh "$@"; }
    install() { as_user sh install.sh; }
    install_again() { as_user sh <install.sh; }
    ;;
esac
ytm() { as_user "$program" "$@"; }

server=
stop() {
  # After a failure, the engine may still run.
  [ ! -e "$program" ] || ytm quit >/dev/null 2>&1 || true
  if [ -n "$server" ]; then
    kill "$server"
    wait "$server" 2>/dev/null || true
  fi
  rm -rf "$work" || true
}
trap stop EXIT

# expect <text> <command>: the command has to work and to print this.
expect() {
  local wanted=$1 answer
  shift
  answer=$("$@" 2>&1) || fail "\"$*\" failed: $answer"
  printf '%s: %s\n' "$*" "$answer"
  case $answer in *"$wanted"*) ;; *) fail "it should have said: $wanted" ;; esac
}
# Whatever YouTube answers, a search starts the engine, and only says so if there was none.
start_engine() {
  local answers
  answers=$(ytm search music 2>&1 || true)
  case $answers in *Starting*) ;; *) fail "the engine should have been gone: $answers" ;; esac
  answers=$(ytm search music 2>&1 || true)
  case $answers in *Starting* | *stopped*) fail "the engine does not run: $answers" ;; esac
}
gone() {
  for _ in $(seq 50); do
    [ -e "$1" ] || return 0
    sleep 0.2
  done
  fail "$1 is still there"
}

# Packs the version that is in Cargo.toml now, and prints its number.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
release() {
  local version folder
  version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)
  folder=$site/download/v$version
  mkdir -p "$folder"
  {
    cargo xtask package
    mv "${CARGO_TARGET_DIR:-target}"/ytmcli-*.tar.* "$folder"
    (cd "$folder" && if command -v sha256sum; then sha256sum -- *.tar.* >SHA256SUMS; else shasum -a 256 -- *.tar.* >SHA256SUMS; fi)
    cargo xtask sign "$folder"
  } >&2
  printf '%s\n' "$version"
}

export YTMCLI_SIGNING_KEY=$work/key
grep '^#' crates/ytmcli/release-key.pub >"$work/no-key"
cp "$work/no-key" crates/ytmcli/release-key.pub
cargo xtask key >/dev/null
first=$(release)
awk '{ print } /^## Unreleased/ { print "\n- A test" }' CHANGELOG.md >"$work/changelog"
cp "$work/changelog" CHANGELOG.md
cargo xtask version patch >/dev/null
second=$(release)

port=$((20000 + RANDOM % 20000))
"$python" -m http.server --bind 127.0.0.1 --directory "$site" "$port" >"$work/server.log" 2>&1 &
server=$!
export YTMCLI_RELEASES=http://127.0.0.1:$port
curl -fsS --retry 20 --retry-delay 1 --retry-connrefused -o /dev/null "$YTMCLI_RELEASES/"

echo "$first" >"$site/latest/download/VERSION"
expect "ytmcli $first is installed" install
expect "ytmcli $first is already here" install_again
expect "ytmcli $first" ytm -V
# It has to stay while there is a new version.
start_engine

echo "$second" >"$site/latest/download/VERSION"
expect "ytmcli $second is installed" ytm update
expect "ytmcli $second" ytm -V
expect "newest version, $second" ytm update
[ -d "$versions/$first" ] || fail "the running engine has lost its files"
# The next engines are new, and the second one finds nobody who still uses the old files.
for _ in 1 2; do
  ytm quit
  start_engine
done
gone "$versions/$first"

expect "ytmcli is gone" ytm uninstall --yes
gone "$versions"
gone "$data"
if [ -n "${local_data:-}" ]; then
  case $(user_path) in *ytmcli*) fail "PATH still has ytmcli" ;; esac
  # The program has moved there, because it can't delete itself.
  for file in "$home"/AppData/Local/Temp/.ytm*; do gone "$file"; done
else
  [ ! -L "$program" ] || fail "the command is still there"
fi

# Nothing that is damaged gets installed.
for file in "$site/download/v$second"/ytmcli-*.tar.gz; do echo x >>"$file"; done
if answer=$(install 2>&1); then fail "it installed a damaged file: $answer"; fi
case $answer in *damaged*) ;; *) fail "it should have said that the file is damaged: $answer" ;; esac
[ ! -e "$versions/current" ] || fail "a damaged version is in use"

echo "Installing, updating and removing works."
