// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Organize plans: Phosphor proposes, you approve.
//!
//! A plan is a list of moves (and, optionally, files to send to Trash).
//! Phosphor can only *submit* a plan. Files checks every path against the
//! scope, shows the plan in a preview window, and changes nothing until you
//! press Apply. Every applied plan is written to a journal, so one click
//! puts everything back (Undo), including files that went to Trash.
//!
//! Rules: never overwrite (a destination that exists is an error, not a
//! replace), never delete permanently, never move a folder into itself.

use crate::scope::Scope;
use gtk::gio;
use gtk::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// Who made it: "phosphor" or "fi".
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub moves: Vec<Move>,
    #[serde(default)]
    pub trash: Vec<PathBuf>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty() && self.trash.is_empty()
    }
}

/// Check a plan. `scope` is Some for plans from Phosphor (fenced), None for
/// plans you made in Files yourself. Returns the plan with resolved paths, or
/// every problem found.
pub fn validate(plan: &Plan, scope: Option<&Scope>) -> Result<Plan, Vec<String>> {
    let mut problems = Vec::new();
    let mut out = plan.clone();
    out.moves.clear();
    out.trash.clear();
    let check = |p: &Path, problems: &mut Vec<String>| -> Option<PathBuf> {
        match scope {
            Some(s) => s.check(p).map_err(|d| problems.push(d.0)).ok(),
            None => crate::scope::resolve(p)
                .map_err(|d| problems.push(d.0))
                .ok(),
        }
    };
    let mut dests = HashSet::new();
    let mut sources = HashSet::new();
    for m in &plan.moves {
        let (Some(from), Some(to)) = (check(&m.from, &mut problems), check(&m.to, &mut problems))
        else {
            continue;
        };
        if std::fs::symlink_metadata(&m.from).is_err() {
            problems.push(format!("{} doesn't exist", m.from.display()));
            continue;
        }
        if to == from {
            continue; // already there
        }
        if std::fs::symlink_metadata(&to).is_ok() {
            problems.push(format!(
                "{} already exists (Files never overwrites)",
                to.display()
            ));
            continue;
        }
        if to.starts_with(&from) {
            problems.push(format!("can't move {} into itself", from.display()));
            continue;
        }
        if !dests.insert(to.clone()) {
            problems.push(format!("two things would move to {}", to.display()));
            continue;
        }
        if !sources.insert(from.clone()) {
            problems.push(format!("{} is moved twice", from.display()));
            continue;
        }
        out.moves.push(Move { from, to });
    }
    for t in &plan.trash {
        if let Some(p) = check(t, &mut problems) {
            if std::fs::symlink_metadata(&p).is_err() {
                problems.push(format!("{} doesn't exist", t.display()));
            } else if sources.contains(&p) {
                problems.push(format!("{} is both moved and trashed", t.display()));
            } else {
                out.trash.push(p);
            }
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub plan_id: String,
    pub title: String,
    pub applied_at: u64,
    pub moved: Vec<Move>,
    pub trashed: Vec<PathBuf>,
    pub dirs_created: Vec<PathBuf>,
    #[serde(default)]
    pub undone: bool,
    /// Set if applying stopped part-way; what's listed above did happen.
    #[serde(default)]
    pub error: Option<String>,
}

pub fn journal_dir() -> PathBuf {
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-fi")
        .join("journal")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Move one thing, across drives if needed (copy, then remove the source
/// only after the copy is complete).
pub fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy_tree(from, to)?;
            remove_tree(from)
        }
        Err(e) => Err(e),
    }
}

pub fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let m = std::fs::symlink_metadata(from)?;
    if m.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
    } else if m.is_dir() {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        std::fs::set_permissions(to, m.permissions())
    } else {
        std::fs::copy(from, to)?;
        let f = std::fs::File::options().write(true).open(to)?;
        f.sync_all()?;
        if let Ok(t) = m.modified() {
            let _ = f.set_modified(t);
        }
        Ok(())
    }
}

fn remove_tree(p: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(p)?.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    }
}

