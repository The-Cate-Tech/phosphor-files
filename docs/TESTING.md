# Testing

## Automated

`cargo test` (36 tests):

- **mounts**: mountinfo parsing and escapes; fstab drives shown, plumbing
  hidden; overmounts; boot disk through LVM with a separate /home, on a fake
  sysfs; USB SSD counted as removable; udev label escapes.
- **scope**: the fence (allowed folders, other drives, refusals); `..`
  escapes; a symlink out of Downloads judged by its target; `$HOME` never a
  boot folder.
- **fuzzy**: exact, contains, word prefixes, typos, sound-alikes, sound
  alone not enough, numbers not fuzzed, unrelated names, ranking, type and
  ext filters, camelCase.
- **search**: subfolders, best first, hidden folders, cancel.
- **dupes**: across roots; near-misses with identical edges; hard links.
- **organize**: tidy → apply → undo round trip with folder clean-up;
  validation (overwrite, missing, into itself, same destination); plan JSON;
  cross-drive copy keeps symlinks; Trash and restore without GVfs; percent
  decoding.
- **bus**: commands parse, no delete command exists, schema names match
  commands, socket is 0600 and round-trips, requests outside the fence are
  refused.
- **ui**: shell quoting; unique names; transfers never overwrite and refuse
  folder-into-itself; same-drive Auto moves.
- **terminal**: Pt first, with `--new-window`.

`scripts/test-distros.sh` runs the release binary, `--selftest` and the
test suite in clean Rocky 10, Fedora 43, Arch and Debian 13 containers with
each distro's own GTK/libadwaita, plus an 8-second GUI start.

## Results for 0.1.0 (2026-12-19)

| Distro | GTK | Tests | Selftest | GUI start |
|---|---|---|---|---|
| Rocky Linux 10.3 | 4.16.7 | 36/36 | OK | OK (Wayland, weston headless) |
| Fedora 43 | 4.20.4 | 36/36 | OK | OK |
| Arch Linux | 4.24.2 | 36/36 | OK | OK |
| Debian 13 | 4.18.6 | 36/36 | OK | OK |

- **RPM**: `rpmbuild -ta phosphor-fi-0.1.0-vendored.tar.gz` on a clean Rocky
  10.3 container with Rocky's own Rust (1.97.1), no network for cargo;
  installed with dnf; `phosphor-fi --version` runs.
- **AppImage**: runs on stock Rocky 10.3 with only `gtk4` and `libadwaita`
  installed: `--selftest` OK, window up.
- **Minimum Rust**: `cargo +1.88.0 check` passes.
- **Flatpak**: manifest written, NOT built yet (the GNOME 50 SDK has to be
  downloaded; build it on Petra).

## Checked by hand in a virtual display (0.1.0)

Window and sidebar; sound-alike search ("fotos" → "Photos from Dad");
`type:raw`; right-click menus; Tidy by Type preview → Apply → Undo; a plan
sent over the socket: refused outside the fence, shown in the preview,
applied, `plan_status` = applied, undone (Trash restored); drag a file from
one window to another (outline shown, file moved); rubber-band selection
from empty space; copy path plain and Shift-quoted; Open in Pt (with a
stand-in `pt-term`); a drive mounted and unmounted while Files was open (sidebar
updated within a second).

## Still to check on Petra (manual)

1. Sidebar shows every real drive (SATA SSDs, HDD, NVMe), boot drive marked,
   with labels from `/dev/disk/by-label`.
2. Plug in a USB stick: appears (or "Not mounted" → click mounts it), eject.
3. Open in Pt with the real Pt; Ctrl+Alt+T.
4. Drag between two windows across two different drives (should copy).
5. Find Duplicates on a big media folder; time it.
6. `phosphor-fi --scope` shows the right boot-drive folders.
7. Switch on the Phosphor link and send a plan with `--cmd`.
8. KDE Wayland and GNOME Wayland both: drag outline, menus, toasts.
