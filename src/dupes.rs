// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Duplicate files across folders and drives.
//!
//! Three passes so big libraries stay quick:
//!   1. group by exact size (free: it's in the directory listing);
//!   2. within a size, hash the first and last 64 KiB;
//!   3. only files that still collide get a full BLAKE3 hash.
//!
//! Hard links to the same file are one file, not duplicates, and symlinks
//! are never followed. Nothing is deleted here: this only reports.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const EDGE: u64 = 64 * 1024;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Group {
    pub size: u64,
    pub hash: String,
    pub paths: Vec<PathBuf>,
}

impl Group {
    /// Bytes freed if all but one copy went away.
    pub fn wasted(&self) -> u64 {
        self.size * (self.paths.len() as u64 - 1)
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub min_size: u64,
    pub hidden: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            min_size: 1,
            hidden: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Scanning(usize),
    Hashing { done: usize, of: usize },
}

fn edge_hash(p: &Path, size: u64) -> std::io::Result<[u8; 32]> {
    let mut f = std::fs::File::open(p)?;
    let mut h = blake3::Hasher::new();
    h.update(&size.to_le_bytes());
    let mut buf = vec![0u8; EDGE.min(size) as usize];
    f.read_exact(&mut buf)?;
    h.update(&buf);
    if size > EDGE * 2 {
        f.seek(SeekFrom::End(-(EDGE as i64)))?;
        f.read_exact(&mut buf)?;
        h.update(&buf);
    }
    Ok(*h.finalize().as_bytes())
}

fn full_hash(p: &Path, cancel: &AtomicBool) -> std::io::Result<blake3::Hash> {
    let mut f = std::fs::File::open(p)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize())
}

pub fn find(
    roots: &[PathBuf],
    opts: &Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Stage),
) -> Vec<Group> {
    // 1. sizes
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut inodes: HashSet<(u64, u64)> = HashSet::new();
    let mut seen = 0usize;
    for root in roots {
        let walker = walkdir::WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0 || opts.hidden || !e.file_name().to_string_lossy().starts_with('.')
            });
        for e in walker.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            if !e.file_type().is_file() {
                continue;
            }
            seen += 1;
            if seen.is_multiple_of(4096) {
                progress(Stage::Scanning(seen));
            }
            let Ok(m) = e.metadata() else { continue };
            if m.len() < opts.min_size || !inodes.insert((m.dev(), m.ino())) {
                continue;
            }
            by_size.entry(m.len()).or_default().push(e.into_path());
        }
    }
    progress(Stage::Scanning(seen));
    let candidates: Vec<(u64, Vec<PathBuf>)> =
        by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    let total: usize = candidates.iter().map(|(_, v)| v.len()).sum();
    let mut done = 0usize;

    let mut groups = Vec::new();
    for (size, paths) in candidates {
        // 2. edges
        let mut by_edge: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
        for p in paths {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            done += 1;
            if done.is_multiple_of(64) {
                progress(Stage::Hashing { done, of: total });
            }
            if let Ok(h) = edge_hash(&p, size) {
                by_edge.entry(h).or_default().push(p);
            }
        }
        // 3. full hash (files of 128 KiB or less were already read whole).
        for (edge, paths) in by_edge.into_iter().filter(|(_, v)| v.len() > 1) {
            if size <= EDGE * 2 {
                groups.push(Group {
                    size,
                    hash: hex(&edge),
                    paths,
                });
                continue;
            }
            let mut by_full: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for p in paths {
                match full_hash(&p, cancel) {
                    Ok(h) => by_full.entry(h.to_hex().to_string()).or_default().push(p),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => return Vec::new(),
                    Err(_) => {}
                }
            }
            for (hash, paths) in by_full.into_iter().filter(|(_, v)| v.len() > 1) {
                groups.push(Group { size, hash, paths });
            }
        }
    }
    progress(Stage::Hashing {
        done: total,
        of: total,
    });
    for g in &mut groups {
        g.paths.sort();
    }
    groups.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then(a.paths.cmp(&b.paths)));
    groups
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_dupes_across_roots_skips_hardlinks_and_near_misses() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("driveA");
        let b = t.path().join("driveB");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        // Big files: same edges, different middle → NOT duplicates.
        let mut big1 = vec![7u8; 300_000];
        let mut big2 = big1.clone();
        big2[150_000] = 9;
        std::fs::write(a.join("movie.mkv"), &big1).unwrap();
        std::fs::write(b.join("movie copy.mkv"), &big1).unwrap();
        std::fs::write(b.join("movie edit.mkv"), &big2).unwrap();
        big1[0] = 1;
        std::fs::write(b.join("other.mkv"), &big1).unwrap();
        // Small dupes.
        std::fs::write(a.join("note.txt"), "hello").unwrap();
        std::fs::write(b.join("note (1).txt"), "hello").unwrap();
        // A hard link is the same file.
        std::fs::hard_link(a.join("note.txt"), a.join("note-link.txt")).unwrap();
        // Empty files are ignored.
        std::fs::write(a.join("e1"), "").unwrap();
        std::fs::write(b.join("e2"), "").unwrap();

        let g = find(
            &[a.clone(), b.clone()],
            &Options::default(),
            &AtomicBool::new(false),
            |_| {},
        );
        assert_eq!(g.len(), 2, "{g:#?}");
        assert_eq!(g[0].size, 300_000);
        assert_eq!(
            g[0].paths,
            vec![a.join("movie.mkv"), b.join("movie copy.mkv")]
        );
        assert_eq!(g[0].wasted(), 300_000);
        assert_eq!(g[1].paths.len(), 2, "the hard link isn't a third copy");
    }
}