/// Apply a validated plan and write its journal. Stops at the first error;
/// the journal then records what was done so it can be undone.
pub fn apply(plan: &Plan, journal_dir: &Path) -> Journal {
    let mut j = Journal {
        plan_id: plan.id.clone(),
        title: plan.title.clone(),
        applied_at: now(),
        ..Default::default()
    };
    'run: {
        for m in &plan.moves {
            if let Some(parent) = m.to.parent() {
                // Record each folder we create, outermost first.
                let mut missing = Vec::new();
                let mut p = parent.to_path_buf();
                while !p.exists() {
                    missing.push(p.clone());
                    if !p.pop() {
                        break;
                    }
                }
                for d in missing.into_iter().rev() {
                    if let Err(e) = std::fs::create_dir(&d) {
                        j.error = Some(format!("couldn't create {}: {e}", d.display()));
                        break 'run;
                    }
                    j.dirs_created.push(d);
                }
            }
            if std::fs::symlink_metadata(&m.to).is_ok() {
                j.error = Some(format!(
                    "{} appeared before Files got to it; stopped",
                    m.to.display()
                ));
                break 'run;
            }
            if let Err(e) = move_path(&m.from, &m.to) {
                j.error = Some(format!("couldn't move {}: {e}", m.from.display()));
                break 'run;
            }
            j.moved.push(m.clone());
        }
        for t in &plan.trash {
            if let Err(e) = gio::File::for_path(t).trash(gio::Cancellable::NONE) {
                j.error = Some(format!("couldn't send {} to Trash: {e}", t.display()));
                break 'run;
            }
            j.trashed.push(t.clone());
        }
    }
    save_journal(&j, journal_dir);
    j
}

fn journal_file(j: &Journal, dir: &Path) -> PathBuf {
    let safe: String = j
        .plan_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    dir.join(format!(
        "{}-{}.json",
        j.applied_at,
        if safe.is_empty() { "plan" } else { &safe }
    ))
}

pub fn save_journal(j: &Journal, dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(s) = serde_json::to_string_pretty(j) {
        let _ = std::fs::write(journal_file(j, dir), s);
    }
}

/// Journals, newest first.
pub fn journals(dir: &Path) -> Vec<Journal> {
    let mut v: Vec<(PathBuf, Journal)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let j = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
            Some((p, j))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, j)| j).collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The Trash folders that could hold `orig` (freedesktop.org Trash spec):
/// the home Trash, and `.Trash-$UID` / `.Trash/$UID` at the top of the
/// drive it was on. Each comes with the folder relative paths start from.
fn trash_dirs(orig: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut v = Vec::new();
    if let Some(d) = dirs::data_local_dir() {
        v.push((d.join("Trash"), PathBuf::from("/")));
    }
    let uid = unsafe { libc::getuid() };
    let top = crate::mounts::read_mountinfo()
        .into_iter()
        .map(|e| e.mount_point)
        .filter(|mp| orig.starts_with(mp))
        .max_by_key(|mp| mp.as_os_str().len());
    if let Some(top) = top {
        v.push((top.join(format!(".Trash-{uid}")), top.clone()));
        v.push((top.join(".Trash").join(uid.to_string()), top));
    }
    v
}

/// Every Trash folder this user has right now: the home Trash and the
/// `.Trash-$UID` / `.Trash/$UID` folders at the top of each mounted drive
/// (freedesktop.org Trash spec). Only folders that exist are returned.
pub fn all_trash_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = dirs::data_local_dir() {
        v.push(d.join("Trash"));
    }
    let uid = unsafe { libc::getuid() };
    for mp in crate::mounts::read_mountinfo()
        .into_iter()
        .map(|e| e.mount_point)
    {
        v.push(mp.join(format!(".Trash-{uid}")));
        v.push(mp.join(".Trash").join(uid.to_string()));
    }
    v.sort();
    v.dedup();
    v.retain(|d| d.join("files").is_dir());
    v
}

/// True when nothing is waiting in any Trash folder.
pub fn trash_is_empty() -> bool {
    trash_is_empty_in(&all_trash_dirs())
}

fn trash_is_empty_in(dirs: &[PathBuf]) -> bool {
    dirs.iter().all(|d| {
        std::fs::read_dir(d.join("files"))
            .map(|mut r| r.next().is_none())
            .unwrap_or(true)
    })
}

/// Deletes everything in every Trash folder for good. Returns how many
/// items were removed and any that couldn't be.
pub fn empty_trash() -> (usize, Vec<String>) {
    empty_trash_in(&all_trash_dirs())
}

fn empty_trash_in(dirs: &[PathBuf]) -> (usize, Vec<String>) {
    let (mut n, mut problems) = (0, Vec::new());
    for d in dirs {
        for sub in ["files", "info", "expunged"] {
            let Ok(rd) = std::fs::read_dir(d.join(sub)) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                match remove_tree(&p) {
                    Ok(()) if sub == "files" => n += 1,
                    Ok(()) => {}
                    Err(err) => problems.push(format!("{}: {err}", p.display())),
                }
            }
        }
        let _ = std::fs::remove_file(d.join("directorysizes"));
    }
    (n, problems)
}

/// True when `f` is a Trash folder (trash:/// or a Trash `files` folder).
pub fn is_trash_location(uri: &str, path: Option<&Path>) -> bool {
    uri.starts_with("trash:")
        || path.is_some_and(|p| {
            p.ends_with("files")
                && p.parent().is_some_and(|t| {
                    let n = t
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    n == "Trash"
                        || n.starts_with(".Trash-")
                        || t.parent().is_some_and(|g| g.ends_with(".Trash"))
                })
        })
}

