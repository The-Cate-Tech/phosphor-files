# Changelog

## Unreleased

- Store listing: shorter summary, brand colours and pictures.

## 0.1.1 — 2026-12-21

Phosphor Fi Files is now **Phosphor Files**, with a new icon: a black file
with one sheet sliding out and "Files" in Phosphor green, on the suite's dark
tile. Nothing else changed: same features, same settings, same command
(`phosphor-fi`) and app ID, so updating keeps everything you had.

**Downloads on this release**
- **AppImage** (`Phosphor-Files-0.1.1-x86_64.AppImage`): one file, uses your
  system's GTK 4.14+ and libadwaita 1.5+.
- **RPM** for Rocky/RHEL 10, plus the source RPM.
- **Flatpak** bundle.
- Source tarballs (plain, and vendored for offline builds).

## 0.1.0 — 2026-12-19

First release.

- File browser: list view with name, size and modified columns, sorting,
  folders first, hidden files toggle, back/forward/up, editable path bar.
- Live drives: watches `/proc/self/mountinfo` (POLLPRI) and GIO's volume
  monitor. Shows fstab drives, removable drives, network mounts, and
  unmounted volumes (click to mount). Boot drive detected through
  partitions, LVM, RAID and LUKS, and marked BOOT. Eject/unmount button.
- Copy-path button (Shift-click: shell-quoted).
- Forgiving search under the path bar: substring, word prefixes,
  Damerau-Levenshtein typos, Double Metaphone sound-alikes (guarded by
  spelling distance), trigram fallback; `type:` and `ext:` filters.
- Multiple windows; drag and drop with an outline; drop onto folders;
  copy/cut/paste; never overwrites.
- Open folder path in Pt (`pt-term --new-window --working-directory`).
- Rename, new folder, move to Trash with Undo.
- Duplicate finder (size → 64 KiB head/tail → full BLAKE3; hard links are
  one file) with a proposed cleanup.
- Organize plans: preview, Apply, journal, Undo (Trash restored without
  needing GVfs).
- Phosphor link: owner-only Unix socket, off by default; tools `drives`,
  `search`, `find_duplicates`, `propose_organize`, `plan_status`; scope
  enforced in Fi.
- CLI: `--drives`, `--search`, `--dupes`, `--scope`, `--cmd`,
  `--tool-schema`, `--selftest`.
- Packaging: AppImage, RPM spec (offline, vendored crates), Flatpak
  manifest, source and vendored tarballs.
