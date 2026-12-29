use serde_json::Value;
use std::path::PathBuf;

use crate::paths;

pub fn transcript(sid: &str) -> PathBuf {
    paths::gray_home()
        .join("sessions")
        .join(format!("{sid}.jsonl"))
}

/// `45s`, `2m18s`, `1h3m` — compact elapsed for the stats segment.
pub fn fmt_elapsed(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{}h{}m", s / 3600, (s % 3600) / 60)
    }
}

/// One-line summary of a session-transcript tool call, mirroring the
/// managed-run `describe_row` voice (`read src/foo.rs`, `$ cargo test`).
fn tool_summary(name: &str, args: &Value) -> String {
    let str_arg = |key: &str| args[key].as_str().unwrap_or("");
    let first_line = |v: &str| v.lines().next().unwrap_or("").trim().to_string();
    let home_dir = std::env::var_os("HOME")
        .map(|h| h.to_string_lossy().into_owned())
        .unwrap_or_default();
    let short_path = |v: &str| {
        if !home_dir.is_empty() && v.starts_with(&home_dir) {
            format!("~{}", &v[home_dir.len()..])
        } else {
            v.to_string()
        }
    };
    let text = match name {
        "bash" | "exec" | "shell" => format!("$ {}", first_line(str_arg("command"))),
        "read" => format!("read {}", short_path(str_arg("file_path"))),
        "edit" => format!("edit {}", short_path(str_arg("file_path"))),
        "write" => format!("write {}", short_path(str_arg("file_path"))),
        "grep" => format!("grep {}", first_line(str_arg("pattern"))),
        "glob" | "find_file_by_name" | "find" => {
            format!("find {}", first_line(str_arg("pattern")))
        }
        "web_search" => format!("web search: {}", first_line(str_arg("query"))),
        other => {
            let compact = serde_json::to_string(args).unwrap_or_default();
            let compact = compact.trim_matches(|c| c == '{' || c == '}');
            format!("{other} {}", compact.chars().take(60).collect::<String>())
        }
    };
    text.chars().take(100).collect()
}

/// The last thing a session transcript records: most recent tool call, or
/// "replying" when the child is drafting text. Reads at most the tail 64 KiB.
pub fn session_activity(sid: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(transcript(sid)).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(64 * 1024)))
        .ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let buf = String::from_utf8_lossy(&buf);
    let mut activity = None;
    for line in buf.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let role = entry["message"]["role"].as_str().unwrap_or("");
        let Some(content) = entry["message"]["content"].as_array() else {
            continue;
        };
        // Text and tool_use share one assistant message — the text is the
        // preamble to the call, so a live tool always wins "replying".
        let mut tool = None;
        for part in content {
            if part["type"].as_str() == Some("tool_use") {
                tool = Some(tool_summary(
                    part["name"].as_str().unwrap_or("tool"),
                    &part["args"],
                ));
            }
        }
        if tool.is_some() {
            activity = tool;
            continue;
        }
        if role == "assistant"
            && content.iter().any(|p| {
                p["type"].as_str() == Some("text")
                    && !p["text"].as_str().unwrap_or("").trim().is_empty()
            })
        {
            activity = Some("replying".into());
        }
    }
    activity
}

/// The `"model"` field of a session header (first jsonl line), short form.
pub fn session_model(sid: &str) -> Option<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(transcript(sid)).ok()?;
    let mut buf = vec![0u8; 2048];
    let n = file.read(&mut buf).ok()?;
    let first = std::str::from_utf8(&buf[..n]).ok()?.lines().next()?;
    let header: Value = serde_json::from_str(first).ok()?;
    header["model"]
        .as_str()
        .map(|m| m.rsplit('/').next().unwrap_or(m).to_string())
        .filter(|m| !m.is_empty())
}
