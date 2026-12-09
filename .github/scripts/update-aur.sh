#!/usr/bin/env bash
# Writes packaging/aur into a clone of the AUR's allot-bin for one version. An AUR copy already
# on a newer version is left alone, so re-running an old tag never takes users backward; a change
# to the recipe at the same version gets the next pkgrel, so helpers see it as an upgrade.
#   update-aur.sh <aur dir> <version> <x86_64 sha256> <aarch64 sha256>
# The .SRCINFO is aur-build.sh's job, since only makepkg writes it.
set -euo pipefail

aur=$1
version=$2
x86_64_sha=$3
aarch64_sha=$4

template=$(cd "$(dirname "$0")/../../packaging/aur" && pwd)
pkgbuild=$aur/PKGBUILD

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "::error::$version is not a version like 1.2.3" >&2
  exit 1
fi
for sha in "$x86_64_sha" "$aarch64_sha"; do
  if [[ ! "$sha" =~ ^[0-9a-f]{64}$ ]]; then
    echo "::error::$sha is not a SHA-256" >&2
    exit 1
  fi
done

# A layout this script does not expect has to stop the job, not push a half-written recipe.
expect_one() {
  local file=$1 pattern=$2
  if [ "$(grep -cE "$pattern" "$file")" != 1 ]; then
    echo "::error::$file does not have exactly one line matching $pattern" >&2
    exit 1
  fi
}

current=
pkgrel=1
if [ -f "$pkgbuild" ]; then
  expect_one "$pkgbuild" '^pkgver=[0-9.]+$'
  expect_one "$pkgbuild" '^pkgrel=[0-9]+$'
  current=$(sed -nE 's/^pkgver=([0-9.]+)$/\1/p' "$pkgbuild")
  newest=$(printf '%s\n%s\n' "$current" "$version" | sort -V | tail -n 1)
  if [ "$newest" != "$version" ]; then
    echo "::notice::The AUR has allot-bin $current, newer than $version, so it stays there"
    exit 0
  fi
  if [ "$current" = "$version" ]; then
    pkgrel=$(sed -nE 's/^pkgrel=([0-9]+)$/\1/p' "$pkgbuild")
  fi
fi

staged=$(mktemp -d)
trap 'rm -rf "$staged"' EXIT
written=$staged/PKGBUILD
cp "$template/PKGBUILD" "$template/allot-bin.install" "$template/LICENSE" "$staged/"
expect_one "$written" '^pkgver=[0-9.]+$'
expect_one "$written" '^pkgrel=[0-9]+$'
expect_one "$written" "^sha256sums_x86_64=\('[0-9a-f]{64}'\)$"
expect_one "$written" "^sha256sums_aarch64=\('[0-9a-f]{64}'\)$"
sed -i -E \
  -e "s/^pkgver=.*/pkgver=$version/" \
  -e "s/^pkgrel=.*/pkgrel=$pkgrel/" \
  -e "s/^sha256sums_x86_64=.*/sha256sums_x86_64=('$x86_64_sha')/" \
  -e "s/^sha256sums_aarch64=.*/sha256sums_aarch64=('$aarch64_sha')/" \
  "$written"

if [ "$current" = "$version" ]; then
  for file in PKGBUILD allot-bin.install LICENSE; do
    if ! cmp -s "$staged/$file" "$aur/$file"; then
      pkgrel=$((pkgrel + 1))
      sed -i -E "s/^pkgrel=.*/pkgrel=$pkgrel/" "$written"
      break
    fi
  done
fi

cp "$staged/PKGBUILD" "$staged/allot-bin.install" "$staged/LICENSE" "$aur/"
echo "allot-bin $version-$pkgrel"
