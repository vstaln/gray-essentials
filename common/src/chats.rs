use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::Value;

use crate::paths;

static LIVE: Mutex<Option<HashMap<String, Live>>> = Mutex::new(None);

thread_local! {
    static SESSION: RefCell<String> = const { RefCell::new(String::new()) };
}

#[derive(Default)]
struct Live {
    working: bool,
    asks: Vec<String>,
}

fn dir() -> PathBuf {
    paths::qol_dir().join("chats")
}

fn safe(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn owner_path(session: &str) -> PathBuf {
    dir().join(format!(".{session}.owner"))
}

fn owner_alive(pid: &str) -> bool {
    let pid: i32 = pid.trim().parse().unwrap_or(0);
    if pid <= 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        true
    }
}

fn waiting_elsewhere(session: &str) -> Option<String> {
    let body = std::fs::read_to_string(dir().join(session)).ok()?;
    let (state, _) = body.split_once('\n').unwrap_or((&body, ""));
    if state != "waiting" {
        return None;
    }
    let owner = std::fs::read_to_string(owner_path(session)).ok()?;
    let owner = owner.trim();
    (owner != std::process::id().to_string() && owner_alive(owner)).then_some(body)
}

fn update(session: &str, change: impl FnOnce(&mut Live)) {
    if !safe(session) {
        return;
    }
    let mut guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let live = guard
        .get_or_insert_with(HashMap::new)
        .entry(session.to_string())
        .or_default();
    change(live);
    let body = match live.asks.last() {
        Some(question) => format!("waiting\n{question}"),
        None if live.working => "working".to_string(),
        None => "done".to_string(),
    };
    let _ = std::fs::create_dir_all(dir());
    let lock = crate::lock::hold(&dir().join(".lock"));
    let _lock = lock.ok();
    if let Some(kept) = waiting_elsewhere(session)
        && !body.starts_with("waiting")
    {
        let _ = kept;
        return;
    }
    let staged = dir().join(format!(".{session}"));
    if std::fs::write(&staged, &body).is_ok() {
        let _ = std::fs::rename(&staged, dir().join(session));
    }
    if body.starts_with("waiting") {
        let _ = std::fs::write(owner_path(session), std::process::id().to_string());
    } else {
        let _ = std::fs::remove_file(owner_path(session));
    }
}

pub fn turn(session: &str, running: bool) {
    update(session, |live| live.working = running);
}

pub fn shutdown() {
    let guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    for session in guard.iter().flat_map(HashMap::keys) {
        let _ = std::fs::remove_file(dir().join(session));
        let _ = std::fs::remove_file(owner_path(session));
    }
}

pub fn enter(params: &Value) {
    let id = params["session"]["id"].as_str().unwrap_or("");
    SESSION.with_borrow_mut(|s| *s = id.to_string());
}

pub struct Asking(String);

pub fn asking(params: &Value) -> Asking {
    let session = SESSION.with_borrow(String::clone);
    let first = &params["questions"][0];
    let question = [&first["question"], &first["detail"]]
        .into_iter()
        .filter_map(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    update(&session, |live| live.asks.push(question));
    Asking(session)
}

impl Drop for Asking {
    fn drop(&mut self) {
        update(&self.0, |live| {
            live.asks.pop();
        });
    }
}
