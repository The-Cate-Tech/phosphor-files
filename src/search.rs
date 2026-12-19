// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Walk a folder and everything under it, scoring names with `fuzzy`.
//! Runs on a worker thread; `cancel` stops it between entries.

use crate::fuzzy::Query;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub is_dir: bool,
    pub score: f32,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub hidden: bool,
    pub limit: usize,
    /// Stay on the filesystem each root is on (so searching / doesn't
    /// wander into every other drive).
    pub one_filesystem: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            hidden: false,
            limit: 500,
            one_filesystem: false,
        }
    }
}

fn skip_dir(p: &Path) -> bool {
    let s = p.to_string_lossy();
    ["/proc", "/sys", "/dev", "/run/user"]
        .iter()
        .any(|x| s == *x || s.starts_with(&format!("{x}/")))
}

/// Search `roots`. `progress` gets the number of entries looked at, every
/// few thousand. Results are best first.
pub fn search(
    roots: &[PathBuf],
    query: &Query,
    opts: &Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize),
) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    let mut seen = 0usize;
    for root in roots {
        let walker = walkdir::WalkDir::new(root)
            .follow_links(false)
            .same_file_system(opts.one_filesystem)
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                let hidden = e.file_name().to_string_lossy().starts_with('.');
                (opts.hidden || !hidden) && !(e.file_type().is_dir() && skip_dir(e.path()))
            });
        for e in walker.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return finish(hits, opts.limit);
            }
            seen += 1;
            if seen.is_multiple_of(4096) {
                progress(seen);
            }
            let name = e.file_name().to_string_lossy();
            let is_dir = e.file_type().is_dir();
            if let Some(score) = query.score(&name, is_dir) {
                let size = if is_dir {
                    0
                } else {
                    e.metadata().map(|m| m.len()).unwrap_or(0)
                };
                hits.push(Hit {
                    path: e.into_path(),
                    is_dir,
                    score,
                    size,
                });
                // Keep memory bounded on huge drives.
                if hits.len() > opts.limit * 4 {
                    hits = finish(hits, opts.limit * 2);
                }
            }
        }
    }
    progress(seen);
    finish(hits, opts.limit)
}

fn finish(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            // Shallower paths first among equals: they're usually the one.
            .then(
                a.path
                    .components()
                    .count()
                    .cmp(&b.path.components().count()),
            )
            .then(a.path.cmp(&b.path))
    });
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_in_subfolders_best_first() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        std::fs::create_dir_all(r.join("2024/Summer")).unwrap();
        std::fs::create_dir_all(r.join(".hidden")).unwrap();
        std::fs::write(r.join("2024/Summer/beach trip.jpg"), "x").unwrap();
        std::fs::write(r.join("2024/beech tree.jpg"), "x").unwrap();
        std::fs::write(r.join(".hidden/beach.jpg"), "x").unwrap();
        std::fs::write(r.join("taxes.pdf"), "x").unwrap();
        let q = Query::parse("beach");
        let hits = search(
            &[r.to_path_buf()],
            &q,
            &Options::default(),
            &AtomicBool::new(false),
            |_| {},
        );
        let names: Vec<_> = hits
            .iter()
            .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names[0], "beach trip.jpg");
        assert!(
            names.contains(&"beech tree.jpg".to_string()),
            "sounds alike"
        );
        assert!(!names.contains(&".hidden".to_string()));
        assert!(
            !names.iter().any(|n| n == "beach.jpg"),
            "hidden folders skipped by default"
        );
        let with_hidden = search(
            &[r.to_path_buf()],
            &q,
            &Options {
                hidden: true,
                ..Default::default()
            },
            &AtomicBool::new(false),
            |_| {},
        );
        assert!(with_hidden
            .iter()
            .any(|h| h.path.ends_with(".hidden/beach.jpg")));
    }

    #[test]
    fn cancel_stops() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a"), "x").unwrap();
        let hits = search(
            &[t.path().to_path_buf()],
            &Query::parse("a"),
            &Options::default(),
            &AtomicBool::new(true),
            |_| {},
        );
        assert!(hits.is_empty());
    }
}
