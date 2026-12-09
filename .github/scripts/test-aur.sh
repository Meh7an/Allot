#!/usr/bin/env bash
# After aur-build.sh installed allot-bin, as a user under a throwaway home: what the package's
# message tells people to run, from /usr/bin. CI only, in an Arch container.
#   test-aur.sh <version>
set -euo pipefail

version=$1
failed=0
check() { echo "ok: $1"; }
problem() {
  echo "::error::$1"
  failed=1
}

work=$(mktemp -d)
home="$work/home"
mkdir -p "$home"
export HOME=$home XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share"
export ALLOT_CLAUDE=/nonexistent
export PATH=/usr/bin

if [ "$(command -v allot)" = /usr/bin/allot ]; then
  check 'allot on PATH is the package'
else
  problem "allot on PATH is $(command -v allot || echo nothing)"
fi
page=$(man -w allot 2>/dev/null || true)
if [ -n "$page" ]; then
  check "man finds $page"
elif [ -f /usr/share/man/man1/allot.1.gz ]; then
  problem 'man finds no allot page, though /usr/share/man/man1/allot.1.gz is there'
else
  problem 'man finds no allot page, and pacman did not write /usr/share/man/man1/allot.1.gz'
fi

if allot install --no-autostart >"$work/install.log" 2>&1; then
  check 'allot install ran from /usr/bin'
else
  problem "allot install failed: $(cat "$work/install.log")"
fi
installed=$("$home/.allot/bin/allot" --version 2>&1 || true)
if [ "$installed" = "allot $version" ]; then
  check "the installed allot is $version"
else
  problem "$home/.allot/bin/allot --version said: $installed"
fi

# doctor exits 1 when a check fails, which the throwaway home may cause; only the path check counts.
allot doctor --json >"$work/doctor.json" || true
if jq -e '.[] | select(.name == "path")
    | .outcome == "ok" and (.detail | contains("a copy of this install"))' \
    <"$work/doctor.json" >/dev/null; then
  check "allot doctor accepts the package's copy on PATH"
else
  problem "allot doctor's path check: $(cat "$work/doctor.json")"
fi

if allot uninstall >"$work/uninstall.log" 2>&1; then
  check 'allot uninstall ran from /usr/bin'
else
  problem "allot uninstall failed: $(cat "$work/uninstall.log")"
fi

rm -rf "$work"
exit "$failed"
