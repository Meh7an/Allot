#!/usr/bin/env python3
"""Raises the workspace's patch version in the checkout and prints the new one.

    bump-version.py            0.5.0 becomes 0.5.1
    bump-version.py --release  0.5.0-beta.1 becomes 0.5.0

For the update job's second build, which needs this tree at a version newer than itself so
allotd has something to update to. `--release` is for a tree at a pre-release, which no update
installs: the job then tests the release it leads to. It edits `Cargo.toml`'s
`[workspace.package]` version and the version requirement of every `allot-*` path dependency in
the member manifests. The edit is for CI's throwaway checkout and is never committed; it stops
with an error when a manifest keeps the old version, since cargo would then refuse to build.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKSPACE_VERSION = re.compile(
    r'(?ms)^(\[workspace\.package\]\s.*?^version = ")(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?(")'
)


def main():
    if sys.argv[1:] not in ([], ["--release"]):
        sys.exit("usage: bump-version.py [--release]")
    release = bool(sys.argv[1:])
    root_manifest = ROOT / "Cargo.toml"
    text = root_manifest.read_text(encoding="utf-8")
    found = WORKSPACE_VERSION.search(text)
    if not found:
        sys.exit("Cargo.toml has no [workspace.package] version of the form X.Y.Z or X.Y.Z-pre")
    major, minor, patch = (int(part) for part in found.group(2, 3, 4))
    old = f"{major}.{minor}.{patch}{found.group(5) or ''}"
    new = f"{major}.{minor}.{patch if release else patch + 1}"
    if new == old:
        sys.exit(f"{old} is already a release")
    root_manifest.write_text(
        WORKSPACE_VERSION.sub(rf"\g<1>{new}\g<6>", text, count=1), encoding="utf-8"
    )

    requirement = re.compile(
        rf'(allot-[\w-]+\s*=\s*\{{\s*version\s*=\s*"){re.escape(old)}(")'
    )
    for manifest in sorted(ROOT.glob("*/Cargo.toml")):
        text = manifest.read_text(encoding="utf-8")
        manifest.write_text(requirement.sub(rf"\g<1>{new}\g<2>", text), encoding="utf-8")

    # Every manifest, the root's included, must be clear of the old version on an allot line.
    leftover = re.compile(rf'(?m)^.*allot-[\w-]+.*"{re.escape(old)}".*$')
    for manifest in [root_manifest, *sorted(ROOT.glob("*/Cargo.toml"))]:
        line = leftover.search(manifest.read_text(encoding="utf-8"))
        if line:
            sys.exit(f"{manifest}: still names {old}: {line.group(0).strip()}")
    print(new)


if __name__ == "__main__":
    main()
