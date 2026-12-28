// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The Phosphor plugin: how Phosphor uses Files as a tool.
//!
//! Requests are JSON, one per line, over a Unix socket at
//! `$XDG_RUNTIME_DIR/phosphor-fi.sock`. The socket is OFF until you switch
//! on Preferences › Let Phosphor use Files, it's created owner-only (0600), and
//! it never listens on the network.
//!
//! Phosphor can: list drives, search, find duplicates, and *propose* an
//! organize plan. It cannot apply a plan, delete anything, or reach a path
//! outside the scope (see scope.rs): every path in a request is checked
//! here, and results are filtered through the same check.
//!
//! `phosphor-fi --tool-schema` prints the tools in the function-calling
//! format local models expect; docs/PHOSPHOR.md has the details.

use crate::fuzzy::Query;
use crate::organize::Plan;
use crate::scope::Scope;
use crate::{dupes, mounts, search};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Ping,
    ListTools,
    Drives,
    Search {
        query: String,
        #[serde(default)]
        roots: Vec<String>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        hidden: bool,
    },
    FindDuplicates {
        #[serde(default)]
        roots: Vec<String>,
        #[serde(default)]
        min_size: Option<u64>,
    },
    ProposeOrganize {
        #[serde(flatten)]
        plan: Plan,
    },
    PlanStatus {
        plan_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Reply {
    pub fn ok(data: Value) -> Reply {
        Reply {
            ok: true,
            data,
            error: None,
        }
    }
    pub fn err(e: impl Into<String>) -> Reply {
        Reply {
            ok: false,
            data: Value::Null,
            error: Some(e.into()),
        }
    }
}

pub fn parse(line: &str) -> Result<Command, String> {
    serde_json::from_str(line).map_err(|e| {
        format!("not a Phosphor Files command ({e}). Send {{\"cmd\":\"list_tools\"}} for the list.")
    })
}

pub fn socket_path() -> PathBuf {
    dirs::runtime_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("phosphor-fi.sock")
}

/// The tools, for a model's prompt (OpenAI-style function definitions).
pub fn tool_schema() -> Value {
    json!([
      {"type":"function","function":{
        "name":"drives",
        "description":"List the drives Phosphor Files can see, with which one is the boot drive.",
        "parameters":{"type":"object","properties":{}}}},
      {"type":"function","function":{
        "name":"search",
        "description":"Find files and folders by name. Forgiving: typos and sound-alike names match. Filters inside the query: type:video|image|audio|doc|archive|code|folder, ext:rw2. Leave roots empty to search every drive Phosphor may use.",
        "parameters":{"type":"object","properties":{
          "query":{"type":"string"},
          "roots":{"type":"array","items":{"type":"string"},"description":"absolute folders to search under"},
          "limit":{"type":"integer","default":100},
          "hidden":{"type":"boolean","default":false}},
          "required":["query"]}}},
      {"type":"function","function":{
        "name":"find_duplicates",
        "description":"Find files with identical contents across folders and drives. Reports only; deletes nothing. Leave roots empty for every drive Phosphor may use.",
        "parameters":{"type":"object","properties":{
          "roots":{"type":"array","items":{"type":"string"}},
          "min_size":{"type":"integer","description":"ignore files smaller than this many bytes","default":1}}}}},
      {"type":"function","function":{
        "name":"propose_organize",
        "description":"Propose moving files (and sending files to Trash). The user sees the plan in Phosphor Files and decides; nothing changes unless they press Apply. Never overwrites. Destinations may be new folders.",
        "parameters":{"type":"object","properties":{
          "title":{"type":"string"},
          "moves":{"type":"array","items":{"type":"object","properties":{"from":{"type":"string"},"to":{"type":"string"}},"required":["from","to"]}},
          "trash":{"type":"array","items":{"type":"string"}}},
          "required":["title"]}}},
      {"type":"function","function":{
        "name":"plan_status",
        "description":"Whether the user applied, cancelled or is still looking at a proposed plan.",
        "parameters":{"type":"object","properties":{"plan_id":{"type":"string"}},"required":["plan_id"]}}}
    ])
}

fn roots_for(scope: &Scope, roots: &[String]) -> Result<Vec<PathBuf>, String> {
    if roots.is_empty() {
        return Ok(scope.search_roots(&mounts::current()));
    }
    roots
        .iter()
        .map(|r| scope.check(std::path::Path::new(r)).map_err(|d| d.0))
        .collect()
}

/// Everything except plans, which need the window. Runs on the
/// connection's own thread so a long search doesn't freeze the UI.
pub fn handle_headless(cmd: &Command, scope: &Scope) -> Option<Reply> {
    Some(match cmd {
        Command::Ping => Reply::ok(json!("pong")),
        Command::ListTools => Reply::ok(tool_schema()),
        Command::Drives => {
            let d: Vec<Value> = mounts::current()
                .into_iter()
                .map(|d| json!({"label": d.label, "mount_point": d.mount_point, "fstype": d.fstype,
                    "boot": d.boot, "removable": d.removable, "network": d.network,
                    "phosphor_may_use": if d.boot { json!(scope.boot_allowed) } else { json!("all") }}))
                .collect();
            Reply::ok(json!(d))
        }
        Command::Search {
            query,
            roots,
            limit,
            hidden,
        } => {
            let roots = match roots_for(scope, roots) {
                Ok(r) => r,
                Err(e) => return Some(Reply::err(e)),
            };
            let q = Query::parse(query);
            if q.is_empty() {
                return Some(Reply::err("empty query"));
            }
            let opts = search::Options {
                hidden: *hidden,
                limit: limit.unwrap_or(100).min(2000),
                one_filesystem: false,
            };
            let hits: Vec<_> = search::search(&roots, &q, &opts, &AtomicBool::new(false), |_| {})
                .into_iter()
                .filter(|h| scope.check(&h.path).is_ok())
                .collect();
            Reply::ok(json!(hits))
        }
        Command::FindDuplicates { roots, min_size } => {
            let roots = match roots_for(scope, roots) {
                Ok(r) => r,
                Err(e) => return Some(Reply::err(e)),
            };
            let opts = dupes::Options {
                min_size: min_size.unwrap_or(1).max(1),
                hidden: false,
            };
            let groups: Vec<_> = dupes::find(&roots, &opts, &AtomicBool::new(false), |_| {})
                .into_iter()
                .filter_map(|mut g| {
                    g.paths.retain(|p| scope.check(p).is_ok());
                    (g.paths.len() > 1).then_some(g)
                })
                .collect();
            let wasted: u64 = groups.iter().map(|g| g.wasted()).sum();
            Reply::ok(json!({"groups": groups, "wasted_bytes": wasted}))
        }
        Command::ProposeOrganize { .. } | Command::PlanStatus { .. } => return None,
    })
}

pub type Handler = Arc<dyn Fn(Command) -> Reply + Send + Sync>;

pub struct Server {
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn serve(handler: Handler) -> std::io::Result<Server> {
    let path = socket_path();
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "another Phosphor Files is already listening",
            ));
        }
        std::fs::remove_file(&path)?;
    }
    let listener = bind_private(&path)?;
    std::thread::Builder::new()
        .name("fi-bus".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let h = handler.clone();
                std::thread::spawn(move || handle_conn(stream, h));
            }
        })?;
    Ok(Server { path })
}