/// Put a trashed file back where it was (the newest Trash entry for that
/// path). Works straight on the Trash folders, so it doesn't need GVfs.
pub fn restore_from_trash(orig: &Path) -> Result<(), String> {
    let mut best: Option<(String, PathBuf, PathBuf)> = None; // (date, info file, payload)
    for (dir, top) in trash_dirs(orig) {
        let Ok(rd) = std::fs::read_dir(dir.join("info")) else {
            continue;
        };
        for e in rd.flatten() {
            let ip = e.path();
            if ip.extension().and_then(|x| x.to_str()) != Some("trashinfo") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&ip) else {
                continue;
            };
            let mut path = None;
            let mut date = String::new();
            for line in text.lines() {
                if let Some(p) = line.strip_prefix("Path=") {
                    path = Some(percent_decode(p));
                } else if let Some(d) = line.strip_prefix("DeletionDate=") {
                    date = d.to_string();
                }
            }
            let Some(path) = path else { continue };
            let full = if path.starts_with('/') {
                PathBuf::from(path)
            } else {
                top.join(path)
            };
            if full != orig {
                continue;
            }
            let stem = ip.file_stem().map(|s| s.to_os_string()).unwrap_or_default();
            let payload = dir.join("files").join(stem);
            if best.as_ref().map(|(d, _, _)| date > *d).unwrap_or(true)
                && std::fs::symlink_metadata(&payload).is_ok()
            {
                best = Some((date, ip, payload));
            }
        }
    }
    let (_, info, payload) =
        best.ok_or_else(|| format!("{} isn't in Trash any more", orig.display()))?;
    if std::fs::symlink_metadata(orig).is_ok() {
        return Err(format!(
            "{} exists again; left the trashed copy in Trash",
            orig.display()
        ));
    }
    if let Some(p) = orig.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    move_path(&payload, orig).map_err(|e| format!("couldn't restore {}: {e}", orig.display()))?;
    let _ = std::fs::remove_file(info);
    Ok(())
}

