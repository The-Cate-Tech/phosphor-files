# Decisions

Every decision behind Phosphor Fi Files, with the reason, so later versions
can see why things are the way they are.

| # | Decision | Why |
|---|---|---|
| D1 | Name **Phosphor Fi Files**, "Fi" for short; icon shows "Fi" | The first idea, "Pf", read almost the same as Phosphor Film's "PF" at dock size. |
| D2 | Command is `phosphor-fi`, never `fi` | `fi` is a bash reserved word (it closes `if`); a binary called `fi` can't be run by typing its name. |
| D3 | App ID `io.github.the_cate_tech.PhosphorFi`, repo The-Cate-Tech/phosphor-fi | Matches the rest of the suite. |
| D4 | Rust + GTK 4 + libadwaita, written from scratch (not a Nautilus fork) | Nautilus can't take a button beside the path bar or a live mount panel through extensions; a fork means carrying a large C patch set through every GNOME release. GIO already provides trash, thumbnails, mounts and file monitoring. Same stack as Film and Mic. |
| D5 | Targets GTK 4.14 / libadwaita 1.5 | Oldest of the four target distros' versions (Ubuntu 24.04 build host); Rocky 10 has 4.16/1.6. |
| D6 | Minimum Rust 1.88 | Checked with `cargo +1.88.0 check`. Rocky 10.3 ships 1.97, so the RPM builds with distro packages only. |
| D7 | Drives come from `/proc/self/mountinfo`, watched with POLLPRI | The kernel flags the file the instant anything mounts or unmounts: immediate and no polling. GIO's mount list hides fstab drives without `x-gvfs-show`, the gap Fi fills. |
| D8 | Hide pseudo filesystems, loop/snap/flatpak/container mounts, `/boot`, `/efi` and bind mounts (except btrfs subvolumes) | Those are plumbing, not places you keep files. btrfs subvolumes look like bind mounts in mountinfo but are real places. |
| D9 | Also list volumes that are plugged in but not mounted (GIO volume monitor), click to mount | KDE doesn't automount by default; without this a new USB stick would be invisible. |
| D10 | "Boot drive" = every filesystem on the same physical disk(s) as `/`, resolved through sysfs partitions → disk and dm/md slaves | A separate `/home` on the boot disk is still the boot disk. Works for LVM (Rocky's default), RAID and LUKS. btrfs (anonymous device numbers) is resolved through the source device node. |
| D11 | Phosphor's fence: all non-boot drives; on the boot drive only XDG Downloads, Pictures, Videos, Documents; never permanent delete | Dennis's call. Paths are resolved (symlinks, `..`) before the check, so a link in Downloads that points at `/etc` is judged as `/etc`. A user-dirs entry that points at `$HOME` itself is ignored, so it can't open the whole home. |
| D12 | The fence is enforced inside Fi, on every request path and again on every result | A model can't widen it however it phrases a request. |
| D13 | Organize = **Phosphor proposes, you approve** | Dennis's call. Phosphor can only submit a plan; Fi validates it, shows a preview, and changes nothing until Apply. There is no "apply" tool on the bus. |
| D14 | Plans never overwrite; destinations that exist are errors; a folder can't move into itself; each plan is checked again at Apply | Files can change between proposal and approval. |
| D15 | Every applied plan writes a journal (`~/.local/state/phosphor-fi/journal/`) and can be undone | One click puts everything back, including Trash. |
| D16 | Trash restore reads the freedesktop.org Trash folders directly | `trash:///` needs GVfs, which a KDE install may not have. Fi trashes with GIO (no GVfs needed) and restores per the Trash spec (home Trash, `.Trash-$UID`, `.Trash/$UID`). |
| D17 | Phosphor link: JSON lines over `$XDG_RUNTIME_DIR/phosphor-fi.sock`, created 0600 (umask set before bind), off by default | Same pattern as Phosphor Film's command bus; local only, owner only. |
| D18 | Tools: `drives`, `search`, `find_duplicates`, `propose_organize`, `plan_status`; `--tool-schema` prints them as OpenAI-style function definitions | That's the format local models' tool calling uses; Phosphor can paste it straight into a prompt. |
| D19 | Search walks the current folder and everything under it, live (no index in 0.1) | Simple, always current, no background indexer touching disks. An optional index is on the roadmap for whole-drive searches. |
| D20 | Fuzzy matching: substring → word prefixes → Damerau-Levenshtein → Double Metaphone → trigrams; numbers exact | Covers typos and sound-alikes. Double Metaphone alone was too loose (it hears "fotos" in "videos"), so a sound match also needs spelling similarity ≥ 0.4. |
| D21 | `type:raw` means camera RAW only (RW2, DNG, CR2/CR3, NEF, ARW, ORF, RAF, SRW, PEF) | Not every picture: Dennis shoots Lumix RW2. |
| D22 | Duplicates: size → BLAKE3 of first+last 64 KiB → full BLAKE3; hard links count once; symlinks never followed | Fast on big libraries: most files are ruled out by size, most of the rest by their edges. |
| D23 | Drag on a file drags the file; drag on empty space draws a selection box | GTK's rubber band grabs presses in the capture phase and would turn every file drag into a selection. Fi switches the rubber band per press. |
| D24 | Same drive moves, another drive copies; Shift forces move, Ctrl forces copy | GNOME Files' behaviour; what people expect. |
| D25 | Copy path: click = plain, Shift-click = shell-quoted | Paths with spaces or apostrophes paste safely into Pt. |
| D26 | Open in Pt: `pt-term --new-window --working-directory=DIR` | Checked in Pt's source (Ptyxis 47.13 base): `-d` is only honoured with `--new-window`, `--tab` or `-x`. Fallbacks: a terminal from Preferences, Ptyxis, GNOME Terminal, Konsole, xfce4-terminal. In a Flatpak, run on the host with `flatpak-spawn --host`. |
| D27 | Single instance; new launches open a new window in the same process | Drag and drop and the Phosphor link stay in one place. |
| D28 | Packaging: AppImage (host GTK), RPM (vendored, offline), Flatpak, tarballs | Dennis's target list. The Flatpak needs `--filesystem=host`, UDisks2 and host-spawn, so its sandbox protects little; the docs say so plainly. |
| D29 | GPL-3.0-or-later, copyright Dennis personally, names and icon as trademarks | Same as the rest of the suite. |
| D30 | **Renamed to Phosphor Files** (2026-12-21, Dennis). Window title, menus, About, desktop entry, metainfo and docs say "Phosphor Files" / "Files"; the AppImage is `Phosphor-Files-<v>-x86_64.AppImage`. The command `phosphor-fi` and the app ID `io.github.the_cate_tech.PhosphorFi` stay. Replaces D1's name. | "Files" says what it is to anyone; "Fi" needed explaining. Keeping the IDs means existing installs, settings, journals, the Phosphor socket and links keep working (same reasoning as Doc-Docs). |
| D31 | **New icon** (2026-12-21, Dennis): the suite's dark tile, a black file with light-grey accent lines and one light sheet sliding out, "Files" in Phosphor green across the middle; at 16–32 px the word is dropped. Made by `scripts/make-icon.py` from Inter ExtraBold outlines; plain SVG, no filters. Replaces the stroked "Fi" icon. | Matches the suite's word-icon rule and the other icons redone on 2026-12-21 (Mic, Convert, Photo, Network). Plain SVG draws the same in GTK, Qt and browsers. |
| D32 | **Repo renamed to The-Cate-Tech/phosphor-files** (2026-12-21, Dennis: "Files is more explanatory, Fi sounds like a Google service"). Docs and future releases say Phosphor Files everywhere a person reads it. Replaces D3's repo name. Internal names stay `phosphor-fi`: the command, the app ID, the RPM package, tarball names, `~/.config` and `~/.local/state` folders and the `phosphor-fi.sock` socket. | GitHub redirects the old repo address, so old links and clones keep working. Renaming the internal names would orphan existing settings, undo journals and the Phosphor link, and make the RPM look like a new package; nobody types them except in the terminal. |
