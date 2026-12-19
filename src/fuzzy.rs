// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Forgiving name matching.
//!
//! A name matches when it is close enough in any of these ways, best first:
//!   * the same, or contains what you typed          ("tax" → "2025 taxes.pdf")
//!   * each word you typed starts a word in the name ("sum vid" → "Summer video")
//!   * small typos (Damerau-Levenshtein: swaps, missing or extra letters)
//!     ("recieved" → "received")
//!   * sounds the same (Double Metaphone)            ("fotos" → "Photos",
//!     "jon" → "John", "nite" → "Night")
//!   * shares most letter triples (trigrams)          ("halowen" → "Halloween")
//!
//! Numbers are never fuzzed: "2019" does not match "2018".
//!
//! A query may also carry filters: `type:video` (or image, photo, audio,
//! music, doc, archive, code, folder) and `ext:rw2`. With only filters, every
//! file of that type matches.

use rphonetic::DoubleMetaphone;
use std::collections::HashSet;
use std::sync::OnceLock;

/// Camera RAW extensions (`type:raw`).
pub const RAW: &[&str] = &[
    "rw2", "dng", "cr2", "cr3", "nef", "arw", "orf", "raf", "srw", "pef",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Code,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s.to_lowercase().as_str() {
            "folder" | "folders" | "dir" | "directory" => Kind::Folder,
            "image" | "images" | "photo" | "photos" | "picture" | "pictures" | "pic" | "raw" => {
                Kind::Image
            }
            "video" | "videos" | "movie" | "movies" | "film" | "clip" => Kind::Video,
            "audio" | "music" | "song" | "songs" | "sound" => Kind::Audio,
            "doc" | "docs" | "document" | "documents" | "text" | "pdf" => Kind::Document,
            "archive" | "archives" | "zip" | "iso" => Kind::Archive,
            "code" | "source" | "script" => Kind::Code,
            _ => return None,
        })
    }

    pub fn of_extension(ext: &str) -> Option<Kind> {
        let e = ext.to_ascii_lowercase();
        let e = e.as_str();
        const IMG: &[&str] = &[
            "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif",
            "svg", "rw2", "dng", "cr2", "cr3", "nef", "arw", "orf", "raf", "psd", "xcf", "kra",
        ];
        const VID: &[&str] = &[
            "mp4", "mov", "mkv", "avi", "webm", "m4v", "mts", "m2ts", "wmv", "flv", "mpg", "mpeg",
            "ts", "vob", "braw", "mxf",
        ];
        const AUD: &[&str] = &[
            "mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma", "aiff", "aif", "alac",
        ];
        const DOC: &[&str] = &[
            "pdf", "txt", "md", "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx",
            "odp", "epub", "csv", "fdx", "fountain",
        ];
        const ARC: &[&str] = &[
            "zip", "tar", "gz", "tgz", "xz", "zst", "bz2", "7z", "rar", "iso", "img", "appimage",
            "rpm", "deb", "flatpak",
        ];
        const CODE: &[&str] = &[
            "rs", "py", "sh", "c", "h", "cpp", "hpp", "js", "ts", "html", "css", "json", "toml",
            "yaml", "yml", "go", "java", "kt", "lua", "rb",
        ];
        for (list, k) in [
            (IMG, Kind::Image),
            (VID, Kind::Video),
            (AUD, Kind::Audio),
            (DOC, Kind::Document),
            (ARC, Kind::Archive),
            (CODE, Kind::Code),
        ] {
            if list.contains(&e) {
                return Some(k);
            }
        }
        None
    }
}

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub text: String,
    words: Vec<String>,
    pub kinds: HashSet<Kind>,
    pub exts: HashSet<String>,
}

