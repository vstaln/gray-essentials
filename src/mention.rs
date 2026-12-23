use std::path::{Path, PathBuf, is_separator};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const MAX_ENTRIES: usize = 200_000;
const MAX_MATCHES: usize = 50;
const RESCAN_AFTER: Duration = Duration::from_secs(5);

struct Entry {
    path: String,
    lower: String,
    is_dir: bool,
}

struct Index {
    root: PathBuf,
    entries: Arc<Vec<Entry>>,
    scanned: Instant,
    scanning: bool,
}

static INDEX: Mutex<Option<Index>> = Mutex::new(None);

fn entries(root: &Path) -> Arc<Vec<Entry>> {
    let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(|i| i.root != root) {
        *slot = Some(Index {
            root: root.to_path_buf(),
            entries: Arc::new(scan(root)),
            scanned: Instant::now(),
            scanning: false,
        });
    }
    let index = slot.as_mut().expect("set above");
    if !index.scanning && index.scanned.elapsed() > RESCAN_AFTER {
        index.scanning = true;
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let found = Arc::new(scan(&root));
            let mut slot = INDEX.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = slot.as_mut().filter(|i| i.root == root) {
                index.entries = found;
                index.scanned = Instant::now();
                index.scanning = false;
            }
        });
    }
    index.entries.clone()
}

fn scan(root: &Path) -> Vec<Entry> {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .flatten()
        .filter_map(|e| {
            let rel = e.path().strip_prefix(root).ok()?.to_str()?;
            (!rel.is_empty()).then(|| Entry {
                path: rel.to_string(),
                lower: rel.to_lowercase(),
                is_dir: e.path().is_dir(),
            })
        })
        .take(MAX_ENTRIES)
        .collect()
}

fn rank(path: &str, query: &str) -> Option<u8> {
    let name = path.rsplit(is_separator).next().unwrap_or(path);
    if query.is_empty() {
        return (name.len() == path.len()).then_some(0);
    }
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if path.starts_with(query) {
        Some(2)
    } else if name.contains(query) {
        Some(3)
    } else if path.contains(query) {
        Some(4)
    } else {
        let mut chars = path.chars();
        query.chars().all(|q| chars.any(|c| c == q)).then_some(5)
    }
}

pub fn list(params: &Value) -> Value {
    let query = params
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let Some(cwd) = params
        .pointer("/session/cwd")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
    else {
        return json!({"items": []});
    };
    let entries = entries(Path::new(cwd));
    let mut hits: Vec<_> = entries
        .iter()
        .filter_map(|e| {
            let len = if query.is_empty() { 0 } else { e.path.len() };
            let depth = e.path.matches(is_separator).count();
            let hidden = e.path.starts_with('.');
            Some(((rank(&e.lower, &query)?, hidden, depth, len, &e.path), e))
        })
        .collect();
    hits.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let items: Vec<Value> = hits
        .into_iter()
        .take(MAX_MATCHES)
        .map(|(_, e)| {
            let (detail, slash) = if e.is_dir { ("Dir", "/") } else { ("File", "") };
            let quote = if e.path.contains(char::is_whitespace) {
                "\""
            } else {
                ""
            };
            json!({
                "label": e.path,
                "detail": detail,
                "insert": format!("{quote}{}{slash}{quote}", e.path),
            })
        })
        .collect();
    json!({"items": items})
}
