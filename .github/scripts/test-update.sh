#!/usr/bin/env bash
# Tests `allot update` end to end on Linux and macOS, in two steps, in a throwaway HOME. First
# an older real release is installed and runs allotd with a lease, this tree's build is served as
# a release on a loopback port, and the allot built from this tree updates the install to it; a
# wrong checksum comes first and must change nothing. Then the installed allotd, which has the
# update routes, is asked about a release one patch version higher (a second build of this tree)
# and starts the update itself: POST /update/check, POST /update/start, `allot update` running
# detached from allotd, the install, allotd's restart. Run from the workspace root after
# `cargo build --release --locked` and build-next-version.sh, which leaves the two builds in
# target/update/tree and target/update/next; OLD_VERSION names the release to start from.
#   test-update.sh

# The conditions `wait_for` runs are called by name, which shellcheck does not follow.
# shellcheck disable=SC2317,SC2329
set -euo pipefail

old=${OLD_VERSION:-0.6.0}
root=$(pwd)
tree=${TREE_DIR:-$root/target/update/tree}
next_tree=${NEXT_DIR:-$root/target/update/next}
work=$(mktemp -d)
home=$work/home
server_port=47933
daemon_port=47934
api=http://127.0.0.1:$daemon_port
failures=0
# The processes that hold the leases; the empty first entry keeps "${holders[@]}" bound on
# bash 3.2 (macOS) before the first lease, and `kill` ignores it.
holders=('')

