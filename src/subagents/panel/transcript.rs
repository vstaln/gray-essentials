use serde_json::Value;
use std::path::PathBuf;

use crate::subagents::activity::transcript;

pub enum Item {
    User(String),
    Thinking(String),
    Text(String),
    Tool {
        id: Option<String>,
        name: String,
        summary: String,
        result: Option<(String, bool)>,
    },
}

pub fn session_path(session: &str) -> Option<PathBuf> {
    if session.is_empty() {
        return None;
    }
    Some(transcript(session))
}

fn task_text(text: &str) -> String {
    let body = text
        .split_once("# Task\n\n")
        .map(|(_, t)| t)
        .unwrap_or(text);
    let body = body.split("\n# ").next().unwrap_or(body).trim();
    body.to_string()
}

fn tool_summary(name: &str, args: &Value) -> String {
    for k in [
        "command",
        "file_path",
        "path",
        "pattern",
        "query",
        "url",
        "prompt",
        "task",
    ] {
        if let Some(s) = args.get(k).and_then(Value::as_str) {
            return s.to_string();
        }
    }
    let _ = name;
    match args {
        Value::Object(m) if !m.is_empty() => serde_json::to_string(args).unwrap_or_default(),
        _ => String::new(),
    }
}

fn result_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub fn parse_session(path: &PathBuf) -> Vec<Item> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut items: Vec<Item> = Vec::new();
    let mut first_user = true;
    for line in raw.lines() {
        let Ok(d) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(m) = d.get("message") else { continue };
        let role = m["role"].as_str().unwrap_or("");
        let Some(blocks) = m["content"].as_array() else {
            continue;
        };
        for b in blocks {
            match (role, b["type"].as_str().unwrap_or("")) {
                ("user", "text") => {
                    let t = b["text"].as_str().unwrap_or("");
                    if t.starts_with("[Context update]")
                        || t.starts_with("<kit>")
                        || t.trim().is_empty()
                    {
                        continue;
                    }
                    let t = if first_user {
                        task_text(t)
                    } else {
                        t.trim().to_string()
                    };
                    first_user = false;
                    items.push(Item::User(t));
                }
                ("assistant", "thinking") => {
                    let t = b["thinking"]
                        .as_str()
                        .or_else(|| b["text"].as_str())
                        .unwrap_or("")
                        .trim();
                    if !t.is_empty() {
                        items.push(Item::Thinking(t.to_string()));
                    }
                }
                ("assistant", "text") => {
                    let t = b["text"].as_str().unwrap_or("").trim();
                    if !t.is_empty() {
                        items.push(Item::Text(t.to_string()));
                    }
                }
                ("assistant", "tool_use") => {
                    let id = b["id"].as_str().map(str::to_string);
                    let name = b["name"].as_str().unwrap_or("tool").to_string();
                    let args = b
                        .get("args")
                        .or_else(|| b.get("input"))
                        .unwrap_or(&Value::Null);
                    items.push(Item::Tool {
                        id,
                        name: name.clone(),
                        summary: tool_summary(&name, args),
                        result: None,
                    });
                }
                (_, "tool_result") => {
                    let t = result_text(&b["content"]);
                    let is_err = b["is_error"].as_bool().unwrap_or(false);
                    let tid = b["tool_use_id"].as_str();
                    let mut attached = false;
                    if let Some(tid) = tid {
                        for it in items.iter_mut().rev() {
                            if let Item::Tool { id, result, .. } = it
                                && id.as_deref() == Some(tid)
                            {
                                *result = Some((t.clone(), is_err));
                                attached = true;
                                break;
                            }
                        }
                    }
                    if !attached {
                        for it in items.iter_mut().rev() {
                            if let Item::Tool { result, .. } = it
                                && result.is_none()
                            {
                                *result = Some((t, is_err));
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    items
}