impl Query {
    pub fn parse(s: &str) -> Query {
        let mut q = Query::default();
        let mut text = Vec::new();
        for w in s.split_whitespace() {
            if let Some(t) = w.strip_prefix("type:").or_else(|| w.strip_prefix("kind:")) {
                if t.eq_ignore_ascii_case("raw") {
                    // Camera RAW only, not every picture.
                    q.exts.extend(RAW.iter().map(|e| e.to_string()));
                    continue;
                }
                if let Some(k) = Kind::parse(t) {
                    q.kinds.insert(k);
                    continue;
                }
            }
            if let Some(e) = w.strip_prefix("ext:") {
                q.exts
                    .insert(e.trim_start_matches('.').to_ascii_lowercase());
                continue;
            }
            text.push(w);
        }
        q.text = normalize(&text.join(" "));
        q.words = words(&q.text);
        q
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.kinds.is_empty() && self.exts.is_empty()
    }

    /// Does the type filter let this name through?
    pub fn type_ok(&self, name: &str, is_dir: bool) -> bool {
        let ext = if is_dir { None } else { extension(name) };
        if !self.exts.is_empty()
            && !ext
                .map(|e| self.exts.contains(&e.to_ascii_lowercase()))
                .unwrap_or(false)
        {
            return false;
        }
        if self.kinds.is_empty() {
            return true;
        }
        let k = if is_dir {
            Some(Kind::Folder)
        } else {
            ext.and_then(Kind::of_extension)
        };
        k.map(|k| self.kinds.contains(&k)).unwrap_or(false)
    }

    /// Score 0..=1 (None = not a match).
    pub fn score(&self, name: &str, is_dir: bool) -> Option<f32> {
        if !self.type_ok(name, is_dir) {
            return None;
        }
        if self.words.is_empty() {
            return Some(0.5);
        }
        let stem = if is_dir { name } else { stem(name) };
        let n = normalize(stem);
        let full = normalize(name);
        if n == self.text || full == self.text {
            return Some(1.0);
        }
        if n.starts_with(&self.text) {
            return Some(0.97);
        }
        if full.contains(&self.text) {
            return Some(0.93);
        }
        let nw = words(&n);
        if nw.is_empty() {
            return None;
        }
        let mut total = 0.0f32;
        for qw in &self.words {
            let best = nw.iter().map(|w| word_score(qw, w)).fold(0.0f32, f32::max);
            if best < 0.6 {
                // Every word you typed has to be there in some form…
                // unless the whole thing is close as a string.
                let tri = trigram_similarity(&self.text, &n);
                return (tri >= 0.45).then_some(0.5 + tri * 0.3);
            }
            total += best;
        }
        Some((total / self.words.len() as f32) * 0.9)
    }
}

pub fn extension(name: &str) -> Option<&str> {
    let (s, e) = name.rsplit_once('.')?;
    (!s.is_empty() && !e.is_empty() && e.len() <= 10).then_some(e)
}

pub fn stem(name: &str) -> &str {
    match extension(name) {
        Some(e) => &name[..name.len() - e.len() - 1],
        None => name,
    }
}

/// Lowercase, separators to spaces, camelCase split.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_lower = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if c.is_uppercase() && prev_lower {
                out.push(' ');
            }
            prev_lower = c.is_lowercase() || c.is_ascii_digit();
            out.extend(c.to_lowercase());
        } else {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            prev_lower = false;
        }
    }
    out.trim_end().to_string()
}

fn words(s: &str) -> Vec<String> {
    s.split(' ')
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn metaphone() -> &'static DoubleMetaphone {
    static M: OnceLock<DoubleMetaphone> = OnceLock::new();
    M.get_or_init(DoubleMetaphone::default)
}

/// Do two words sound alike?
pub fn sounds_alike(a: &str, b: &str) -> bool {
    if a.len() < 3
        || b.len() < 3
        || a.chars().any(|c| c.is_ascii_digit())
        || b.chars().any(|c| c.is_ascii_digit())
    {
        return false;
    }
    let m = metaphone();
    let (x, y) = (m.double_metaphone(a), m.double_metaphone(b));
    let xs = [x.primary(), x.alternate()];
    let ys = [y.primary(), y.alternate()];
    xs.iter().any(|p| !p.is_empty() && ys.contains(p))
}