cleanup() {
    local status=$?
    # What a failed run needs to be read from CI: the logs, before the install is purged.
    if ((status != 0 || failures)); then
        if [[ -f $work/server.log ]]; then
            echo '--- the release server log' >&2
            cat "$work/server.log" >&2
        fi
        if [[ -f $home/.allot/logs/update.log ]]; then
            echo '--- the update log allotd wrote' >&2
            cat "$home/.allot/logs/update.log" >&2
        fi
        if [[ -f $home/.allot/update-install.json ]]; then
            echo '--- the update record' >&2
            cat "$home/.allot/update-install.json" >&2
        fi
        # Why a lease ended is only here: each transition is logged with its reason.
        if [[ -f $home/.allot/logs/allotd.log ]]; then
            echo '--- the last lines of the allotd log' >&2
            tail -n 60 "$home/.allot/logs/allotd.log" >&2
        fi
    fi
    # The throwaway install's allotd, then what this script started.
    in_home "$home/.allot/bin/allot" uninstall --purge >/dev/null 2>&1 || true
    kill "${holders[@]}" "${server:-}" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

check() {
    printf 'ok: %s\n' "$1"
}

problem() {
    printf 'FAIL: %s\n' "$1" >&2
    failures=$((failures + 1))
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit 1
}

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

# Runs a command in the throwaway home. ALLOT_CLAUDE points nowhere, so nothing is registered
# with a real Claude Code. The user's systemd bus is out of reach, so allotd starts an update
# as a process of its own group, the way it does without a user manager (and as macOS does):
# the install has no autostart, so a transient unit would end with the allotd that `allot
# install` starts inside it.
in_home() {
    env -u XDG_RUNTIME_DIR -u DBUS_SESSION_BUS_ADDRESS \
        HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" \
        ALLOT_CLAUDE=/nonexistent ALLOT_UPDATE_BASE="http://127.0.0.1:$server_port/releases" \
        "$@"
}

health() {
    curl -fsS "$api/health"
}

authorization() {
    printf 'Authorization: Bearer %s' "$(cat "$home/.allot/token")"
}

# Runs the command until it succeeds, or fails after $1 seconds.
wait_for() {
    local end=$((SECONDS + $1))
    shift
    until "$@"; do
        ((SECONDS < end)) || return 1
        sleep 1
    done
}

# Packs the allot, allotd and allot-mcp of folder $1 as release $2, with its .sha256.
pack_release() {
    local name=allot-$2-$target download=$work/release/download/v$2
    mkdir -p "$download" "$work/stage/$name"
    cp "$1/allot" "$1/allotd" "$1/allot-mcp" "$work/stage/$name/"
    # COPYFILE_DISABLE: macOS tar would add a ._ file for every extended attribute.
    COPYFILE_DISABLE=1 tar -czf "$download/$name.tar.gz" -C "$work/stage" "$name"
    (cd "$download" && sha256 "$name.tar.gz" >"$name.tar.gz.sha256")
}

# Takes a lease held by a process that outlives the update, and leaves its id in $lease. The
# holder is the shell that ran the probe and then becomes `sleep`: the probe's second ancestry
# line is its pid and start time, the way the daemon identifies a session's process.
take_lease() {
    local report=$work/holder-$1.txt holder holder_pid holder_start body response
    sh -c '"$1" probe --out "$2"; exec sleep 3600' sh "$tree/allot" "$report" &
    holder=$!
    holders+=("$holder")
    for _ in $(seq 100); do
        [[ -s $report ]] && break
        sleep 0.1
    done
    read -r holder_pid holder_start < <(
        awk '/^-- ancestry/ { getline; getline; print $1, $3; exit }' "$report"
    ) || die "the probe report has no ancestry: $(cat "$report")"
    [[ $holder_pid == "$holder" ]] ||
        die "the probe found holder $holder_pid, not $holder: $(cat "$report")"
    # The lease reserves nothing, so no machine load can keep it queued: what this test checks is
    # that a lease outlives the restart, not what it asks for. With no headroom (see the config
    # below) the free cores are never below zero, so a request for zero always fits.
    profile='{"custom":{"cores":0,"ram_mb":0,"gpu_pct":0,"vram_mb":0,"est_secs":30}}'
    body=$(printf '{"holder":{"session":"%s","pid":%s,"pid_start_time":%s},"profile":%s,"kind":"normal","label":"%s","wait_timeout_secs":10}' \
        "$1" "$holder_pid" "$holder_start" "$profile" "$1")
    response=$(curl -fsS -X POST -H "$(authorization)" \
        -H 'Content-Type: application/json' -d "$body" "$api/leases")
    lease=$(jq -r .lease.id <<<"$response")
    [[ $(jq -r .lease.state <<<"$response") == active ]] ||
        die "the lease is not active (the allotd log below says why): $response"
}

lease_is_active() {
    local leases
    leases=$(in_home "$home/.allot/bin/allot" leases --json)
    jq -e --argjson id "$1" '.[] | select(.id == $id and .state == "active")' \
        <<<"$leases" >/dev/null
}

for dir in "$tree" "$next_tree"; do
    for exe in allot allotd allot-mcp; do
        [[ -x $dir/$exe ]] ||
            die "$dir/$exe is missing: run cargo build --release --locked and build-next-version.sh first"
    done
done
version=$("$tree/allot" --version | awk '{ print $2 }')
next=$("$next_tree/allot" --version | awk '{ print $2 }')
target=$(rustc -vV | sed -n 's/^host: //p')
name=allot-$version-$target
[[ $version != "$old" ]] || die "this tree is $version, the release to start from"
[[ $next != "$version" ]] || die "the next build is $next, the same as this tree"

echo "--- this tree as release $version, and the next build as $next, for $target"
pack_release "$tree" "$version"
download=$work/release/download/v$version
good_sum=$(cat "$download/$name.tar.gz.sha256")
python3 "$root/.github/scripts/serve-release.py" "$work/release" "$server_port" "v$version" \
    >"$work/server.log" 2>&1 &
server=$!
for _ in $(seq 50); do
    [[ $(curl -s -o /dev/null -w '%{http_code}' \
        "http://127.0.0.1:$server_port/releases/latest") == 302 ]] && break
    sleep 0.1
done

echo "--- release $old, installed with install.sh into a throwaway HOME"
mkdir -p "$home/.local/bin" "$home/.allot"
# A port of its own; a heartbeat timeout longer than this script, since nothing here sends
# heartbeats; and no headroom. allotd keeps 15% of the cores out of every grant, and a busy
# runner (right after the build, the 10 s load average still holds its tail) can use up the
# other 85% by itself, which leaves nothing for any lease, however small.
printf '[daemon]\nport = %s\n\n[leases]\nheartbeat_ttl_secs = 900\n\n[admission]\nheadroom_pct = 0\n' \
    "$daemon_port" >"$home/.allot/config.toml"
in_home sh "$root/install.sh" --version "$old" --no-claude --no-autostart
installed=$("$home/.allot/bin/allot" --version)
[[ $installed == "allot $old" ]] || die "expected allot $old, got $installed"
in_home "$home/.allot/bin/allot" daemon start
old_pid=$(health | jq -r .pid)
[[ $(health | jq -r .version) == "$old" ]] || die "allotd is not $old"
check "allotd $old runs, pid $old_pid"

echo '--- a lease, held by a process that outlives the update'
take_lease e2e-update
check "lease $lease is active"

echo '--- a wrong checksum changes nothing'
printf '%064d  %s\n' 0 "$name.tar.gz" >"$download/$name.tar.gz.sha256"
if output=$(in_home "$tree/allot" update 2>&1); then
    problem "an update with a wrong checksum succeeded: $output"
elif [[ $output != *'does not match its checksum'* ]]; then
    problem "a wrong checksum failed for another reason: $output"
else
    check 'a wrong checksum is refused'
fi
if [[ $("$home/.allot/bin/allot" --version) == "allot $old" ]] &&
    [[ $(health | jq -r .pid) == "$old_pid" ]]; then
    check "allot and allotd are still $old"
else
    problem 'the failed update changed the install'
fi
[[ $(jq -r .state "$home/.allot/update-install.json") == failed ]] ||
    problem 'the failed update left no failed record'
printf '%s\n' "$good_sum" >"$download/$name.tar.gz.sha256"

echo "--- allot update to $version"
output=$(in_home "$tree/allot" update 2>&1) || {
    printf '%s\n' "$output" >&2
    die 'allot update failed'
}
printf '%s\n' "$output"
installed=$("$home/.allot/bin/allot" --version)
if [[ $installed == "allot $version" ]]; then
    check "the install is $installed"
else
    problem "expected allot $version, got $installed"
fi
new_health=$(health)
new_pid=$(jq -r .pid <<<"$new_health")
if [[ $(jq -r .version <<<"$new_health") == "$version" && $new_pid != "$old_pid" ]]; then
    check "allotd restarted: $version, pid $new_pid after pid $old_pid"
else
    problem "allotd did not restart on $version: $new_health"
fi
if lease_is_active "$lease"; then
    check "lease $lease is still active after the restart"
else
    problem "lease $lease was not restored"
fi
[[ $(jq -r .state "$home/.allot/update-install.json") == succeeded ]] ||
    problem 'the update left no succeeded record'
[[ $output == *'restarted allotd on the new build'* ]] ||
    problem 'the update did not say it restarted allotd'
if [[ -e $home/.allot/updates/$version ]]; then
    problem "the download folder was left behind"
fi

echo "--- allotd updates $version to $next through its own routes"
# The allotd now running is this tree's, so it has the routes; it inherited ALLOT_UPDATE_BASE.
pack_release "$next_tree" "$next"
printf 'v%s\n' "$next" >"$work/release/latest.tag"
take_lease e2e-update-routes
check "lease $lease is active"
routes_lease=$lease
before_pid=$(health | jq -r .pid)

offers_next() {
    [[ $(curl -fsS -H "$(authorization)" "$api/ui/state" 2>/dev/null |
        jq -r '[.update.state, .update.latest] | join(" ")') == "available $next" ]]
}
update_is() {
    [[ $(curl -fsS -H "$(authorization)" "$api/ui/state" 2>/dev/null |
        jq -r '[.update.state, .update.installed, .update.latest] | join(" ")') == "$1" ]]
}
run_finished() {
    case $(jq -r --arg version "$next" \
        'select((.version | ltrimstr("v")) == $version) | .state' \
        "$home/.allot/update-install.json" 2>/dev/null) in
        succeeded | failed) return 0 ;;
        *) return 1 ;;
    esac
}
daemon_is_next() {
    [[ $(health 2>/dev/null | jq -r .version) == "$next" ]]
}

