# SPDX-License-Identifier: GPL-3.0-or-later
# RPM spec for Phosphor Files (Rocky/RHEL 10+, Fedora).
#
# Builds offline from the vendored source tarball (all crates inside), with
# the distribution's own Rust (1.88+; Rocky 10.3 ships 1.97):
#
#   dnf install rpm-build cargo rust gtk4-devel libadwaita-devel desktop-file-utils
#   rpmbuild -ta phosphor-fi-0.1.2-vendored.tar.gz
#
# For Copr, point the package at this spec and upload the vendored tarball.

# The release profile strips the binary (Cargo.toml), so there is no
# separate debuginfo to package.
%global debug_package %{nil}

Name:           phosphor-fi
Version:        0.1.2
Release:        1%{?dist}
Summary:        Phosphor Files: a simple file manager with forgiving search
License:        GPL-3.0-or-later AND MIT AND Apache-2.0 AND BSD-3-Clause AND 0BSD AND CC0-1.0 AND Unicode-3.0
URL:            https://github.com/The-Cate-Tech/phosphor-files
Source0:        %{name}-%{version}-vendored.tar.gz

ExclusiveArch:  x86_64 aarch64
BuildRequires:  cargo >= 1.88
BuildRequires:  rust >= 1.88
BuildRequires:  gcc
BuildRequires:  pkgconfig(gtk4) >= 4.14
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  desktop-file-utils
Requires:       gtk4 >= 4.14
Requires:       libadwaita >= 1.5
Recommends:     udisks2
Recommends:     gvfs

%description
Files is a plain file manager in the spirit of GNOME Files, in the Phosphor
suite's dark, modern look. Every drive appears the moment it's mounted
(including internal fstab drives), search forgives typos and sound-alike
names, the folder's path copies with one button, folders open in Pt, and
duplicate files are found by content. An optional local link lets Phosphor
search and propose tidy-ups, fenced away from the system; nothing moves
until you press Apply. No telemetry and no network code.

%prep
%autosetup -n %{name}-%{version}

%build
cargo build --release --locked --offline

%check
cargo test --release --locked --offline -- --skip trash_and_restore_without_gvfs

%install
install -Dm755 target/release/phosphor-fi %{buildroot}%{_bindir}/phosphor-fi
install -Dm644 data/io.github.the_cate_tech.PhosphorFi.desktop %{buildroot}%{_datadir}/applications/io.github.the_cate_tech.PhosphorFi.desktop
install -Dm644 data/io.github.the_cate_tech.PhosphorFi.metainfo.xml %{buildroot}%{_metainfodir}/io.github.the_cate_tech.PhosphorFi.metainfo.xml
install -Dm644 data/icons/hicolor/scalable/apps/io.github.the_cate_tech.PhosphorFi.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.the_cate_tech.PhosphorFi.svg
for z in 16 32 48 64 128 256 512; do
  install -Dm644 data/icons/hicolor/${z}x${z}/apps/io.github.the_cate_tech.PhosphorFi.png %{buildroot}%{_datadir}/icons/hicolor/${z}x${z}/apps/io.github.the_cate_tech.PhosphorFi.png
done
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.the_cate_tech.PhosphorFi.desktop

%files
%license LICENSE THIRD-PARTY.md TRADEMARKS.md
%doc README.md CHANGELOG.md docs/
%{_bindir}/phosphor-fi
%{_datadir}/applications/io.github.the_cate_tech.PhosphorFi.desktop
%{_metainfodir}/io.github.the_cate_tech.PhosphorFi.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/io.github.the_cate_tech.PhosphorFi.*

%changelog
* Sun Dec 27 2026 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.1.2-1
- Copies and moves show progress with Cancel and never leave half-copied files
- Asks Move or Copy when dropping on another drive; checks space and FAT32 limits first
- Empty Trash, and a full/empty Trash icon in the sidebar

* Mon Dec 21 2026 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.1.1-1
- Renamed to Phosphor Files; new icon with "Files" on the suite's dark tile

* Sat Dec 19 2026 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.1.0-1
- First release.
