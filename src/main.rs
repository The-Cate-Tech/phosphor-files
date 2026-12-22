// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! phosphor-fi — Phosphor Files. Open the window, or use it from the terminal:
//!
//!   phosphor-fi [FOLDER]              open a window (at FOLDER)
//!   phosphor-fi --drives [--json]     drives, and which one is the boot drive
//!   phosphor-fi --search QUERY [DIR…] forgiving name search (default: here)
//!   phosphor-fi --dupes DIR…          identical files across folders/drives
//!   phosphor-fi --scope               what Phosphor may touch on this machine
//!   phosphor-fi --cmd '<json>'        send one request to a running Files
//!   phosphor-fi --tool-schema         Phosphor's tools, as function definitions
//!   phosphor-fi --selftest            check drive detection and the scope
//!   phosphor-fi --version

use gtk::prelude::*;
use phosphor_fi::{bus, dupes, fuzzy, mounts, scope, search};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

fn help() -> String {
    include_str!("main.rs")
        .lines()
        .skip(3)
        .take(12)
        .map(|l| l.trim_start_matches("//!"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn print_drives(json: bool) {
    let d = mounts::current();
    if json {
        let v: Vec<_> = d
            .iter()
            .map(|d| serde_json::json!({"label": d.label, "mount_point": d.mount_point, "fstype": d.fstype, "source": d.source,
                "disks": d.disks, "boot": d.boot, "removable": d.removable, "network": d.network}))
            .collect();
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return;
    }
    for d in d {
        let tag = [
            (d.boot, "boot"),
            (d.removable, "removable"),
            (d.network, "network"),
        ]
        .iter()
        .filter(|(b, _)| *b)
        .map(|(_, t)| *t)
        .collect::<Vec<_>>()
        .join(",");
        println!(
            "{:<22} {:<32} {:<7} {:<24} {}",
            d.label,
            d.mount_point.display(),
            d.fstype,
            d.disks.iter().cloned().collect::<Vec<_>>().join("+"),
            tag
        );
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fail = |m: String| {
        eprintln!("phosphor-fi: {m}");
        ExitCode::FAILURE
    };
    match args.first().map(String::as_str) {
        Some("--version") | Some("-V") => {
            println!("Phosphor Files {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") => {
            println!("{}", help());
            ExitCode::SUCCESS
        }
        Some("--drives") => {
            print_drives(args.get(1).map(String::as_str) == Some("--json"));
            ExitCode::SUCCESS
        }
        Some("--scope") => {
            let s = scope::Scope::current();
            println!("Phosphor may use every drive below except the boot drive, and on the boot drive only:");
            for p in &s.boot_allowed {
                println!("  {}", p.display());
            }
            println!(
                "It can never delete permanently, and nothing moves until you press Apply in Files.\n"
            );
            print_drives(false);
            ExitCode::SUCCESS
        }
        Some("--search") => {
            let Some(q) = args.get(1) else {
                return fail("--search needs a query".into());
            };
            let roots: Vec<PathBuf> = if args.len() > 2 {
                args[2..].iter().map(PathBuf::from).collect()
            } else {
                vec![std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))]
            };
            let query = fuzzy::Query::parse(q);
            if query.is_empty() {
                return fail("empty query".into());
            }
            let hits = search::search(
                &roots,
                &query,
                &search::Options {
                    limit: 200,
                    ..Default::default()
                },
                &AtomicBool::new(false),
                |_| {},
            );
            for h in &hits {
                println!(
                    "{:.2}  {}{}",
                    h.score,
                    h.path.display(),
                    if h.is_dir { "/" } else { "" }
                );
            }
            if hits.is_empty() {
                eprintln!("no matches");
            }
            ExitCode::SUCCESS
        }
        Some("--dupes") => {
            if args.len() < 2 {
                return fail("--dupes needs one or more folders".into());
            }
            let roots: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
            let groups = dupes::find(
                &roots,
                &dupes::Options::default(),
                &AtomicBool::new(false),
                |s| {
                    if let dupes::Stage::Hashing { done, of } = s {
                        eprint!("\rhashing {done}/{of}   ");
                    }
                },
            );
            eprintln!();
            let mut wasted = 0;
            for g in &groups {
                wasted += g.wasted();
                println!("{} × {} bytes  ({})", g.paths.len(), g.size, &g.hash[..16]);
                for p in &g.paths {
                    println!("    {}", p.display());
                }
            }
            println!("{} groups, {} bytes could be freed", groups.len(), wasted);
            ExitCode::SUCCESS
        }
        Some("--tool-schema") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&bus::tool_schema()).unwrap()
            );
            ExitCode::SUCCESS
        }
        Some("--cmd") => {
            let Some(j) = args.get(1) else {
                return fail("--cmd needs a JSON request".into());
            };
            match bus::send(j) {
                Ok(r) => {
                    println!("{}", serde_json::to_string_pretty(&r).unwrap());
                    if r.ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => fail(e),
            }
        }
        Some("--selftest") => selftest(),
        Some(a) if a.starts_with('-') => fail(format!("unknown option {a}\n{}", help())),
        other => {
            // A path, or a file:// URI from a desktop launcher.
            let start = other.map(|a| {
                gtk::gio::File::for_commandline_arg(a)
                    .path()
                    .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
                    .unwrap_or_else(|| PathBuf::from(a))
            });
            let code = phosphor_fi::ui::run(start);
            if code == gtk::glib::ExitCode::SUCCESS {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn selftest() -> ExitCode {
    let mut ok = true;
    let entries = mounts::read_mountinfo();
    println!("mountinfo: {} entries", entries.len());
    ok &= !entries.is_empty();
    let boot = mounts::boot_disks(&entries, &mounts::Sysfs::default());
    println!(
        "boot disk(s): {}",
        if boot.is_empty() {
            "(none found — containers have no real disks)".into()
        } else {
            boot.iter().cloned().collect::<Vec<_>>().join(", ")
        }
    );
    print_drives(false);
    let s = scope::Scope::current();
    let etc = s.check(std::path::Path::new("/etc/passwd")).is_err();
    println!(
        "scope refuses /etc/passwd: {}",
        if etc { "yes" } else { "NO" }
    );
    ok &= etc;
    let q = fuzzy::Query::parse("fotos");
    let sa = q.score("Photos", true).is_some();
    println!(
        "fuzzy 'fotos' ~ 'Photos': {}",
        if sa { "yes" } else { "NO" }
    );
    ok &= sa;
    println!(
        "{}",
        if ok {
            "selftest: OK"
        } else {
            "selftest: FAILED"
        }
    );
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
