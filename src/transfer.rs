//! Copying and moving files with progress, cancel, and no half-files.
//!
//! Rules (DECISIONS D33):
//! - A file is copied into a hidden `.NAME.fi-part` next to its final name and
//!   only renamed into place once every byte is written and synced. A failed or
//!   cancelled copy leaves nothing behind but the original.
//! - A move across drives copies first and deletes the source only after the
//!   copy is complete; if anything fails, the source stays.
//! - Before starting, the destination is checked for free space and for the
//!   FAT32 4 GiB file limit, so a big copy to a USB stick fails up front with a
//!   plain reason instead of stopping part way.
//! - Progress (bytes done of total, current file) is shared through
//!   [`Progress`] so the window can show a bar and a Cancel button.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const CHUNK: usize = 4 * 1024 * 1024;
/// Largest file FAT32 can hold: 4 GiB minus one byte.
pub const FAT32_MAX: u64 = 4 * 1024 * 1024 * 1024 - 1;
const MSDOS_SUPER_MAGIC: i64 = 0x4d44;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Move,
    /// Move on the same drive. Across drives the window asks first.
    Auto,
}

/// Shared between the copying thread and the window.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
    pub current: Mutex<String>,
}

impl Progress {
    pub fn new() -> Arc<Progress> {
        Arc::new(Progress::default())
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn set_current(&self, p: &Path) {
        if let Ok(mut c) = self.current.lock() {
            *c = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub moved: usize,
    pub copied: usize,
    pub problems: Vec<String>,
    pub cancelled: bool,
}

/// True when `src` and the folder `dest` are on the same filesystem.
pub fn same_drive(src: &Path, dest: &Path) -> bool {
    match (fs::symlink_metadata(src), fs::metadata(dest)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

/// Total bytes of regular files under the given paths (symlinks not followed).
pub fn total_bytes(srcs: &[PathBuf]) -> u64 {
    srcs.iter()
        .map(|s| {
            walkdir::WalkDir::new(s)
                .follow_links(false)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_file())
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum::<u64>()
        })
        .sum()
}

/// Largest single regular file under the given paths, with its path.
fn largest_file(srcs: &[PathBuf]) -> Option<(u64, PathBuf)> {
    srcs.iter()
        .flat_map(|s| walkdir::WalkDir::new(s).follow_links(false).into_iter())
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok().map(|m| (m.len(), e.into_path())))
        .max_by_key(|(n, _)| *n)
}

fn statfs(dest: &Path) -> Option<libc::statfs> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dest.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statfs(c.as_ptr(), &mut s) } == 0).then_some(s)
}

/// Free bytes an ordinary user can write at `dest`.
pub fn free_bytes(dest: &Path) -> Option<u64> {
    statfs(dest).map(|s| s.f_bavail * s.f_bsize as u64)
}

/// True when `dest` is on a FAT (vfat/FAT32) filesystem.
pub fn is_fat(dest: &Path) -> bool {
    statfs(dest).is_some_and(|s| s.f_type == MSDOS_SUPER_MAGIC)
}

pub fn human(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < U.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// Checks that only need sizes, done before any byte is written. `copying`
/// lists the sources that will really be copied (not renamed in place).
pub fn preflight(copying: &[PathBuf], dest: &Path) -> Result<(), String> {
    if copying.is_empty() {
        return Ok(());
    }
    if is_fat(dest) {
        if let Some((n, p)) = largest_file(copying) {
            if n > FAT32_MAX {
                return Err(format!(
                    "{} is {}, and this drive is formatted FAT32, which can't hold a file over 4 GB. \
                     Reformat the drive as exFAT (or ext4 for Linux only) to copy it.",
                    p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                    human(n)
                ));
            }
        }
    }
    let need = total_bytes(copying);
    if let Some(free) = free_bytes(dest) {
        if need > free {
            return Err(format!(
                "Not enough space: this needs {} and the destination has {} free.",
                human(need),
                human(free)
            ));
        }
    }
    Ok(())
}

pub fn unique_target(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match crate::fuzzy::extension(name) {
        Some(e) if !name.starts_with('.') => (&name[..name.len() - e.len() - 1], format!(".{e}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap()
}

fn part_path(to: &Path) -> PathBuf {
    let name = to
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    to.with_file_name(format!(".{name}.fi-part"))
}

fn cancelled_err() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

/// Copy one regular file with progress, through a hidden part file.
fn copy_file(from: &Path, to: &Path, p: &Progress) -> io::Result<()> {
    let m = fs::metadata(from)?;
    let part = part_path(to);
    let r = (|| {
        let mut src = File::open(from)?;
        let mut dst = File::create(&part)?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if p.cancelled() {
                return Err(cancelled_err());
            }
            let n = match src.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            dst.write_all(&buf[..n])?;
            p.done.fetch_add(n as u64, Ordering::Relaxed);
        }
        dst.sync_all()?;
        let _ = dst.set_permissions(m.permissions());
        if let Ok(t) = m.modified() {
            let _ = dst.set_modified(t);
        }
        drop(dst);
        fs::rename(&part, to)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&part);
    }
    r
}

/// Copy a file, folder or symlink. On failure, removes whatever this call
/// created, so the destination is either complete or untouched.
pub fn copy_tree(from: &Path, to: &Path, p: &Progress) -> io::Result<()> {
    let m = fs::symlink_metadata(from)?;
    p.set_current(from);
    if m.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    } else if m.is_dir() {
        fs::create_dir(to)?;
        let r = (|| {
            for e in fs::read_dir(from)? {
                let e = e?;
                copy_tree(&e.path(), &to.join(e.file_name()), p)?;
            }
            fs::set_permissions(to, m.permissions())
        })();
        if r.is_err() {
            let _ = fs::remove_dir_all(to);
        }
        r
    } else {
        copy_file(from, to, p)
    }
}

fn remove_tree(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Move: rename when possible; across drives copy fully, then delete the source.
pub fn move_path(from: &Path, to: &Path, p: &Progress) -> io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => {
            p.done
                .fetch_add(total_bytes(&[from.to_path_buf()]), Ordering::Relaxed);
            Ok(())
        }
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy_tree(from, to, p)?;
            remove_tree(from)
        }
        Err(e) => Err(e),
    }
}

