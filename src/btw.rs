use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::copy::session_path;
use crate::host::Host;
use crate::paths::gray_home;

const SYSTEM_NOTE: &str = "You are answering a side question (/btw) alongside the user's main session. Answer concisely using the provided session context and prior side-question thread. Do not alter or redirect the main task.";

fn sanitize_sid(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if clean.is_empty() {
        "session".to_string()
    } else {
        clean
    }
}

pub fn log_path(sid: &str) -> PathBuf {
    gray_home()
        .join("btw")
        .join(format!("{}.jsonl", sanitize_sid(sid)))
}

fn read_disk_log(sid: &str) -> Vec<(String, String)> {
    let Ok(raw) = std::fs::read_to_string(log_path(sid)) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| {
            Some((
                v.get("q").and_then(Value::as_str)?.to_string(),
                v.get("a").and_then(Value::as_str)?.to_string(),
            ))
        })
        .collect()
}

fn append_disk_log(sid: &str, question: &str, answer: &str) {
    let path = log_path(sid);
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return;
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let line = json!({"q": question, "a": answer, "ts": ts}).to_string();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(f, "{line}");
    }
}

pub fn latest_answer(sid: &str) -> Option<String> {
    read_disk_log(sid)
        .into_iter()
        .rev()
        .find_map(|(_, a)| (!a.trim().is_empty()).then(|| a.trim().to_string()))
}

fn build_prompt(transcript: &[Value], prior: &[(String, String)], question: &str) -> String {
    let mut out = String::new();
    if !transcript.is_empty() {
        out.push_str("<session_context>\n");
        for m in transcript {
            let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
            let text = m.get("text").and_then(Value::as_str).unwrap_or("").trim();
            if !text.is_empty() {
                out.push_str(role);
                out.push_str(": ");
                out.push_str(text);
                out.push('\n');
            }
        }
        out.push_str("</session_context>\n\n");
    }
    if !prior.is_empty() {
        out.push_str("<prior_btw_thread>\n");
        for (q, a) in prior {
            out.push_str("Q: ");
            out.push_str(q);
            out.push_str("\nA: ");
            out.push_str(a);
            out.push('\n');
        }
        out.push_str("</prior_btw_thread>\n\n");
    }
    out.push_str("Side question: ");
    out.push_str(question);
    out
}

fn promote(sid: &str, cwd: &str) -> Value {
    let exchanges = read_disk_log(sid);
    if exchanges.is_empty() {
        return json!({"text": "nothing to promote — no /btw thread yet"});
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let new_id = format!("btw-{ts}-{}", std::process::id());
    let sessions_dir = gray_home().join("sessions");
    if let Err(e) = std::fs::create_dir_all(&sessions_dir) {
        return json!({"text": format!("could not create sessions dir: {e}")});
    }
    let dest = sessions_dir.join(format!("{new_id}.jsonl"));

    let mut lines: Vec<String> = Vec::new();
    let mut model = String::new();
    let mut last_entry_id: u64 = 0;

    if let Some(src) = session_path(sid)
        && let Ok(raw) = std::fs::read_to_string(&src)
    {
        let mut iter = raw.lines();
        if let Some(first) = iter.next()
            && let Ok(meta) = serde_json::from_str::<Value>(first)
        {
            model = meta
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
        let header = json!({
            "id": new_id,
            "timestamp": ts,
            "cwd": cwd,
            "model": model,
            "origin": "btw",
        });
        lines.push(header.to_string());
        for line in iter {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                if let Some(eid) = v.get("entry_id").and_then(Value::as_u64) {
                    last_entry_id = last_entry_id.max(eid);
                }
                lines.push(line.to_string());
            }
        }
    } else {
        let header = json!({
            "id": new_id,
            "timestamp": ts,
            "cwd": cwd,
            "model": model,
            "origin": "btw",
        });
        lines.push(header.to_string());
    }

    for (q, a) in &exchanges {
        last_entry_id += 1;
        let parent = (last_entry_id > 1).then_some(last_entry_id - 1);
        lines.push(
            json!({
                "entry_id": last_entry_id,
                "parent_id": parent,
                "timestamp": ts,
                "message": {
                    "role": "user",
                    "content": [{"type": "text", "text": q}]
                }
            })
            .to_string(),
        );
        if !a.trim().is_empty() {
            last_entry_id += 1;
            lines.push(
                json!({
                    "entry_id": last_entry_id,
                    "parent_id": Some(last_entry_id - 1),
                    "timestamp": ts,
                    "message": {
                        "role": "assistant",
                        "content": [{"type": "text", "text": a}]
                    }
                })
                .to_string(),
            );
        }
    }

    let body = format!("{}\n", lines.join("\n"));
    if let Err(e) = std::fs::write(&dest, body) {
        return json!({"text": format!("could not write promoted session: {e}")});
    }
    let _ = std::fs::remove_file(log_path(sid));
    json!({"text": format!("promoted /btw thread to session {new_id} — run `gray --resume {new_id}`")})
}

pub fn command(host: &Arc<Host>, params: &Value, argv: &[String], raw: &str) -> Value {
    let sid = params["session"]["id"].as_str().unwrap_or("").to_string();
    let cwd = params["cwd"].as_str().unwrap_or(".");
    let trimmed = raw.trim();
    let question = if trimmed.is_empty() {
        argv.join(" ")
    } else {
        trimmed.to_string()
    };
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => {
            if let Some(ans) = latest_answer(&sid) {
                json!({"text": ans})
            } else {
                json!({"text": "usage: /btw <question> | clear | log | promote"})
            }
        }
        ["clear"] => {
            let _ = std::fs::remove_file(log_path(&sid));
            json!({"text": "cleared /btw thread"})
        }
        ["log"] => {
            let exchanges = read_disk_log(&sid);
            if exchanges.is_empty() {
                return json!({"text": "no /btw thread yet — /btw <question> starts one"});
            }
            let mut out = String::new();
            for (i, (q, a)) in exchanges.iter().enumerate() {
                out.push_str(&format!("{}. Q: {q}\n   A: {a}\n", i + 1));
            }
            json!({"text": out.trim_end()})
        }
        ["promote"] => promote(&sid, cwd),
        _ => {
            let host = Arc::clone(host);
            let sid_bg = sid;
            std::thread::spawn(move || {
                host.status("btw", "btw: thinking…");
                let transcript = host.transcript(24).unwrap_or_default();
                let prior = read_disk_log(&sid_bg);
                let prompt = build_prompt(&transcript, &prior, &question);
                let answer = host.complete(SYSTEM_NOTE, &prompt, 2048);
                host.status("btw", "");
                match answer {
                    Some(text) => {
                        append_disk_log(&sid_bg, &question, &text);
                        host.say_card(&format!("Q: {question}\n\n{text}"), "btw");
                    }
                    None => {
                        host.say_card("btw failed — no model response", "btw");
                    }
                }
            });
            json!({})
        }
    }
}