/// Undo a journal: moves go back in reverse order, Trash is restored, the
/// folders the plan created are removed if they're empty again.
pub fn undo(j: &Journal, dir: &Path) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    for t in j.trashed.iter().rev() {
        if let Err(e) = restore_from_trash(t) {
            problems.push(e);
        }
    }
    for m in j.moved.iter().rev() {
        if std::fs::symlink_metadata(&m.from).is_ok() {
            problems.push(format!(
                "{} exists again, left {} where it is",
                m.from.display(),
                m.to.display()
            ));
            continue;
        }
        if let Err(e) = move_path(&m.to, &m.from) {
            problems.push(format!("couldn't move {} back: {e}", m.to.display()));
        }
    }
    for d in j.dirs_created.iter().rev() {
        let _ = std::fs::remove_dir(d); // only succeeds if empty
    }
    let mut done = j.clone();
    done.undone = true;
    let _ = std::fs::write(
        journal_file(&done, dir),
        serde_json::to_string_pretty(&done).unwrap_or_default(),
    );
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Files's own simple proposal: sort the loose files in one folder into
/// Pictures / Videos / Audio / Documents / Archives / Code subfolders.
/// It's a proposal like any other: you see it before anything moves.
pub fn propose_by_type(dir: &Path) -> Plan {
    use crate::fuzzy::Kind;
    let mut plan = Plan {
        id: format!("tidy-{}", now()),
        title: format!(
            "Tidy {} by type",
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir.display().to_string())
        ),
        source: "fi".into(),
        ..Default::default()
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return plan;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let folder = match crate::fuzzy::extension(&name).and_then(Kind::of_extension) {
            Some(Kind::Image) => "Pictures",
            Some(Kind::Video) => "Videos",
            Some(Kind::Audio) => "Audio",
            Some(Kind::Document) => "Documents",
            Some(Kind::Archive) => "Archives",
            Some(Kind::Code) => "Code",
            _ => continue,
        };
        let to = dir.join(folder).join(&name);
        if !to.exists() {
            plan.moves.push(Move { from: e.path(), to });
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        std::fs::write(r.join("a.jpg"), "img").unwrap();
        std::fs::write(r.join("b.mov"), "vid").unwrap();
        std::fs::write(r.join("c.pdf"), "doc").unwrap();
        std::fs::write(r.join("notes"), "no ext").unwrap();
        std::fs::create_dir(r.join("Pictures")).unwrap();
        t
    }

    #[test]
    fn tidy_apply_undo_round_trip() {
        let t = tree();
        let r = std::fs::canonicalize(t.path()).unwrap();
        let jd = r.join(".journal");
        let plan = propose_by_type(&r);
        assert_eq!(plan.moves.len(), 3);
        let plan = validate(&plan, None).unwrap();
        let j = apply(&plan, &jd);
        assert!(j.error.is_none());
        assert!(r.join("Pictures/a.jpg").exists());
        assert!(r.join("Videos/b.mov").exists());
        assert!(r.join("Documents/c.pdf").exists());
        assert!(r.join("notes").exists());
        assert_eq!(j.dirs_created, vec![r.join("Videos"), r.join("Documents")]);
        assert_eq!(journals(&jd).len(), 1);

        undo(&j, &jd).unwrap();
        assert!(r.join("a.jpg").exists() && r.join("b.mov").exists() && r.join("c.pdf").exists());
        assert!(!r.join("Videos").exists() && !r.join("Documents").exists());
        assert!(
            r.join("Pictures").exists(),
            "a folder that was already there stays"
        );
        assert!(journals(&jd)[0].undone);
    }

    #[test]
    fn validation_catches_problems() {
        let t = tree();
        let r = t.path();
        let plan = Plan {
            moves: vec![
                Move {
                    from: r.join("a.jpg"),
                    to: r.join("c.pdf"),
                }, // overwrite
                Move {
                    from: r.join("missing.txt"),
                    to: r.join("x.txt"),
                }, // missing
                Move {
                    from: r.join("Pictures"),
                    to: r.join("Pictures/sub"),
                }, // into itself
                Move {
                    from: r.join("b.mov"),
                    to: r.join("z"),
                },
                Move {
                    from: r.join("notes"),
                    to: r.join("z"),
                }, // same dest
            ],
            ..Default::default()
        };
        let errs = validate(&plan, None).unwrap_err();
        assert_eq!(errs.len(), 4, "{errs:#?}");
        assert!(errs.iter().any(|e| e.contains("never overwrites")));
        assert!(errs.iter().any(|e| e.contains("into itself")));
        assert!(errs.iter().any(|e| e.contains("two things")));
    }

    #[test]
    fn trash_and_restore_without_gvfs() {
        let home = dirs::home_dir().unwrap().join(".cache/phosphor-fi-test");
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let f = home.join("Dad's file 50%.txt");
        std::fs::write(&f, "keep me").unwrap();
        gio::File::for_path(&f)
            .trash(gio::Cancellable::NONE)
            .unwrap();
        assert!(!f.exists());
        restore_from_trash(&f).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "keep me");
        assert!(restore_from_trash(&f).is_err(), "nothing left in Trash");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn percent() {
        assert_eq!(percent_decode("/a%20b/50%25"), "/a b/50%");
    }

    #[test]
    fn plan_json_from_phosphor() {
        let p: Plan =
            serde_json::from_str(r#"{"title":"Sort","moves":[{"from":"/a","to":"/b"}]}"#).unwrap();
        assert_eq!(p.moves.len(), 1);
        assert!(p.trash.is_empty());
    }

    #[test]
    fn cross_device_style_copy_keeps_tree() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        std::fs::create_dir_all(r.join("src/inner")).unwrap();
        std::fs::write(r.join("src/inner/f.txt"), "data").unwrap();
        std::os::unix::fs::symlink("inner/f.txt", r.join("src/link")).unwrap();
        copy_tree(&r.join("src"), &r.join("dst")).unwrap();
        remove_tree(&r.join("src")).unwrap();
        assert_eq!(
            std::fs::read_to_string(r.join("dst/inner/f.txt")).unwrap(),
            "data"
        );
        assert_eq!(
            std::fs::read_link(r.join("dst/link")).unwrap(),
            PathBuf::from("inner/f.txt")
        );
        assert!(!r.join("src").exists());
    }

    #[test]
    fn emptying_trash_clears_files_and_info() {
        let t = tempfile::tempdir().unwrap();
        let tr = t.path().join("Trash");
        std::fs::create_dir_all(tr.join("files/dir")).unwrap();
        std::fs::create_dir_all(tr.join("info")).unwrap();
        std::fs::write(tr.join("files/a.txt"), "x").unwrap();
        std::fs::write(tr.join("files/dir/b.txt"), "y").unwrap();
        std::fs::write(tr.join("info/a.txt.trashinfo"), "[Trash Info]").unwrap();
        let dirs = vec![tr.clone()];
        assert!(!trash_is_empty_in(&dirs));
        let (n, p) = empty_trash_in(&dirs);
        assert_eq!((n, p.len()), (2, 0));
        assert!(trash_is_empty_in(&dirs));
        assert!(
            tr.join("files").is_dir() && tr.join("info").is_dir(),
            "the Trash itself stays"
        );
        assert_eq!(std::fs::read_dir(tr.join("info")).unwrap().count(), 0);
        assert!(is_trash_location("file:///x", Some(&tr.join("files"))));
        assert!(is_trash_location("trash:///", None));
        assert!(!is_trash_location(
            "file:///home/u/files",
            Some(Path::new("/home/u/files"))
        ));
    }
}
