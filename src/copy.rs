//! /copy — the last assistant message of the current session to the OS
//! clipboard. Core's version read the live agent; the session jsonl holds
//! the same text, so the plugin reads `sessions/<sid>.jsonl` (sid arrives in
//! command/run params.session.id; newest file is the fallback).

use serde_json::{Value, json};

use crate::paths::gray_home;

pub fn message_text(message: &Value) -> Option<String> {
    let text = message["content"]
        .as_array()?
        .iter()
        .filter(|b| b["type"].as_str() == Some("text"))
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    (!text.trim().is_empty()).then(|| text.trim().to_string())
}

fn nth_reply(path: &std::path::Path, n: usize) -> Result<String, usize> {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    let mut seen = 0;
    let mut taken = false;
    for line in raw.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        let Some(text) = message_text(message) else {
            continue;
        };
        match message["role"].as_str() {
            Some("user") => taken = false,
            Some("assistant") if !taken => {
                taken = true;
                seen += 1;
                if seen == n {
                    return Ok(text);
                }
            }
            _ => {}
        }
    }
    Err(seen)
}

pub fn session_path(sid: &str) -> Option<std::path::PathBuf> {
    let env_sid = std::env::var("GRAY_SESSION_ID").unwrap_or_default();
    let sid = if sid.is_empty() {
        env_sid.as_str()
    } else {
        sid
    };
    if !sid.is_empty() {
        let p = gray_home().join("sessions").join(format!("{sid}.jsonl"));
        if p.is_file() {
            return Some(p);
        }
    }
    std::fs::read_dir(gray_home().join("sessions"))
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// pbcopy / clip / wl-copy / xclip / xsel — first helper found wins.
pub fn copy_to_clipboard(text: &str) -> bool {
    #[cfg(target_os = "macos")]
    let helpers: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "windows")]
    let helpers: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let helpers: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    for (bin, args) in helpers {
        let Ok(mut c) = std::process::Command::new(bin)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            continue;
        };
        use std::io::Write;
        let ok = c
            .stdin
            .as_mut()
            .is_some_and(|i| i.write_all(text.as_bytes()).is_ok())
            && c.wait().is_ok_and(|s| s.success());
        if ok {
            return true;
        }
    }
    false
}

/// `command/run` for /copy — `params.session.id` names the live session.
pub fn copy_command_with(session_id: &str, argv: &[String]) -> Value {
    if argv.first().map(String::as_str) == Some("btw") {
        let Some(text) = crate::btw::latest_answer(session_id) else {
            return json!({"text": "nothing to copy — no /btw answer yet"});
        };
        return if copy_to_clipboard(&text) {
            json!({"text": format!("copied {} chars from /btw to clipboard", text.chars().count())})
        } else {
            json!({"text": format!("no clipboard available — /btw answer:\n{text}")})
        };
    }
    let n = match argv {
        [] => 1,
        [n] => match n.parse::<usize>() {
            Ok(n) if n > 0 => n,
            _ => return json!({"text": USAGE}),
        },
        _ => return json!({"text": USAGE}),
    };
    copy_reply(session_id, n)
}

const USAGE: &str = "usage: /copy [n|btw]";

fn copy_reply(session_id: &str, n: usize) -> Value {
    let Some(path) = session_path(session_id) else {
        return json!({"text": "nothing to copy \u{2014} no session file found"});
    };
    let text = match nth_reply(&path, n) {
        Ok(text) => text,
        Err(0) => {
            return json!({"text": "nothing to copy yet \u{2014} no assistant response this session"});
        }
        Err(1) => return json!({"text": "there is only 1 reply in this chat"}),
        Err(seen) => return json!({"text": format!("there are only {seen} replies in this chat")}),
    };
    if copy_to_clipboard(&text) {
        json!({"text": format!("copied {} chars to clipboard", text.chars().count())})
    } else {
        json!({"text": format!("no clipboard available \u{2014} response:\n{text}")})
    }
}
