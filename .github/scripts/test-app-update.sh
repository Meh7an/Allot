#!/usr/bin/env bash
# Tests that Allot.app updates itself from an ad hoc release to the signed packages of this run,
# and that the signed app then refuses an ad hoc update. It uses the real /Applications, home
# and login session, so it runs only on a throwaway CI runner.
#   test-app-update.sh <folder of the signed packages>
# OLD_VERSION names the ad hoc release to start from, APPLE_TEAM_ID the team that signed.

# The conditions `wait_for` runs are called by name, which shellcheck does not follow.
# shellcheck disable=SC2317,SC2329
set -euo pipefail

[[ ${GITHUB_ACTIONS:-} == true ]] || {
    echo 'error: this replaces /Applications/Allot.app and ~/.allot; it is for CI runners' >&2
    exit 1
}

packages=$(cd "$1" && pwd)
old=${OLD_VERSION:?names the ad hoc release to start from}
team=${APPLE_TEAM_ID:?names the team that signed the packages}
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
port=47935
app=/Applications/Allot.app
allot=$HOME/.allot/bin/allot
export ALLOT_UPDATE_BASE=http://127.0.0.1:$port/releases

die() {
    echo "::error::$1" >&2
    exit 1
}

finish() {
    local status=$?
    if ((status != 0)); then
        echo '--- the release server' >&2
        cat "$work/server.log" >&2 || true
        echo '--- the app' >&2
        log show --last 15m --info --style compact \
            --predicate 'subsystem == "tech.mehran.allot"' >&2 || true
        cat "$HOME/.allot/logs/app-update.log" >&2 || true
    fi
    launchctl unsetenv ALLOT_UPDATE_BASE || true
    kill "${server:-}" 2>/dev/null || true
}
trap finish EXIT

# Runs the command until it succeeds, or fails after $1 seconds.
wait_for() {
    local end=$((SECONDS + $1))
    shift
    until "$@"; do
        ((SECONDS < end)) || return 1
        sleep 1
    done
}

app_version() {
    /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$1/Contents/Info.plist"
}

service_is() {
    [[ $("$allot" --version 2>/dev/null) == "allot $1" ]]
}

app_runs() {
    pgrep -f "^$app/Contents/MacOS/Allot" >/dev/null
}

is_signed() {
    codesign --verify --strict -R="anchor apple generic and certificate leaf[subject.OU] = \"$team\"" \
        "$1"
}

# Puts the zip $1 on the server as release $2.
serve() {
    local folder=$work/releases/download/v$2 file=allot-$2-macos-app.zip
    mkdir -p "$folder"
    cp "$1" "$folder/$file"
    (cd "$folder" && shasum -a 256 "$file" >"$file.sha256")
    echo "v$2" >"$work/releases/latest.tag"
}

zips=("$packages"/allot-*-macos-app.zip)
[[ ${#zips[@]} == 1 && -f ${zips[0]} ]] || die "$packages does not hold one app zip"
new=$(basename "${zips[0]}" -macos-app.zip)
new=${new#allot-}
[[ $new != "$old" ]] || die "these packages are $new, the release to start from"

echo "--- Allot.app $old, signed ad hoc"
[[ ! -e $app && ! -e $HOME/.allot ]] || die 'this machine already has Allot'
zip=allot-$old-macos-app.zip
for file in "$zip" "$zip.sha256"; do
    curl -fsSL --retry 3 -o "$work/$file" \
        "https://github.com/meh7an/allot/releases/download/v$old/$file"
done
(cd "$work" && shasum -a 256 -c "$zip.sha256")
ditto -x -k "$work/$zip" /Applications
[[ $(codesign -dv "$app" 2>&1) == *Signature=adhoc* ]] || die "release $old is not signed ad hoc"

serve "${zips[0]}" "$new"
python3 "$root/.github/scripts/serve-release.py" "$work/releases" "$port" "v$new" \
    >"$work/server.log" 2>&1 &
server=$!
wait_for 10 curl -fs -o /dev/null "$ALLOT_UPDATE_BASE" || die 'the release server did not start'

# An app that `open` starts gets the login session's environment, not this shell's.
launchctl setenv ALLOT_UPDATE_BASE "$ALLOT_UPDATE_BASE"
open "$app"
wait_for 120 service_is "$old" || die "Allot.app $old did not install its service"
echo "ok: Allot.app $old runs and installed its service"

echo "--- allot update to the signed $new"
"$allot" update --version "$new"
[[ $(app_version "$app") == "$new" ]] || die "the app is $(app_version "$app"), not $new"
is_signed "$app" || die 'the updated app is not the signed one'
xcrun stapler validate "$app"
for file in allot allotd allot-mcp; do
    is_signed "$HOME/.allot/bin/$file" || die "the installed $file is not the signed one"
done
wait_for 60 app_runs || die 'the new app did not open'
echo "ok: Allot.app and its service are the signed $new, and the app runs"

echo '--- the signed app refuses an ad hoc update'
fake=99.0.0
ditto "$app" "$work/fake/Allot.app"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $fake" \
    "$work/fake/Allot.app/Contents/Info.plist"
codesign --force --sign - "$work/fake/Allot.app"
ditto -c -k --keepParent "$work/fake/Allot.app" "$work/fake.zip"
serve "$work/fake.zip" "$fake"
# It waits for the app to bring the service to that version, which never happens.
if "$allot" update --version "$fake"; then
    die "allot update to the ad hoc $fake succeeded"
fi
log show --last 10m --info --style compact --predicate 'subsystem == "tech.mehran.allot"' \
    >"$work/app.log"
grep -q "app update to $fake: .*not signed by the developer" "$work/app.log" ||
    die "the app did not refuse $fake for its signature"
[[ $(app_version "$app") == "$new" ]] || die "the app became $(app_version "$app")"
service_is "$new" || die 'the service changed'
echo "ok: Allot.app is still the signed $new"
