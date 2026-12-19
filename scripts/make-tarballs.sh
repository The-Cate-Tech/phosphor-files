#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# dist/phosphor-fi-<v>.tar.gz          plain source (git archive of the tag)
# dist/phosphor-fi-<v>-vendored.tar.gz source + every crate, builds offline
#                                      (cargo build --offline / rpmbuild -ta)
set -euo pipefail
cd "$(dirname "$0")/.."
v=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
mkdir -p dist
git archive --format=tar.gz --prefix=phosphor-fi-$v/ -o dist/phosphor-fi-$v.tar.gz HEAD
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
git archive --format=tar --prefix=phosphor-fi-$v/ HEAD | tar -x -C "$tmp"
( cd "$tmp/phosphor-fi-$v" && mkdir -p .cargo && cargo vendor --locked vendor 2>/dev/null > .cargo/config.toml )
# rpmbuild -ta finds build-aux/rpm/phosphor-fi.spec inside the tarball.
tar -C "$tmp" -czf dist/phosphor-fi-$v-vendored.tar.gz phosphor-fi-$v
ls -la dist/phosphor-fi-$v*.tar.gz
