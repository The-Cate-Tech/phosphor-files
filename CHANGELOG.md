# Changelog

## 0.1.2 — 2026-12-27

Fixes for big copies, found by Dennis: dragging a large file to another drive
seemed to copy only part of it, never offered to move it, and showed nothing
while it worked.

- **Progress you can see.** Every copy or move gets a bar at the bottom of the
  window: bytes done of total, speed, time left, the file it's on, and a
  Cancel button.
- **No more half-copied files.** Each file is written to a hidden part file and
  only renamed into place once every byte is written and saved to the disk. If
  a copy fails or you cancel it, nothing partial is left behind, and a move
  never deletes the original until the copy is complete.
- **Move or copy, your choice.** Dropping on another drive now asks "Move" or
  "Copy" instead of silently copying. Shift still forces a move and Ctrl a copy;
  on the same drive it moves, as before.
- **Checked before it starts.** Free space is checked first, and so is FAT32's
  4 GB file limit (common on USB sticks), with a plain explanation and the fix
  (format the stick as exFAT) instead of a copy that dies part way.
- **Problems stay on screen** in a dialog until you dismiss them, instead of a
  toast that disappears.
- **Empty Trash.** In the Trash, a bar offers *Empty Trash* (it asks first, as
  this can't be undone); it's also in the menu. The sidebar's Trash icon shows
  when the Trash has something in it.
- Fixed: opening the Phosphor link could, for an instant, make a folder created
  at the same moment unusable ("Permission denied").
- Store listing: shorter summary, brand colours and pictures.

**Downloads**
- **RPM** for Rocky/RHEL 10+ and Fedora, plus the source RPM. It's also in the
  Phosphor repository, so it updates through GNOME Software and `dnf`.
- **AppImage**: one file for most distros (GTK 4.14+, libadwaita 1.5+).
- **Flatpak** bundle.
- Source tarballs (plain, and vendored for offline builds).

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
