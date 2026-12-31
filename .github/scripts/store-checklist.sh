#!/usr/bin/env bash
# Prints the checklist issue for the stores that cannot be updated by CI. When a store gets
# listed, drop the last argument of its `store` line and its entry becomes real steps.
#   store-checklist.sh <tag> <version>
set -euo pipefail

tag=$1
version=$2
here=$(dirname "$0")
downloads=https://github.com/$GITHUB_REPOSITORY/releases/download/$tag

# store <name> <asset> <upload page> [the milestone that will list it]
# Leaves the asset's checksum in $sha for lines printed after its entry.
store() {
  local name=$1 asset=$2 page=$3 listing=${4:-}
  sha=$(bash "$here/asset-sha256.sh" "$tag" "$asset")
  printf '## %s\n\n' "$name"
  if [ -n "$listing" ]; then
    printf 'Not listed yet (%s), so nothing to do for this release.\n\n' "$listing"
  else
    printf -- '- [ ] Upload the file below\n- [ ] It is live on the store\n\n'
  fi
  printf -- '- File: [%s](%s/%s)\n' "$asset" "$downloads" "$asset"
  printf -- '- SHA-256: `%s`\n' "$sha"
  printf -- '- Upload page: %s\n\n' "$page"
}

printf 'What %s still needs by hand. Close this once it is done.\n\n' "$tag"
gnome_zip=allot-$version-gnome-extension.zip
store "GNOME Extensions" "$gnome_zip" https://extensions.gnome.org/upload/
printf 'Upload it on the upload page while signed in, or from a shell with `gnome-extensions` 50 or\n'
printf "later, which asks for the account's username and password and prints nothing when it worked.\n\n"
printf '```sh\ncurl -fLO %s/%s && echo "%s  %s" | sha256sum -c && gnome-extensions upload --accept-tos %s\n```\n\n' \
  "$downloads" "$gnome_zip" "$sha" "$gnome_zip" "$gnome_zip"
kde_plasmoid=allot-$version-kde-widget.plasmoid
store "KDE Store" "$kde_plasmoid" https://www.opendesktop.org/p/2385960/
printf 'The store has no upload API. Download the file and check it:\n\n'
printf '```sh\ncurl -fLO %s/%s && echo "%s  %s" | sha256sum -c\n```\n\n' \
  "$downloads" "$kde_plasmoid" "$sha" "$kde_plasmoid"
printf "Then, signed in, edit the Allot listing: under Files add it with version %s and delete the\n" "$version"
printf "older file, set the listing's Version to %s, and save. Get New Widgets offers the update to\n" "$version"
printf 'everyone who installed it from the store once the version changes.\n'
