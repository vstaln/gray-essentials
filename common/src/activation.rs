use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::paths;

pub const SPLIT_VERSION: &str = "0.8.0";
pub const GATE_PLUGIN: &str = "essentials-gate";
pub const ESSENTIALS_PLUGIN: &str = "essentials";
pub const GATE_PARTS: &[&str] = &["permissions", "secrets", "guard"];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Owned {
    pub permissions: bool,
    pub secrets: bool,
    pub guard: bool,
}

impl Owned {
    pub fn any(self) -> bool {
        self.permissions || self.secrets || self.guard
    }
}

fn version(s: &str) -> Option<(u64, u64, u64)> {
    let mut out = [0u64; 3];
    for (i, part) in s.trim().split('.').take(3).enumerate() {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        out[i] = digits.parse().ok()?;
    }
    Some((out[0], out[1], out[2]))
}

struct Entry {
    version: String,
    argv: Vec<String>,
}

fn read_lock(path: &Path) -> Option<serde_json::Map<String, Value>> {
    let raw = std::fs::read(path).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    v.get("plugins")?.as_object().cloned()
}

fn entry(plugins: &serde_json::Map<String, Value>, name: &str) -> Option<Entry> {
    let e = plugins.get(name)?;
    if e.get("removed").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    Some(Entry {
        version: e.get("version").and_then(Value::as_str)?.to_string(),
        argv: e
            .get("argv")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn enabled(
    user: &serde_json::Map<String, Value>,
    project: Option<&serde_json::Map<String, Value>>,
    name: &str,
) -> bool {
    let flag = |m: &serde_json::Map<String, Value>| -> Option<bool> {
        m.get(name)
            .and_then(|e| e.get("enabled"))
            .and_then(Value::as_bool)
    };
    project
        .and_then(flag)
        .or_else(|| flag(user))
        .unwrap_or(true)
}

fn locks() -> Option<(
    serde_json::Map<String, Value>,
    Option<serde_json::Map<String, Value>>,
)> {
    let user = read_lock(&paths::gray_home().join("plugins").join("lock.json"))?;
    let project = std::env::current_dir()
        .ok()
        .and_then(|cwd| read_lock(&cwd.join(".gray").join("plugins.json")));
    Some((user, project))
}

pub fn part_on(part: &str) -> bool {
    let raw = std::fs::read_to_string(paths::gray_home().join("plugins").join("parts.json"));
    raw.ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get(ESSENTIALS_PLUGIN).cloned())
        .and_then(|v| v.get(part).and_then(Value::as_bool))
        .unwrap_or(true)
}

fn enabled_parts() -> Vec<&'static str> {
    GATE_PARTS.iter().copied().filter(|p| part_on(p)).collect()
}

fn shared_lock(gate_version: &str) -> bool {
    let Some(split) = version(SPLIT_VERSION) else {
        return false;
    };
    let Some(gv) = version(gate_version) else {
        return false;
    };
    if gv < split {
        return false;
    }
    let Some((user, project)) = locks() else {
        return false;
    };
    let ess = if enabled(&user, project.as_ref(), ESSENTIALS_PLUGIN) {
        entry(&user, ESSENTIALS_PLUGIN)
    } else {
        None
    };
    if let Some(ess) = ess {
        let Some(ev) = version(&ess.version) else {
            return false;
        };
        if ev < split || gv < ev {
            return false;
        }
    }
    true
}

pub fn gate_owns() -> bool {
    let Some((user, project)) = locks() else {
        return false;
    };
    if !enabled(&user, project.as_ref(), GATE_PLUGIN) {
        return false;
    }
    let Some(gate) = entry(&user, GATE_PLUGIN) else {
        return false;
    };
    shared_lock(&gate.version)
}

fn installed_gate() -> Option<(Entry, PathBuf)> {
    let (user, project) = locks()?;
    if !enabled(&user, project.as_ref(), GATE_PLUGIN) {
        return None;
    }
    let gate = entry(&user, GATE_PLUGIN)?;
    if !shared_lock(&gate.version) {
        return None;
    }
    let binary = gate.argv.first().map(PathBuf::from)?;
    Some((gate, binary))
}

pub fn gate_active(part: &str) -> bool {
    let Some((user, project)) = locks() else {
        return false;
    };
    if !enabled(&user, project.as_ref(), GATE_PLUGIN) {
        return false;
    }
    let gate_version = entry(&user, GATE_PLUGIN)
        .map(|e| e.version)
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    shared_lock(&gate_version) && part_on(part)
}

pub fn cache_path() -> PathBuf {
    paths::gray_home()
        .join("plugins")
        .join(format!("{GATE_PLUGIN}-manifest.json"))
}

pub fn essentials_cache_path() -> PathBuf {
    paths::gray_home()
        .join("plugins")
        .join(format!("{ESSENTIALS_PLUGIN}-manifest.json"))
}

fn cache_fresh(binary: &Path) -> bool {
    let (Ok(c), Ok(b)) = (cache_path().metadata(), binary.metadata()) else {
        return false;
    };
    match (c.modified(), b.modified()) {
        (Ok(c), Ok(b)) => c >= b,
        _ => false,
    }
}

fn has(list: &Value, key: &str, name: &str) -> bool {
    list.get(key)
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(name)))
}

fn cache_claims(part: &str) -> bool {
    let Ok(raw) = std::fs::read(cache_path()) else {
        return false;
    };
    let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
        return false;
    };
    if !has(&v, "hooks", "tool/before") {
        return false;
    }
    match part {
        "permissions" => {}
        "secrets" | "guard" => {
            if !has(&v, "hooks", "tool/after") || !has(&v, "required_hooks", "tool/after") {
                return false;
            }
        }
        _ => return false,
    }
    v.get("parts").and_then(Value::as_array).is_some_and(|a| {
        a.iter().any(|p| {
            p.get("name").and_then(Value::as_str) == Some(part)
                && p.get("enabled").and_then(Value::as_bool) == Some(true)
        })
    })
}

pub fn owned() -> Owned {
    let mut out = Owned::default();
    let Some((_, binary)) = installed_gate() else {
        return out;
    };
    let wanted = enabled_parts();
    if wanted.is_empty() {
        return out;
    }
    if !cache_fresh(&binary) {
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(10));
            if cache_fresh(&binary) {
                break;
            }
        }
    }
    if !cache_fresh(&binary) {
        return out;
    }
    for part in wanted {
        let claimed = cache_claims(part);
        match part {
            "permissions" => out.permissions = claimed,
            "secrets" => out.secrets = claimed,
            "guard" => out.guard = claimed,
            _ => {}
        }
    }
    out
}

pub fn reconcile_gate() {
    if !gate_owns() {
        return;
    }
    let wanted = enabled_parts();
    if wanted.is_empty() {
        return;
    }
    if !wanted.iter().all(|p| cache_claims(p)) {
        let _ = std::fs::remove_file(cache_path());
    }
}
