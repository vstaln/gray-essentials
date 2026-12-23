use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::host::Host;
use crate::paths;
use crate::prompt;
use crate::settings;
use crate::state::State;

static APPLIED: AtomicU8 = AtomicU8::new(0);

const PRUNE_STAMP: &str = ".last-prune";
const SIDECARS: [&str; 6] = ["dismissed", "title", "autotitle", "prefix", "lock", "open"];

fn root() -> PathBuf {
    paths::gray_home().join("sessions")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub fn session_start(host: &Host, params: &Value) {
    if !prompt::interactive(params) {
        return;
    }
    cleanup();
    refresh(host, params);
}

pub fn shown() -> bool {
    !State::load().hide_interrupted
}

pub fn refresh(host: &Host, params: &Value) {
    if !prompt::interactive(params) {
        return;
    }
    let shown = shown();
    let want = if shown { 1 } else { 2 };
    if APPLIED.swap(want, Ordering::SeqCst) == want {
        return;
    }
    if shown {
        hint(host, params);
    } else {
        host.notice("", "", "home", "qol.interrupted");
    }
}

pub fn toggle(host: &Host, params: &Value) {
    let mut state = State::load();
    state.hide_interrupted = !state.hide_interrupted;
    let _ = state.save();
    refresh(host, params);
}

fn cleanup() {
    let Some(days) = settings::cleanup_days() else {
        return;
    };
    let root = root();
    let stamp = root.join(PRUNE_STAMP);
    let fresh = std::fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(86_400));
    if fresh {
        return;
    }
    let _ = std::fs::write(&stamp, b"");
    let max_idle = Duration::from_secs(u64::from(days) * 86_400);
    for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let idle = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if !valid_id(id) || idle.is_none_or(|i| i < max_idle) || open(&root, id) {
            continue;
        }
        remove(&root, id);
    }
}

pub(crate) fn open(root: &Path, id: &str) -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(format!("{id}.open")))
        .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

fn remove(root: &Path, id: &str) {
    let _ = std::fs::remove_file(root.join(format!("{id}.jsonl")));
    for ext in SIDECARS {
        let _ = std::fs::remove_file(root.join(format!("{id}.{ext}")));
    }
}

fn interrupted_here(host: &Host, cwd: &Path) -> Vec<String> {
    let here = canonical(cwd);
    host.sessions(json!({"cwd": here.display().to_string()}))
        .into_iter()
        .filter(|s| {
            s.get("running").and_then(Value::as_bool) != Some(true)
                && s.get("interrupted").and_then(Value::as_bool) == Some(true)
        })
        .filter(|s| {
            s.get("cwd")
                .and_then(Value::as_str)
                .map(|c| canonical(Path::new(c)) == here)
                .unwrap_or(false)
        })
        .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
        .filter(|id| valid_id(id))
        .collect()
}

pub fn interrupted_count(host: &Host, params: &Value) -> usize {
    if !shown() {
        return 0;
    }
    prompt::cwd(params)
        .map(|cwd| interrupted_here(host, &cwd).len())
        .unwrap_or(0)
}

fn hint(host: &Host, params: &Value) {
    let Some(cwd) = prompt::cwd(params) else {
        return;
    };
    let n = interrupted_here(host, &cwd).len();
    if n == 0 {
        return;
    }
    host.notice(
        &format!("\u{26a0} {n} interrupted"),
        "/sessions",
        "home",
        "qol.interrupted",
    );
}

pub fn dismiss_command(host: &Host, params: &Value) -> Value {
    if !shown() {
        return json!({"text": "interrupted sessions are hidden (Interrupted notice in /essentials shows them)"});
    }
    let Some(cwd) = prompt::cwd(params) else {
        return json!({"text": "no session directory"});
    };
    let root = root();
    let mut dismissed = 0;
    for id in interrupted_here(host, &cwd) {
        if let Some(at) = last_message_at(&root, &id)
            && std::fs::write(root.join(format!("{id}.dismissed")), at.to_string()).is_ok()
        {
            dismissed += 1;
        }
    }
    if dismissed > 0 {
        host.notice("", "", "home", "qol.interrupted");
    }
    let plural = if dismissed == 1 { "" } else { "s" };
    json!({"text": format!("dismissed {dismissed} interrupted session{plural}")})
}

fn last_message_at(root: &Path, id: &str) -> Option<u64> {
    let path = root.join(format!("{id}.jsonl"));
    let text = std::fs::read_to_string(&path).ok();
    let from_entries = text.and_then(|text| {
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|v| v.get("timestamp").and_then(Value::as_u64))
            .max()
    });
    from_entries.or_else(|| {
        std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
    })
}
