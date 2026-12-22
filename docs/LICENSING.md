# Licensing

Every licensing decision in one place. Decisions are numbered in
[DECISIONS.md](DECISIONS.md); the full component list with versions is
[THIRD-PARTY.md](../THIRD-PARTY.md).

## Phosphor Files itself

- **GPL-3.0-or-later**, copyright Dennis Walter Godowsky personally (D29).
- The names "Phosphor", "Phosphor Files", "Cate-Tech" and the icon are
  trademarks; forks rename and change the app ID
  ([TRADEMARKS.md](../TRADEMARKS.md), GPL-3.0 §7(e)).
- Icon lettering: Inter ExtraBold glyph outlines (SIL OFL 1.1), turned into
  SVG paths by `scripts/make-icon.py` (D31). No font file is shipped.

## Rust crates compiled in (84 at 0.1.1)

All are MIT, Apache-2.0, BSD, CC0, Unlicense or 0BSD style, every one
GPL-3.0 compatible. `build-aux/gen-third-party.sh` regenerates the table in
THIRD-PARTY.md from Cargo.lock and refuses any crate whose licence isn't on
the reviewed list. 0BSD (pulled in by `rphonetic` through `enum-iterator`)
was reviewed and added on 2026-12-19: it's a public-domain-equivalent
licence with no conditions.

The crates doing the real work: `gtk4` and `libadwaita` (MIT bindings),
`blake3` (duplicate finder; CC0/Apache-2.0), `strsim` (MIT) and `rphonetic`
(Apache-2.0) for forgiving search, `walkdir` (MIT/Unlicense), `serde_json` (bus and
journals; MIT/Apache-2.0).

## Libraries loaded at run time

GTK 4, libadwaita, GLib/GIO, Pango, Cairo and graphene (LGPL-2.1-or-later;
Cairo LGPL-2.1/MPL-1.1) and glibc. They come from your distro for the RPM,
native builds **and the AppImage** (Files' AppImage bundles nothing but Files
itself, D28), or from the GNOME runtime for the Flatpak. Nothing is
statically linked from them, so no LGPL source-offer obligations arise from
Files' own packages.

## Programs it starts (not linked)

Pt (`pt-term`), or Ptyxis, GNOME Terminal, Konsole or xfce4-terminal as
fallbacks, for "Open folder path in Pt" (D26). Each is a separate program
under its own licence.

## Packages

| Package | Built where | Notes |
|---|---|---|
| RPM (el10) | Petra, offline from the vendored tarball | the reference build |
| AppImage | Petra | uses the host's GTK 4.14+ and libadwaita 1.5+ |
| Flatpak | Petra (`org.flatpak.Builder`) | needs host file access, UDisks2 and host-spawn, so its sandbox protects little; README says so (D28) |
| Tarballs | plain and vendored | vendored builds offline |

Every package installs LICENSE, THIRD-PARTY.md and TRADEMARKS.md.

## Privacy

No network code at all. The Phosphor link is a local Unix socket, owner-only
(0600) and off by default (D17). Undo journals stay in
`~/.local/state/phosphor-fi/journal/`.
