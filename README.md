# Phosphor Files

<img src="data/icons/hicolor/256x256/apps/io.github.the_cate_tech.PhosphorFi.png" width="96" align="right" alt="Files icon">

**Phosphor Files** (formerly Phosphor Fi Files) is a plain, fast file manager for Linux from the Phosphor suite
(Cate-Tech). It looks and works like GNOME Files, in Phosphor's dark, modern
style, and adds the things that were missing.

No telemetry. No network code. Nothing leaves your machine.

## What it does

- **Every drive, the moment it's mounted.** The sidebar watches the kernel's
  mount table, so drives appear and disappear within a fraction of a second,
  and that includes internal drives mounted from `/etc/fstab`, which GNOME
  Files hides unless they carry `x-gvfs-show`. Drives that are plugged in but
  not mounted (KDE doesn't automount) are listed too: click to mount.
  The boot drive is marked **BOOT**.
- **Forgiving search**, under the path bar. It searches the folder you're in
  and everything below it. Typos, missing letters and sound-alike names still
  match ("fotos" finds "Photos", "halowen" finds "Halloween", "nite" finds
  "Night"), best match first. Numbers are never fuzzed: "2019" won't match
  "2018". Filters: `type:video`, `type:image`, `type:raw` (camera RAW),
  `type:audio`, `type:doc`, `type:archive`, `type:code`, `type:folder`,
  `ext:rw2`.
- **Copy path** button beside the path bar. Shift-click copies it quoted for
  the terminal (`'/mnt/My Drive'`). `Ctrl+Shift+C` copies the selected items'
  paths.
- **Several windows, drag and drop between them.** Dragging shows a dashed
  outline of what you're carrying. Same drive moves, another drive copies;
  hold Shift to force a move, Ctrl to force a copy. Files never overwrites: a
  name that's taken becomes "name (2)".
- **Open folder path in Pt**: right-click a folder (or `Ctrl+Alt+T` for the
  folder you're in). Falls back to Ptyxis, GNOME Terminal, Konsole, or a
  terminal you set in Preferences.
- **Find duplicates** by content (BLAKE3), across folders and drives, and
  propose a cleanup that keeps one copy of each.
- **Tidy by type**: proposes sorting loose files into Pictures, Videos,
  Audio, Documents, Archives and Code subfolders.
- **Every proposal is a preview.** Nothing moves until you press Apply, and
  Undo puts everything back, including anything sent to Trash.
- **Phosphor can use Files** (off until you switch it on): search, find
  duplicates and propose tidy-ups, fenced away from your system. See
  [docs/PHOSPHOR.md](docs/PHOSPHOR.md).

## What Phosphor may touch

| Where | Phosphor may |
|---|---|
| Any drive except the boot drive | search, find duplicates, propose moves and Trash |
| Boot drive: Downloads, Pictures, Videos, Documents | the same |
| Anywhere else on the boot drive | nothing |
| Anywhere | never delete permanently; never apply a plan itself |

"Boot drive" means every partition on the same physical disk as `/`, found
through LVM, RAID and LUKS, so a separate `/home` partition on that disk
counts too. Files enforces this itself, on every path, after resolving symlinks.

## Install

| Format | For |
|---|---|
| `Phosphor-Files-0.1.2-x86_64.AppImage` | any distro with GTK 4.14+ and libadwaita 1.5+ |
| RPM (`rpmbuild -ta phosphor-fi-0.1.2-vendored.tar.gz`) | Rocky/RHEL 10, Fedora |
| Flatpak (`build-aux/flatpak/…yml`) | anywhere; read the sandbox note first |
| Source tarballs | Arch (PKGBUILD-ready), Debian, everything else |

Details and every build command: [docs/BUILDING.md](docs/BUILDING.md).

## Keys

| Key | Does |
|---|---|
| Ctrl+N | new window |
| Ctrl+L | edit the path |
| Ctrl+F | search |
| Esc | leave search |
| Alt+Left / Alt+Right / Alt+Up, Backspace | back / forward / up |
| Ctrl+C / Ctrl+X / Ctrl+V | copy / cut / paste files |
| Ctrl+Shift+C | copy the selected items' paths |
| Ctrl+Alt+T | open this folder in Pt |
| Ctrl+H | show hidden files |
| F2 | rename |
| Delete | move to Trash |
| Ctrl+Shift+N | new folder |

## Terminal use

```
phosphor-fi [FOLDER]              open a window (at FOLDER)
phosphor-fi --drives [--json]     drives, and which one is the boot drive
phosphor-fi --search QUERY [DIR…] forgiving name search (default: here)
phosphor-fi --dupes DIR…          identical files across folders/drives
phosphor-fi --scope               what Phosphor may touch on this machine
phosphor-fi --cmd '<json>'        send one request to a running Files
phosphor-fi --tool-schema         Phosphor's tools, as function definitions
phosphor-fi --selftest            check drive detection and the scope
```

## Documentation

- [docs/DECISIONS.md](docs/DECISIONS.md): every design decision and why
- [docs/PHOSPHOR.md](docs/PHOSPHOR.md): the Phosphor link, its tools, the fence
- [docs/BUILDING.md](docs/BUILDING.md): build, package, install
- [docs/TESTING.md](docs/TESTING.md): what's tested, how, and the manual checklist
- [docs/ROADMAP.md](docs/ROADMAP.md): what's next

## AI assistance

Written with AI assistance (Claude, by Anthropic). Dennis Godowsky decides what it does and answers for it. Details: [AI-POLICY.md](AI-POLICY.md).

## License

GPL-3.0-or-later, Copyright (C) 2026 Dennis Walter Godowsky. The names and
icon are trademarks: see [TRADEMARKS.md](TRADEMARKS.md). Third-party
software: [THIRD-PARTY.md](THIRD-PARTY.md). Every licensing decision in one place:
[docs/LICENSING.md](docs/LICENSING.md).
