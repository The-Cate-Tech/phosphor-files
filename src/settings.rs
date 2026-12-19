// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Settings, saved as JSON in ~/.config/phosphor-fi/settings.json.
//! Nothing here ever leaves the machine.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "modern" or "system".
    pub look: String,
    pub show_hidden: bool,
    /// Listen for Phosphor on the local socket. Off by default.
    pub allow_phosphor: bool,
    /// Folders before files.
    pub folders_first: bool,
    /// Extra terminal command if Pt isn't installed, e.g. "konsole --workdir".
    pub terminal: String,
    pub width: i32,
    pub height: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            look: "modern".into(),
            show_hidden: false,
            allow_phosphor: false,
            folders_first: true,
            terminal: String::new(),
            width: 1100,
            height: 700,
        }
    }
}

pub fn path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-fi")
        .join("settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, j);
        }
    }
}