code=$(curl -sS -X POST -H "$(authorization)" -o "$work/answer.json" -w '%{http_code}' \
    "$api/update/check")
[[ $code == 202 ]] || die "POST /update/check answered $code: $(cat "$work/answer.json")"
wait_for 60 offers_next ||
    die "allotd does not offer $next: $(curl -fsS -H "$(authorization)" "$api/ui/state" | jq -c .update)"
check "allotd offers $next after POST /update/check"

code=$(curl -sS -X POST -H "$(authorization)" -o "$work/answer.json" -w '%{http_code}' \
    "$api/update/start")
if [[ $code == 202 && $(jq -r .state "$work/answer.json") == installing ]]; then
    check 'POST /update/start answered 202 installing'
else
    die "POST /update/start answered $code: $(cat "$work/answer.json")"
fi
wait_for 900 run_finished || die 'the update the route started did not finish within 900 s'
[[ $(jq -r .state "$home/.allot/update-install.json") == succeeded ]] ||
    problem "the update the route started failed: $(cat "$home/.allot/update-install.json")"
wait_for 120 daemon_is_next || problem "allotd is not $next: $(health || true)"

installed=$("$home/.allot/bin/allot" --version)
if [[ $installed == "allot $next" ]]; then
    check "the install is $installed"
else
    problem "expected allot $next, got $installed"
fi
after_pid=$(health | jq -r .pid)
if [[ $after_pid != "$before_pid" ]]; then
    check "allotd restarted: $next, pid $after_pid after pid $before_pid"
else
    problem "allotd kept pid $before_pid"
fi
if lease_is_active "$routes_lease"; then
    check "lease $routes_lease is still active after the restart"
else
    problem "lease $routes_lease was not restored"
fi
if wait_for 30 update_is "up_to_date $next $next"; then
    check "allotd $next reports up_to_date"
else
    problem "allotd $next does not report up_to_date: $(curl -fsS -H "$(authorization)" "$api/ui/state" | jq -c .update)"
fi
[[ -s $home/.allot/update-install.json ]] || problem 'the run left no update-install.json'
if [[ -s $home/.allot/logs/update.log ]] &&
    grep -q 'restarted allotd on the new build' "$home/.allot/logs/update.log"; then
    check 'logs/update.log holds the run'
else
    problem "logs/update.log is missing or does not hold the run: $(cat "$home/.allot/logs/update.log" 2>&1)"
fi
if [[ -e $home/.allot/updates/$next ]]; then
    problem "the download folder of $next was left behind"
fi

if ((failures)); then
    echo "$failures check(s) failed" >&2
    exit 1
fi
echo 'all checks passed'