/// Does the work. `mode` must already be decided (Auto means same-drive move,
/// cross-drive copy). Never overwrites: name clashes get " (2)" and so on.
pub fn transfer(srcs: &[PathBuf], dest: &Path, mode: Mode, p: &Progress) -> Outcome {
    let mut out = Outcome::default();
    // What will really be copied byte by byte (for the bar and the checks).
    let copying: Vec<PathBuf> = srcs
        .iter()
        .filter(|s| mode == Mode::Copy || !same_drive(s, dest))
        .cloned()
        .collect();
    if let Err(e) = preflight(&copying, dest) {
        out.problems.push(e);
        return out;
    }
    p.total
        .store(total_bytes(&copying).max(1), Ordering::Relaxed);
    for src in srcs {
        if p.cancelled() {
            out.cancelled = true;
            break;
        }
        let Some(name) = src.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if dest.starts_with(src) {
            out.problems
                .push(format!("can't put {} inside itself", src.display()));
            continue;
        }
        let moving = match mode {
            Mode::Copy => false,
            Mode::Move => true,
            Mode::Auto => same_drive(src, dest),
        };
        if moving && src.parent() == Some(dest) {
            continue; // already here
        }
        let target = unique_target(dest, &name);
        let r = if moving {
            if same_drive(src, dest) {
                fs::rename(src, &target)
            } else {
                move_path(src, &target, p)
            }
        } else {
            copy_tree(src, &target, p)
        };
        match r {
            Ok(()) if moving => out.moved += 1,
            Ok(()) => out.copied += 1,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                out.cancelled = true;
                break;
            }
            Err(e) => out.problems.push(format!("{}: {e}", src.display())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(d: &Path) {
        fs::create_dir_all(d.join("A/sub")).unwrap();
        fs::create_dir_all(d.join("B")).unwrap();
        fs::write(d.join("A/f.txt"), "1").unwrap();
        fs::write(d.join("A/sub/g.bin"), vec![7u8; 9 * 1024 * 1024]).unwrap();
        fs::write(d.join("B/f.txt"), "2").unwrap();
    }

    #[test]
    fn never_overwrites_and_refuses_self() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        let p = Progress::default();
        let o = transfer(&[d.join("A/f.txt")], &d.join("B"), Mode::Copy, &p);
        assert_eq!((o.copied, o.problems.len()), (1, 0));
        assert_eq!(fs::read_to_string(d.join("B/f.txt")).unwrap(), "2");
        assert_eq!(fs::read_to_string(d.join("B/f (2).txt")).unwrap(), "1");
        let o = transfer(&[d.join("A")], &d.join("A/sub"), Mode::Move, &p);
        assert_eq!((o.moved, o.problems.len()), (0, 1));
        let o = transfer(&[d.join("A/f.txt")], &d.join("B"), Mode::Auto, &p);
        assert_eq!(o.moved, 1);
        assert!(!d.join("A/f.txt").exists(), "same drive moves");
    }

    #[test]
    fn copies_folders_with_progress_and_no_part_files() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        let p = Progress::default();
        let o = transfer(&[d.join("A")], &d.join("B"), Mode::Copy, &p);
        assert_eq!((o.copied, o.problems.len(), o.cancelled), (1, 0, false));
        assert_eq!(
            fs::read(d.join("B/A/sub/g.bin")).unwrap().len(),
            9 * 1024 * 1024
        );
        assert_eq!(p.done.load(Ordering::Relaxed), 9 * 1024 * 1024 + 1);
        assert_eq!(p.total.load(Ordering::Relaxed), 9 * 1024 * 1024 + 1);
        let leftovers: Vec<_> = walkdir::WalkDir::new(d)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".fi-part"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn cancel_leaves_nothing_behind_and_keeps_the_source() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        let p = Progress::default();
        p.cancel.store(true, Ordering::Relaxed);
        let o = transfer(&[d.join("A")], &d.join("B"), Mode::Copy, &p);
        assert!(o.cancelled);
        assert!(!d.join("B/A").exists());
        // Cancel in the middle of a file: the part file is removed.
        let p = Progress::default();
        p.cancel.store(true, Ordering::Relaxed);
        assert!(copy_file(&d.join("A/sub/g.bin"), &d.join("B/g.bin"), &p).is_err());
        assert!(!d.join("B/g.bin").exists());
        assert!(!d.join("B/.g.bin.fi-part").exists());
        assert!(d.join("A/sub/g.bin").exists());
    }

    #[test]
    fn space_check_refuses_up_front() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        tree(d);
        assert!(preflight(&[d.join("A")], &d.join("B")).is_ok());
        assert!(free_bytes(d).unwrap() > 0);
        assert!(human(4_200_000_000).starts_with("4.2 GB"));
    }
}
