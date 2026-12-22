// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! What Phosphor may touch through Files. Enforced here, in Files, on every path a
//! request names, so no model output can widen it.
//!
//! * Any drive that is NOT the boot drive: read, move, and send to Trash.
//! * The boot drive: only inside Downloads, Pictures, Videos and Documents
//!   (your XDG folders), and the same rights there.
//! * Nothing, anywhere, is ever deleted permanently through Phosphor. Files has
//!   no such command on its bus.
//!
//! Paths are resolved first (symlinks, `..`), so a link inside Downloads
//! that points at /etc is judged as /etc.
//!
//! None of this limits *you* in the window. It's only the fence around what
//! Phosphor can ask for.

use crate::mounts::{self, MountEntry, Sysfs};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Scope {
    /// (mount point, is on the boot disk), longest first.
    mounts: Vec<(PathBuf, bool)>,
    /// The boot-drive folders Phosphor may use, resolved.
    pub boot_allowed: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denied(pub String);

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Make an absolute path real: resolve every existing part, then append the
/// parts that don't exist yet (a move's destination). `..` in the
/// not-yet-existing tail is refused.
pub fn resolve(p: &Path) -> Result<PathBuf, Denied> {
    if !p.is_absolute() {
        return Err(Denied(format!("{} is not an absolute path", p.display())));
    }
    let mut existing = p.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&existing) {
            let mut out = real;
            for t in tail.iter().rev() {
                out.push(t);
            }
            return Ok(out);
        }
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_os_string());
                existing = parent.to_path_buf();
            }
            _ => {
                // `..` at the end, or nothing resolves at all.
                if existing.components().any(|c| c == Component::ParentDir) {
                    return Err(Denied(format!("{} uses '..'", p.display())));
                }
                return Err(Denied(format!("{} doesn't exist", p.display())));
            }
        }
    }
}

impl Scope {
    pub fn new(entries: &[MountEntry], sys: &Sysfs, boot_allowed: Vec<PathBuf>) -> Scope {
        let boot = mounts::boot_disks(entries, sys);
        let mut m: Vec<(PathBuf, bool)> = entries
            .iter()
            .map(|e| {
                let disks = sys.physical_disks(e);
                let on_boot =
                    e.mount_point == Path::new("/") || disks.iter().any(|d| boot.contains(d));
                (e.mount_point.clone(), on_boot)
            })
            .collect();
        // Longest mount point first so the most specific one wins.
        m.sort_by_key(|(p, _)| std::cmp::Reverse(p.as_os_str().len()));
        let boot_allowed = boot_allowed
            .into_iter()
            .filter_map(|p| std::fs::canonicalize(&p).ok().or(Some(p)))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Scope {
            mounts: m,
            boot_allowed,
        }
    }

    /// The scope for this machine right now.
    pub fn current() -> Scope {
        Scope::new(
            &mounts::read_mountinfo(),
            &Sysfs::default(),
            default_boot_folders(),
        )
    }

    pub fn on_boot_drive(&self, real: &Path) -> bool {
        self.mounts
            .iter()
            .find(|(mp, _)| real.starts_with(mp))
            .map(|(_, b)| *b)
            // Nothing matched (no mountinfo?): treat as boot, i.e. strict.
            .unwrap_or(true)
    }

    /// May Phosphor read, move or trash `p`? Returns the resolved path.
    pub fn check(&self, p: &Path) -> Result<PathBuf, Denied> {
        let real = resolve(p)?;
        if !self.on_boot_drive(&real) {
            return Ok(real);
        }
        if self
            .boot_allowed
            .iter()
            .any(|a| real.starts_with(a) && real != Path::new("/"))
        {
            return Ok(real);
        }
        Err(Denied(format!(
            "{} is on the boot drive. Phosphor may only use {} there.",
            p.display(),
            self.boot_allowed
                .iter()
                .map(|a| a.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    /// The places Phosphor may search when it asks for "everywhere":
    /// every visible non-boot drive, plus the boot-drive folders.
    pub fn search_roots(&self, drives: &[mounts::Drive]) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = drives
            .iter()
            .filter(|d| !d.boot)
            .map(|d| d.mount_point.clone())
            .collect();
        roots.extend(self.boot_allowed.iter().filter(|p| p.is_dir()).cloned());
        roots
    }
}

/// Downloads, Pictures, Videos, Documents: from XDG user-dirs, falling back
/// to ~/Name.
pub fn default_boot_folders() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/nonexistent"));
    vec![
        dirs::download_dir().unwrap_or_else(|| home.join("Downloads")),
        dirs::picture_dir().unwrap_or_else(|| home.join("Pictures")),
        dirs::video_dir().unwrap_or_else(|| home.join("Videos")),
        dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
    ]
    .into_iter()
    // A user-dirs entry pointing at $HOME itself would open the whole home.
    .filter(|p| p != &home)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scope where `boot` and `other` are two fake mount points.
    fn fake(boot: &Path, other: &Path, allowed: Vec<PathBuf>) -> Scope {
        let mut mounts = vec![
            (PathBuf::from("/"), true),
            (std::fs::canonicalize(boot).unwrap(), true),
            (std::fs::canonicalize(other).unwrap(), false),
        ];
        mounts.sort_by_key(|(p, _)| std::cmp::Reverse(p.as_os_str().len()));
        Scope {
            mounts,
            boot_allowed: allowed
                .iter()
                .map(|p| std::fs::canonicalize(p).unwrap())
                .collect(),
        }
    }

    #[test]
    fn fence_holds() {
        let t = tempfile::tempdir().unwrap();
        let boot = t.path().join("boot");
        let other = t.path().join("other");
        let dl = boot.join("Downloads");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::create_dir_all(boot.join(".ssh")).unwrap();
        std::fs::create_dir_all(other.join("Movies")).unwrap();
        std::fs::write(dl.join("a.txt"), "x").unwrap();
        let s = fake(&boot, &other, vec![dl.clone()]);

        assert!(s.check(&dl.join("a.txt")).is_ok());
        assert!(
            s.check(&dl.join("new/dir/b.txt")).is_ok(),
            "destinations that don't exist yet"
        );
        assert!(s.check(&other.join("Movies")).is_ok());
        assert!(s.check(&boot.join(".ssh")).is_err());
        assert!(s.check(&boot).is_err());
        assert!(s.check(Path::new("/etc/passwd")).is_err());
        assert!(s.check(Path::new("relative/path")).is_err());
        // Escaping with .. resolves first.
        assert!(s.check(&dl.join("../.ssh")).is_err());
    }

    #[test]
    fn symlink_out_of_downloads_is_judged_by_target() {
        let t = tempfile::tempdir().unwrap();
        let boot = t.path().join("boot");
        let other = t.path().join("other");
        let dl = boot.join("Downloads");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::create_dir_all(boot.join("secret")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink(boot.join("secret"), dl.join("sneaky")).unwrap();
        std::os::unix::fs::symlink(&other, dl.join("tonas")).unwrap();
        let s = fake(&boot, &other, vec![dl.clone()]);
        assert!(s.check(&dl.join("sneaky")).is_err());
        assert!(
            s.check(&dl.join("tonas")).is_ok(),
            "a link to another drive is that drive"
        );
    }

    #[test]
    fn home_itself_is_never_a_boot_folder() {
        for p in default_boot_folders() {
            assert_ne!(Some(p), dirs::home_dir());
        }
    }
}
