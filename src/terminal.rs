// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! "Open folder path in Pt": start Pt (Phosphor's terminal) in a folder.
//! If Pt isn't installed, the terminal from Preferences is used, then
//! Ptyxis, GNOME Terminal, Konsole. Inside a Flatpak the terminal is started
//! on the host with flatpak-spawn.

use std::path::Path;
use std::process::Command;

/// How each known terminal is told which folder to start in.
pub fn candidates(dir: &Path, custom: &str) -> Vec<Vec<String>> {
    let d = dir.to_string_lossy().into_owned();
    let mut v: Vec<Vec<String>> = vec![vec!["pt-term".into(), format!("--working-directory={d}")]];
    if !custom.trim().is_empty() {
        let mut c: Vec<String> = custom.split_whitespace().map(String::from).collect();
        c.push(d.clone());
        v.push(c);
    }
    v.push(vec![
        "ptyxis".into(),
        "--new-window".into(),
        format!("--working-directory={d}"),
    ]);
    v.push(vec![
        "gnome-terminal".into(),
        format!("--working-directory={d}"),
    ]);
    v.push(vec!["konsole".into(), "--workdir".into(), d.clone()]);
    v.push(vec![
        "xfce4-terminal".into(),
        format!("--working-directory={d}"),
    ]);
    v
}

fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

fn on_path(bin: &str) -> bool {
    if in_flatpak() {
        return Command::new("flatpak-spawn")
            .args(["--host", "which", bin])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
    }
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

/// Returns the terminal that was started, or why none could be.
pub fn open_in_terminal(dir: &Path, custom: &str) -> Result<String, String> {
    for argv in candidates(dir, custom) {
        if !on_path(&argv[0]) {
            continue;
        }
        let mut cmd = if in_flatpak() {
            let mut c = Command::new("flatpak-spawn");
            c.arg("--host")
                .arg(format!("--directory={}", dir.display()))
                .args(&argv);
            c
        } else {
            let mut c = Command::new(&argv[0]);
            c.args(&argv[1..]).current_dir(dir);
            c
        };
        return cmd
            .spawn()
            .map(|_| argv[0].clone())
            .map_err(|e| format!("{}: {e}", argv[0]));
    }
    Err("No terminal found. Install Pt (pt-term), or set one in Preferences.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pt_comes_first_with_the_folder() {
        let c = candidates(Path::new("/mnt/My Drive"), "");
        assert_eq!(
            c[0],
            vec![
                "pt-term".to_string(),
                "--working-directory=/mnt/My Drive".to_string()
            ]
        );
        let c = candidates(Path::new("/x"), "alacritty --working-directory");
        assert_eq!(c[1], vec!["alacritty", "--working-directory", "/x"]);
    }
}
