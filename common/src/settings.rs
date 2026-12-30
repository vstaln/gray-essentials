use serde_json::{Value, json};

use crate::paths;

pub const NAME: &str = "essentials";
const FORMER_NAME: &str = "extras";
const LEGACY_NAME: &str = "quality-of-life";

enum Kind {
    Bool(bool),
    Choice(&'static [&'static str], &'static str),
    Timer(&'static str, &'static [&'static str], &'static str),
}

impl Kind {
    fn choices(&self) -> Option<(&'static [&'static str], &'static str)> {
        match self {
            Kind::Bool(_) => None,
            Kind::Choice(choices, default) | Kind::Timer(_, choices, default) => {
                Some((choices, default))
            }
        }
    }
}

struct Row {
    key: &'static str,
    label: &'static str,
    short: &'static str,
    kind: Kind,
}

const CLEANUP: &[&str] = &["never", "7 days", "30 days", "90 days", "365 days"];
const BREAK: &[&str] = &["never", "30 min", "60 min", "90 min", "120 min"];
const RECAP: &[&str] = &["never", "1 min", "3 min", "5 min", "10 min"];
const NOTIFY: &[&str] = &["never", "10 sec", "30 sec", "60 sec", "300 sec"];
const PERMISSION_MODES: &[&str] = &["auto", "full", "read-only"];

const ROWS: &[Row] = &[
    Row {
        key: "away_recap",
        label: "Recap when you come back after",
        short: "Recap on return",
        kind: Kind::Timer("min", RECAP, "1 min"),
    },
    Row {
        key: "prompt_suggestions",
        label: "Suggest the next prompt",
        short: "Prompt suggestions",
        kind: Kind::Bool(false),
    },
    Row {
        key: "auto_titles",
        label: "Name sessions automatically",
        short: "Auto titles",
        kind: Kind::Bool(true),
    },
    Row {
        key: "issue_links",
        label: "Link #123 to the repo's issues and PRs",
        short: "Issue links",
        kind: Kind::Bool(true),
    },
    Row {
        key: "session_cleanup",
        label: "Delete sessions idle longer than",
        short: "Prune idle sessions",
        kind: Kind::Timer("days", CLEANUP, "never"),
    },
    Row {
        key: "auto_continue",
        label: "Continue after a usage limit",
        short: "Continue after limit",
        kind: Kind::Bool(true),
    },
    Row {
        key: "usage_warnings",
        label: "Warn at 75%, 90% and 95% of a usage limit",
        short: "Usage warnings",
        kind: Kind::Bool(true),
    },
    Row {
        key: "notify_on_finish",
        label: "Notify if you're away and a turn took over",
        short: "Notify when done",
        kind: Kind::Timer("sec", NOTIFY, "10 sec"),
    },
    Row {
        key: "keep_awake",
        label: "Keep the computer awake during a turn",
        short: "Keep awake",
        kind: Kind::Bool(true),
    },
    Row {
        key: "break_reminder",
        label: "Break reminder after",
        short: "Break reminder",
        kind: Kind::Timer("min", BREAK, "never"),
    },
    Row {
        key: "vim_mode",
        label: "Vim keybindings in the input box",
        short: "Vim mode",
        kind: Kind::Bool(false),
    },
    Row {
        key: "permissions_mode",
        label: "Tool approval mode (full = always bypass)",
        short: "Permissions mode",
        kind: Kind::Choice(PERMISSION_MODES, "auto"),
    },
];

pub fn manifest_rows() -> Value {
    Value::Array(
        ROWS.iter()
            .map(|r| match &r.kind {
                Kind::Bool(default) => {
                    json!({"key": r.key, "label": r.label, "type": "bool", "default": default})
                }
                Kind::Choice(choices, default) => json!({
                    "key": r.key,
                    "label": r.label,
                    "type": "choice",
                    "choices": choices,
                    "default": default,
                }),
                Kind::Timer(unit, choices, default) => json!({
                    "key": r.key,
                    "label": r.label,
                    "type": "choice",
                    "choices": choices,
                    "default": default,
                    "custom": unit,
                }),
            })
            .collect(),
    )
}

fn store_path() -> std::path::PathBuf {
    paths::gray_home()
        .join("plugin-settings")
        .join(format!("{NAME}.json"))
}

