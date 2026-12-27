# shellcheck shell=bash
# Shared by the hooks in this folder.
#
# The private terms are worked out on each contributor's own machine and are
# never stored in the repository, because a committed list would itself leak them.

fail() {
  printf 'commit blocked: %s\n' "$1" >&2
  exit 1
}

raw_private_terms() {
  id -un
  hostname
  hostname | cut -d. -f1
  git config --global user.name
  git config --global user.email
  git config --global user.email | cut -d@ -f1
  if [ "$(uname)" = Darwin ]; then
    id -F
    scutil --get ComputerName
    scutil --get LocalHostName
  elif command -v getent >/dev/null; then
    getent passwd "$(id -un)" | cut -d: -f5 | cut -d, -f1
  fi
  # Optional extra terms, one per line. This file lives inside .git, so it can't
  # be committed.
  cat "$(git rev-parse --git-common-dir)/private-terms"
}

# Prints full terms plus each word of a multi-word name, without generic words.
private_terms() {
  raw_private_terms 2>/dev/null | awk '
    { sub(/\r$/, ""); print; n = split($0, w, /[ \t]+/); if (n > 1) for (i = 1; i <= n; i++) print w[i] }
  ' | awk '
    length($0) >= 4 && !seen[tolower($0)]++ &&
    tolower($0) !~ /^(root|user|admin|runner|ubuntu|debian|fedora|local|localhost|macbook|macmini|imac|mini|studio|home|desktop|laptop)$/
  '
}

# Reads text on stdin and prints the matching lines. Short terms must match a
# whole word, so that "mark" does not block "bookmark".
find_private_terms() {
  text=$(cat)
  private_terms | while IFS= read -r term; do
    if [ "${#term}" -ge 6 ]; then
      printf '%s\n' "$text" | grep -aiF -e "$term"
    else
      printf '%s\n' "$text" | grep -aiwF -e "$term"
    fi
  done | sort -u
}

require_betterleaks() {
  command -v betterleaks >/dev/null ||
    fail "betterleaks is not installed. See https://github.com/betterleaks/betterleaks#installation"
}
