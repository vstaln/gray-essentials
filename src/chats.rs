use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::paths;

const TAIL: u64 = 512 * 1024;
const REPLY_CHARS: usize = 4000;
const QUIET: i64 = 30 * 60;

static LIVE: Mutex<Option<HashMap<String, Live>>> = Mutex::new(None);

thread_local! {
    static SESSION: RefCell<String> = const { RefCell::new(String::new()) };
}

#[derive(Default)]
struct Live {
    working: bool,
    asks: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    NeedsInput,
    Working,
    Done,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::NeedsInput => "needs input",
            Self::Working => "working",
            Self::Done => "done",
        }
    }
}

struct Chat {
    id: String,
    title: String,
    cwd: String,
    last_active: i64,
    state: State,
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
    let staged = dir().join(format!(".{session}"));
    if std::fs::write(&staged, body).is_ok() {
        let _ = std::fs::rename(&staged, dir().join(session));
    }
}

pub fn turn(session: &str, running: bool) {
    update(session, |live| live.working = running);
}

pub fn shutdown() {
    let guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    for session in guard.iter().flat_map(HashMap::keys) {
        let _ = std::fs::remove_file(dir().join(session));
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

pub fn command(session: &str, words: &[&str]) -> Value {
    match words {
        ["--pick", id] => show(id),
        [] => list(session),
        _ => json!({"text": "usage: /chats"}),
    }
}

fn list(session: &str) -> Value {
    let open = open_ids();
    prune(&open);
    let mut chats: Vec<Chat> = open
        .iter()
        .filter(|id| *id != session)
        .filter_map(|id| chat(id))
        .collect();
    if chats.is_empty() {
        return json!({"text": "no other chats are open"});
    }
    chats.sort_by_key(|c| (c.state, std::cmp::Reverse(c.last_active)));
    let mut last = None;
    let items: Vec<Value> = chats
        .iter()
        .map(|c| {
            let gap = last.is_some_and(|state| state != c.state);
            last = Some(c.state);
            let age = match now().saturating_sub(c.last_active) {
                s if s < 60 => "now".to_string(),
                s if s < 3600 => format!("{}m", s / 60),
                s if s < 86_400 => format!("{}h", s / 3600),
                s => format!("{}d", s / 86_400),
            };
            json!({
                "id": c.id,
                "label": c.title,
                "description": format!(
                    "{} \u{b7} {age} \u{b7} {}",
                    c.state.label(),
                    paths::tilde(Path::new(&c.cwd))
                ),
                "gap_before": gap,
            })
        })
        .collect();
    json!({"picker": {"title": "Open chats", "items": items, "enter": "read"}})
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn open_ids() -> Vec<String> {
    let root = root();
    std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".open")?;
            (safe(id) && crate::sessions::open(&root, id)).then(|| id.to_string())
        })
        .collect()
}

fn chat(id: &str) -> Option<Chat> {
    let path = transcript(id);
    let header = header(&path)?;
    if matches!(
        header["origin"].as_str(),
        Some("print" | "subagent" | "nested")
    ) {
        return None;
    }
    let last_active = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_secs() as i64);
    let tail = Tail::read(&path);
    let state = match recorded(id).as_ref().map(|(state, _)| state.as_str()) {
        Some("waiting") => State::NeedsInput,
        Some("working") => State::Working,
        Some(_) => tail.settled()?,
        None if tail.mid_turn && now().saturating_sub(last_active) < QUIET => State::Working,
        None => tail.settled()?,
    };
    let title = ["title", "autotitle"]
        .iter()
        .filter_map(|ext| std::fs::read_to_string(root().join(format!("{id}.{ext}"))).ok())
        .map(|title| title.trim().to_string())
        .find(|title| !title.is_empty())
        .unwrap_or_else(|| id.to_string());
    Some(Chat {
        id: id.to_string(),
        title,
        cwd: header["cwd"].as_str().unwrap_or("").to_string(),
        last_active,
        state,
    })
}

fn header(path: &Path) -> Option<Value> {
    let mut line = String::new();
    std::io::BufReader::new(std::fs::File::open(path).ok()?.take(64 * 1024))
        .read_line(&mut line)
        .ok()?;
    serde_json::from_str(&line).ok()
}

fn show(id: &str) -> Value {
    if !safe(id) {
        return json!({"text": "no such chat"});
    }
    let mut parts = Vec::new();
    if let Some(reply) = Tail::read(&transcript(id)).reply {
        let total = reply.chars().count();
        let skip = total.saturating_sub(REPLY_CHARS);
        let shown: String = reply.chars().skip(skip).collect();
        parts.push(if skip > 0 {
            format!("\u{2026}{shown}")
        } else {
            shown
        });
    }
    if let Some((state, question)) = recorded(id)
        && state == "waiting"
    {
        parts.push(format!("Waiting for your answer:\n{question}"));
    }
    if parts.is_empty() {
        parts.push("no reply yet".to_string());
    }
    json!({"text": format!("{id}\n\n{}", parts.join("\n\n"))})
}

fn root() -> PathBuf {
    paths::gray_home().join("sessions")
}

fn transcript(id: &str) -> PathBuf {
    root().join(format!("{id}.jsonl"))
}

fn recorded(id: &str) -> Option<(String, String)> {
    let body = std::fs::read_to_string(dir().join(id)).ok()?;
    let (state, question) = body.split_once('\n').unwrap_or((&body, ""));
    Some((state.to_string(), question.to_string()))
}

fn prune(open: &[String]) {
    for entry in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with('.') && !open.iter().any(|id| *id == name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[derive(Default)]
struct Tail {
    mid_turn: bool,
    reply: Option<String>,
}

impl Tail {
    fn read(path: &Path) -> Self {
        let mut raw = Vec::new();
        let read = std::fs::File::open(path).and_then(|mut f| {
            let len = f.metadata()?.len();
            f.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
            f.read_to_end(&mut raw)
        });
        let mut tail = Self::default();
        if read.is_err() {
            return tail;
        }
        let mut newest = true;
        for line in raw.rsplit(|b| *b == b'\n') {
            let Ok(entry) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let message = &entry["message"];
            let Some(role) = message["role"].as_str() else {
                continue;
            };
            let blocks = message["content"].as_array();
            let has = |kind: &str| blocks.is_some_and(|b| b.iter().any(|b| b["type"] == kind));
            if std::mem::take(&mut newest) {
                tail.mid_turn = role == "user" || has("tool_use");
            }
            if role == "assistant"
                && let Some(text) = crate::copy::message_text(message)
            {
                tail.reply = Some(text);
                break;
            }
        }
        tail
    }

    fn settled(&self) -> Option<State> {
        let asks = self.reply.as_ref()?.trim_end().ends_with('?');
        Some(if asks { State::NeedsInput } else { State::Done })
    }
}
