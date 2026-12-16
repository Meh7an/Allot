#!/usr/bin/env bash
# Builds this tree a second time, one patch version higher, for the update job. allotd only
# offers a release newer than itself and `allot update` only installs one, so a test that
# starts the update through allotd's routes needs two builds of this tree at different versions.
# Run from the workspace root after `cargo build --release --locked`. It copies that build to
# target/update/tree, raises the version in the checkout's manifests (bump-version.py; CI's
# throwaway checkout only, never committed), builds again and copies the result to
# target/update/next. Only this tree's own crates compile twice; every dependency is reused.
# No update installs a pre-release, so a tree at 0.5.0-beta.1 is first built again as 0.5.0.
#   build-next-version.sh
set -euo pipefail

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*)
        ext=.exe
        python=python
        ;;
    *)
        ext=
        python=python3
        ;;
esac

root=$(pwd)
out=$root/target/update
exes=(allot allotd allot-mcp)

for exe in "${exes[@]}"; do
    [[ -f $root/target/release/$exe$ext ]] ||
        { echo "error: target/release/$exe$ext is missing: run cargo build --release --locked first" >&2; exit 1; }
done
version=$("$root/target/release/allot$ext" --version | awk '{ print $2 }')
if [[ $version == *-* ]]; then
    echo "--- building the release that $version leads to"
    "$python" "$root/.github/scripts/bump-version.py" --release
    cargo build --release --offline
fi
rm -rf "$out"
mkdir -p "$out/tree" "$out/next"
for exe in "${exes[@]}"; do
    cp "$root/target/release/$exe$ext" "$out/tree/"
done
version=$("$out/tree/allot$ext" --version | awk '{ print $2 }')

next=$("$python" "$root/.github/scripts/bump-version.py")
echo "--- building $next on top of $version"
# --offline: the first build fetched every crate, and nothing here may move a locked one.
cargo build --release --offline
for exe in "${exes[@]}"; do
    cp "$root/target/release/$exe$ext" "$out/next/"
done

built=$("$out/next/allot$ext" --version | awk '{ print $2 }')
[[ $built == "$next" ]] || { echo "error: the second build reports $built, not $next" >&2; exit 1; }
[[ $built != "$version" ]] || { echo "error: both builds report $version" >&2; exit 1; }
echo "tree $version in $out/tree, next $next in $out/next"