/// Bind an owner-only (0600) socket with no moment where others could connect:
/// it's made inside a new 0700 folder, then renamed into place. Not done with
/// umask(), which is process-wide: a folder another thread created at that
/// instant came out without its x bit and couldn't be opened.
fn bind_private(path: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = path.with_file_name(format!(".fi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let r = (|| {
        let tmp = dir.join("s");
        let listener = UnixListener::bind(&tmp)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&tmp, path)?;
        Ok(listener)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn handle_conn(stream: UnixStream, h: Handler) {
    let Ok(mut out) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match parse(&line) {
            Ok(c) => h(c),
            Err(e) => Reply::err(e),
        };
        let mut s = serde_json::to_string(&reply).unwrap_or_else(|_| "{\"ok\":false}".into());
        s.push('\n');
        if out.write_all(s.as_bytes()).is_err() {
            break;
        }
    }
}

/// Send one request to a running Files (`phosphor-fi --cmd`).
pub fn send(json: &str) -> Result<Reply, String> {
    parse(json)?;
    let mut s = UnixStream::connect(socket_path()).map_err(|_| {
        "Phosphor Files isn't listening. Open Files and switch on Preferences › Let Phosphor use Files."
            .to_string()
    })?;
    s.write_all(json.trim().as_bytes())
        .map_err(|e| e.to_string())?;
    s.write_all(b"\n").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn commands_parse() {
        assert_eq!(parse(r#"{"cmd":"ping"}"#).unwrap(), Command::Ping);
        match parse(r#"{"cmd":"search","query":"beach type:image"}"#).unwrap() {
            Command::Search { query, roots, .. } => {
                assert_eq!(query, "beach type:image");
                assert!(roots.is_empty());
            }
            c => panic!("{c:?}"),
        }
        match parse(
            r#"{"cmd":"propose_organize","title":"Sort","moves":[{"from":"/a","to":"/b"}]}"#,
        )
        .unwrap()
        {
            Command::ProposeOrganize { plan } => assert_eq!(plan.moves.len(), 1),
            c => panic!("{c:?}"),
        }
        assert!(parse("delete everything")
            .unwrap_err()
            .contains("list_tools"));
        assert!(
            parse(r#"{"cmd":"delete","path":"/"}"#).is_err(),
            "there is no delete command"
        );
    }

    #[test]
    fn schema_names_match_commands() {
        for t in tool_schema().as_array().unwrap() {
            let name = t["function"]["name"].as_str().unwrap();
            let mut probe = json!({"cmd": name, "query": "x", "plan_id": "p", "title": "t"});
            if name == "search" {
                probe["query"] = json!("x");
            }
            assert!(parse(&probe.to_string()).is_ok(), "{name}");
        }
    }

    #[test]
    fn socket_is_private_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_RUNTIME_DIR", dir.path());
        let _s = serve(Arc::new(|c| match c {
            Command::Ping => Reply::ok(json!("pong")),
            _ => Reply::err("no"),
        }))
        .unwrap();
        let mode = std::fs::metadata(socket_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let r = send(r#"{"cmd":"ping"}"#).unwrap();
        assert!(r.ok);
        assert_eq!(r.data, json!("pong"));
    }

    #[test]
    fn headless_refuses_outside_scope() {
        let scope = Scope::new(&[], &crate::mounts::Sysfs::default(), vec![]);
        let r = handle_headless(
            &Command::Search {
                query: "passwd".into(),
                roots: vec!["/etc".into()],
                limit: None,
                hidden: false,
            },
            &scope,
        )
        .unwrap();
        assert!(!r.ok);
        assert!(r.error.unwrap().contains("boot drive"));
    }
}
