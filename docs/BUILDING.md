# Building and packaging

## Needs

- Rust 1.88 or newer (Rocky 10.3's own `rust`/`cargo`, 1.97, are enough)
- GTK 4.14+ and libadwaita 1.5+ development files

| Distro | Command |
|---|---|
| Rocky / RHEL 10 | `sudo dnf install cargo rust gcc gtk4-devel libadwaita-devel` |
| Fedora | `sudo dnf install cargo rust gcc gtk4-devel libadwaita-devel` |
| Arch | `sudo pacman -S rust gtk4 libadwaita` |
| Debian 13 / Ubuntu 24.04 | `sudo apt install cargo rustc libgtk-4-dev libadwaita-1-dev` |

## Build and run

```
cargo build --release
./target/release/phosphor-fi
cargo test
```

Offline from the vendored tarball: `cargo build --release --offline`.

## RPM (Rocky 10, Fedora)

```
sudo dnf install rpm-build cargo rust gcc gtk4-devel libadwaita-devel desktop-file-utils
rpmbuild -ta phosphor-fi-0.1.1-vendored.tar.gz
sudo dnf install ~/rpmbuild/RPMS/x86_64/phosphor-fi-0.1.1-1.*.rpm
```

The spec is `build-aux/rpm/phosphor-fi.spec` (inside the vendored tarball,
so `rpmbuild -ta` finds it). It builds with no network. For Copr, upload the spec and the
vendored tarball.

## AppImage

`build-aux/appimage/build-appimage.sh` → `dist/Phosphor-Files-<v>-x86_64.AppImage`.
Build on the oldest glibc you support (Ubuntu 24.04 / glibc 2.39 covers
Rocky 10, Fedora 42+, Debian 13, Arch).

### Run the AppImage

It uses your system's GTK 4 and libadwaita (nothing else is needed):

```
chmod +x Phosphor-Files-0.1.1-x86_64.AppImage
./Phosphor-Files-0.1.1-x86_64.AppImage
```

If it says libraries are missing: `sudo dnf install gtk4 libadwaita`
(Rocky/Fedora), `sudo pacman -S gtk4 libadwaita`, or
`sudo apt install libgtk-4-1 libadwaita-1-0`. If FUSE isn't installed, run it
with `--appimage-extract-and-run`.

## Flatpak

See the header of `build-aux/flatpak/io.github.the_cate_tech.PhosphorFi.yml`.
Honest note: a file manager needs `--filesystem=host`, UDisks2 and
permission to start Pt on the host. With those the sandbox protects very
little. Use the RPM or AppImage if you want the plain truth about what runs.

## Arch

The plain source tarball works with a standard Rust PKGBUILD:
`cargo build --release --locked`, then install the binary, desktop file,
metainfo and icons as in the RPM spec's `%install`.

## Tarballs

`scripts/make-tarballs.sh` writes `phosphor-fi-<v>.tar.gz` (source) and
`phosphor-fi-<v>-vendored.tar.gz` (source + every crate + the spec).

## Licenses

`build-aux/gen-third-party.sh` regenerates THIRD-PARTY.md from Cargo.lock
and stops if a crate's license isn't on the reviewed list.
