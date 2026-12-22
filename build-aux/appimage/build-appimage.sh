#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build Phosphor-Files-<version>-x86_64.AppImage.
#
# Inside: the phosphor-fi binary, icon, desktop file, licenses. Nothing else:
# GTK 4 and libadwaita come from the host (every supported distro has them),
# the same way Phosphor Film's AppImage works.
#
# Run from the repo root on the oldest distro you support (we build on
# Ubuntu 24.04 / glibc 2.39, so it runs on Rocky 10, Fedora 42+, Debian 13,
# Arch). Needs: cargo, curl.
set -euo pipefail
cd "$(dirname "$0")/../.."
ver=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
id=io.github.the_cate_tech.PhosphorFi
work=build-aux/appimage/work
app=$work/AppDir
out="dist/Phosphor-Files-$ver-x86_64.AppImage"
rm -rf "$app" && mkdir -p "$app/usr/bin" dist

cargo build --release --locked
install -m755 target/release/phosphor-fi "$app/usr/bin/"
install -Dm644 data/$id.desktop "$app/usr/share/applications/$id.desktop"
install -Dm644 data/$id.metainfo.xml "$app/usr/share/metainfo/$id.appdata.xml"
for z in 16 32 48 64 128 256 512; do
  install -Dm644 data/icons/hicolor/${z}x${z}/apps/$id.png "$app/usr/share/icons/hicolor/${z}x${z}/apps/$id.png"
done
install -Dm644 data/icons/hicolor/scalable/apps/$id.svg "$app/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -Dm644 LICENSE THIRD-PARTY.md TRADEMARKS.md -t "$app/usr/share/licenses/phosphor-fi/"
cp data/$id.desktop "$app/$id.desktop"
cp data/icons/hicolor/256x256/apps/$id.png "$app/$id.png"
cp data/icons/hicolor/256x256/apps/$id.png "$app/.DirIcon"

cat > "$app/AppRun" <<'RUN'
#!/bin/sh
# Phosphor Files AppImage launcher: GTK 4 and libadwaita from the host.
here="$(dirname "$(readlink -f "$0")")"
missing=""
for l in libgtk-4.so.1 libadwaita-1.so.0; do
  ldconfig -p 2>/dev/null | grep -q "$l" || missing="$missing $l"
done
if [ -n "$missing" ]; then
  echo "Phosphor Files needs these system libraries:$missing" >&2
  echo "See https://github.com/The-Cate-Tech/phosphor-files/blob/main/docs/BUILDING.md#run-the-appimage" >&2
fi
exec "$here/usr/bin/phosphor-fi" "$@"
RUN
chmod +x "$app/AppRun"

tool=$work/appimagetool-x86_64.AppImage
if [ ! -x "$tool" ]; then
  curl -fL --retry 3 -o "$tool" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$tool"
fi
ARCH=x86_64 "$tool" --appimage-extract-and-run --no-appstream "$app" "$out"
sha256sum "$out" | tee "$out.sha256"