fn stored_all() -> serde_json::Map<String, Value> {
    let dir = paths::gray_home().join("plugin-settings");
    std::fs::read_to_string(dir.join(format!("{NAME}.json")))
        .or_else(|_| std::fs::read_to_string(dir.join(format!("{FORMER_NAME}.json"))))
        .or_else(|_| std::fs::read_to_string(dir.join(format!("{LEGACY_NAME}.json"))))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn stored(key: &str) -> Option<Value> {
    stored_all().get(key).cloned()
}

pub struct PanelRow {
    pub key: &'static str,
    pub label: &'static str,
    pub value: String,
}

pub fn panel_rows() -> Vec<PanelRow> {
    ROWS.iter()
        .map(|r| PanelRow {
            key: r.key,
            label: r.short,
            value: match &r.kind {
                Kind::Bool(_) if on(r.key) => "\u{2713} on".to_string(),
                Kind::Bool(_) => "off".to_string(),
                Kind::Choice(..) | Kind::Timer(..) => match choice(r.key) {
                    c if c == "never" => "off".to_string(),
                    c => c,
                },
            },
        })
        .collect()
}

fn lock() -> std::io::Result<crate::lock::Lock> {
    crate::lock::hold(
        &paths::gray_home()
            .join("plugin-settings")
            .join(".essentials.lock"),
    )
}

fn current(values: &serde_json::Map<String, Value>, row: &Row) -> Value {
    match &row.kind {
        Kind::Bool(default) => match values.get(row.key) {
            Some(Value::Bool(b)) => Value::Bool(*b),
            _ => Value::Bool(*default),
        },
        Kind::Choice(..) | Kind::Timer(..) => match values.get(row.key) {
            Some(Value::String(s)) => Value::String(s.clone()),
            _ => Value::String(
                row.kind
                    .choices()
                    .map(|(_, default)| default.to_string())
                    .unwrap_or_default(),
            ),
        },
    }
}

pub fn step(key: &str) -> std::io::Result<()> {
    let Some(row) = declare(key) else {
        return Err(std::io::Error::other(format!("unknown setting {key:?}")));
    };
    let _lock = lock()?;
    let mut values = stored_all();
    let next = match &row.kind {
        Kind::Bool(_) => Value::Bool(!matches!(current(&values, row), Value::Bool(true))),
        Kind::Choice(choices, _) | Kind::Timer(_, choices, _) => {
            let cur = match current(&values, row) {
                Value::String(s) => s,
                _ => String::new(),
            };
            let i = choices.iter().position(|c| *c == cur).map_or(0, |i| i + 1);
            Value::String(choices[i % choices.len()].to_string())
        }
    };
    values.insert(key.to_string(), next);
    write_all(values)
}

pub fn set_choice(key: &str, value: &str) -> std::io::Result<()> {
    let Some(row) = declare(key) else {
        return Err(std::io::Error::other(format!("unknown setting {key:?}")));
    };
    let Kind::Choice(choices, _) = &row.kind else {
        return Err(std::io::Error::other(format!(
            "setting {key:?} is not a choice"
        )));
    };
    if !choices.contains(&value) {
        return Err(std::io::Error::other(format!(
            "invalid value {value:?} for {key:?}"
        )));
    }
    write_value(key, Value::String(value.to_string()))
}

fn write_value(key: &str, value: Value) -> std::io::Result<()> {
    let _lock = lock()?;
    let mut values = stored_all();
    values.insert(key.to_string(), value);
    write_all(values)
}

fn write_all(values: serde_json::Map<String, Value>) -> std::io::Result<()> {
    let text =
        serde_json::to_string_pretty(&Value::Object(values)).map_err(std::io::Error::other)?;
    let path = store_path();
    paths::write_atomic(&path, &text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn declare(key: &str) -> Option<&'static Row> {
    ROWS.iter().find(|r| r.key == key)
}

pub fn on(key: &str) -> bool {
    if let Some(Value::Bool(b)) = stored(key) {
        return b;
    }
    match declare(key).map(|r| &r.kind) {
        Some(Kind::Bool(default)) => *default,
        _ => false,
    }
}

pub fn choice(key: &str) -> String {
    if let Some(Value::String(s)) = stored(key) {
        return s;
    }
    declare(key)
        .and_then(|r| r.kind.choices())
        .map(|(_, default)| default.to_string())
        .unwrap_or_default()
}

pub fn migrate() {
    let Ok(_lock) = lock() else { return };
    let mut values = stored_all();
    let before = values.len();
    let mut off = false;
    for row in ROWS.iter().filter(|r| matches!(r.kind, Kind::Timer(..))) {
        match values.get(row.key) {
            Some(Value::Bool(true)) => {
                values.remove(row.key);
            }
            Some(Value::Bool(false)) => {
                values.insert(row.key.to_string(), Value::String("never".to_string()));
                off = true;
            }
            _ => {}
        }
    }
    if (off || values.len() != before)
        && let Err(e) = write_all(values)
    {
        eprintln!("essentials: settings were not updated: {e}");
    }
}

fn leading_number(s: &str) -> Option<u32> {
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|n| *n > 0)
}

pub fn cleanup_days() -> Option<u32> {
    leading_number(&choice("session_cleanup"))
}

pub fn recap_minutes() -> Option<u32> {
    leading_number(&choice("away_recap"))
}

pub fn notify_seconds() -> Option<u32> {
    leading_number(&choice("notify_on_finish"))
}

pub fn break_minutes() -> Option<u32> {
    leading_number(&choice("break_reminder"))
}
