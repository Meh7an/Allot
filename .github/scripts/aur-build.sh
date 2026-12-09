#!/usr/bin/env bash
# In an Arch container, as root: writes the package's .SRCINFO, builds it with makepkg (which
# downloads the release tarball and checks its sha256), runs namcap on the recipe and the package,
# installs it with pacman and runs each binary. The distribute job and CI both run it.
#   aur-build.sh <package dir> <version>
set -euo pipefail

dir=$(cd "$1" && pwd)
version=$2
user=builder

if [ "$(id -u)" != 0 ]; then
  echo "::error::aur-build.sh runs as root in an Arch container" >&2
  exit 1
fi
# makepkg refuses root, so it builds as a user of its own, in a folder of its own.
id "$user" >/dev/null 2>&1 || useradd --create-home "$user"
build=$(mktemp -d)
trap 'rm -rf "$build"' EXIT
cp "$dir/PKGBUILD" "$dir/allot-bin.install" "$build/"
chown -R "$user:" "$build"
as_user() {
  (cd "$build" && runuser -u "$user" -- "$@")
}

as_user makepkg --printsrcinfo >"$dir/.SRCINFO"
as_user makepkg --cleanbuild --force --noconfirm

# namcap prints its findings and exits 0; an error (E:) is what stops the job.
package=$(find "$build" -maxdepth 1 -name 'allot-bin-*.pkg.tar.zst' -print -quit)
if [ -z "$package" ]; then
  echo "::error::makepkg wrote no package" >&2
  exit 1
fi
findings=$( (namcap "$build/PKGBUILD"; namcap "$package") 2>&1)
printf '%s\n' "$findings"
if grep -q ' E: ' <<<"$findings"; then
  echo "::error::namcap reported an error" >&2
  exit 1
fi

pacman -Qlp "$package"
pacman -U --noconfirm "$package"
for binary in allot allotd allot-mcp; do
  said=$("/usr/bin/$binary" --version 2>&1 || true)
  if [ "$said" != "$binary $version" ]; then
    echo "::error::/usr/bin/$binary --version said: $said" >&2
    exit 1
  fi
done
echo "allot-bin builds, passes namcap and runs $version"