fn word_score(q: &str, w: &str) -> f32 {
    if q == w {
        return 1.0;
    }
    let digits = q.chars().any(|c| c.is_ascii_digit()) || w.chars().any(|c| c.is_ascii_digit());
    if w.starts_with(q) && (q.len() >= 2 || w.len() <= 3) {
        return 0.92;
    }
    if digits {
        // Numbers match exactly or by prefix only.
        return 0.0;
    }
    if q.len() >= 3 && w.contains(q) {
        return 0.85;
    }
    let mut best = 0.0f32;
    // Sounding alike is only trusted when the spelling is in the same
    // neighbourhood too: Double Metaphone alone hears "fotos" in "videos".
    if sounds_alike(q, w) && strsim::normalized_damerau_levenshtein(q, w) >= 0.4 {
        best = 0.82;
    }
    if q.len() >= 4 {
        let d = strsim::damerau_levenshtein(q, w);
        let allowed = if q.len() >= 8 { 2 } else { 1 };
        if d <= allowed {
            best = best.max(0.8 - 0.05 * d as f32);
        }
        // Typo in the part typed so far ("summ" → "sumer…").
        if w.len() > q.len() {
            let pre: String = w.chars().take(q.chars().count()).collect();
            if strsim::damerau_levenshtein(q, &pre) <= 1 {
                best = best.max(0.7);
            }
        }
    }
    best
}

fn trigrams(s: &str) -> HashSet<[char; 3]> {
    let padded: Vec<char> = format!("  {s} ").chars().collect();
    padded.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

pub fn trigram_similarity(a: &str, b: &str) -> f32 {
    let (x, y) = (trigrams(a), trigrams(b));
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    let inter = x.intersection(&y).count() as f32;
    inter / (x.len() + y.len()) as f32 * 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(q: &str, name: &str) -> bool {
        Query::parse(q).score(name, false).is_some()
    }

    #[test]
    fn exact_and_contains() {
        assert_eq!(Query::parse("Taxes").score("taxes.pdf", false), Some(1.0));
        assert!(m("tax", "2025 Taxes final.pdf"));
    }

    #[test]
    fn word_prefixes() {
        assert!(m("sum vid", "Summer_Video.mov"));
        assert!(m("fam reun", "family-reunion-2019.mp4"));
    }

    #[test]
    fn typos() {
        assert!(m("recieved", "received forms.pdf"));
        assert!(m("halowen", "Halloween party.mkv"));
        assert!(m("beach trp", "beach trip.jpg"));
    }

    #[test]
    fn sounds_like() {
        assert!(m("fotos", "Photos from Dad"));
        assert!(m("nite", "Night Shoot.mov"));
        assert!(m("jon", "John wedding.mp4"));
        assert!(m("catholic", "Katholik notes.txt"));
    }

    #[test]
    fn sound_alone_is_not_enough() {
        assert!(!m("fotos", "Videos"));
        assert!(!m("fotos", "Fathers day.mov"));
    }

    #[test]
    fn numbers_are_not_fuzzed() {
        assert!(!m("2019", "trip 2018.jpg"));
        assert!(m("2019", "trip 2019.jpg"));
    }

    #[test]
    fn unrelated_names_dont_match() {
        assert!(!m("invoice", "Halloween party.mkv"));
        assert!(!m("dog", "Taxes.pdf"));
    }

    #[test]
    fn ranking_prefers_closer() {
        let q = Query::parse("summer");
        let exact = q.score("summer.mp4", false).unwrap();
        let typo = q.score("sumer.mp4", false).unwrap();
        let sound = q.score("sommer.mp4", false).unwrap();
        assert!(exact > typo && exact > sound);
    }

    #[test]
    fn type_filters() {
        let q = Query::parse("type:video beach");
        assert!(q.score("beach.mov", false).is_some());
        assert!(q.score("beach.jpg", false).is_none());
        let only = Query::parse("type:raw");
        assert!(only.score("P1000123.RW2", false).is_some());
        assert!(only.score("beach.jpg", false).is_none());
        assert!(Query::parse("ext:rw2").score("a.RW2", false).is_some());
        assert!(Query::parse("type:folder")
            .score("Projects", true)
            .is_some());
        assert!(Query::parse("type:folder").score("x.txt", false).is_none());
    }

    #[test]
    fn camel_case_and_separators() {
        assert_eq!(normalize("MyBigFile_v2-final"), "my big file v2 final");
    }
}
