use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const REQUEST_CHARS: usize = 1_600;
const REPLY_CHARS: usize = 1_200;
const EARLIER_REQUESTS: usize = 3;
const EARLIER_CHARS: usize = 200;
const PENDING_CHARS: usize = 4_800;
const EARLIER: &str = "\n\nRequests before that, oldest first:\n";
const STEPS: usize = 8;
const STEP_CHARS: usize = 160;
const RECALL: &str = "\n\nEarlier turns: `kit recall --id ";
const TITLE_CHARS: usize = 60;
const MAX_TITLE_CHARS: usize = 80;

const SYNTHETIC_USER_PREFIXES: &[&str] = &[
    "[Context update]",
    "[Background task notification]",
    "[Background jobs still running]",
    "[Wake] ",
    "[Cron delivery: ",
    "<monitor-event ",
    "Your usage limit has reset.",
    "You can continue now. Pick up",
    "<system-reminder>",
    "Subagent finished",
    "[Harness note]",
    "The conversation history before this point was compacted",
];

pub fn command(params: &Value) -> Value {
    let root = crate::paths::gray_home().join("sessions");
    let current = params["session"]["id"].as_str().unwrap_or("");
    let cwd = params["session"]["cwd"]
        .as_str()
        .filter(|c| !c.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let raw = params.get("raw").and_then(Value::as_str).unwrap_or("");
    let (source, extra) = split_source(&root, raw);

    let stays = params["same_chat"] == true
        && valid_id(current)
        && source.as_deref().is_none_or(|id| id == current)
        && has_real_turns(&root, current);
    let text = match source {
        Some(id) => build(&root, &id),
        None if valid_id(current) && has_real_turns(&root, current) => build(&root, current),
        None => recalled(&root, &cwd)
            .and_then(|id| build(&root, &id))
            .or_else(|| latest_here(&root, &cwd, current)),
    };
    match text {
        Some(text) => {
            let text = match extra {
                Some(extra) => format!("{text}\n\n{}", redact(&extra)),
                None => text,
            };
            let new = if stays { "/new --here" } else { "/new" };
            json!({"slash": format!("{new} {text}")})
        }
        None => json!({"text": "nothing to continue"}),
    }
}

pub fn for_session(id: &str) -> Option<String> {
    let root = crate::paths::gray_home().join("sessions");
    if !valid_id(id) {
        return None;
    }
    build(&root, id)
}

pub fn has_turns(id: &str) -> bool {
    valid_id(id) && has_real_turns(&crate::paths::gray_home().join("sessions"), id)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn session_file(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}.jsonl"))
}

fn split_source(root: &Path, raw: &str) -> (Option<String>, Option<String>) {
    let rest = raw.trim();
    if rest.is_empty() {
        return (None, None);
    }
    let (token, tail) = match rest.split_once(char::is_whitespace) {
        Some((t, r)) => (t, r.trim()),
        None => (rest, ""),
    };
    let tail = (!tail.is_empty()).then(|| tail.to_string());
    let lower = token.to_lowercase();
    if valid_id(&lower) && session_file(root, &lower).is_file() {
        return (Some(lower), tail);
    }
    if lower.chars().count() >= 8
        && lower.contains('-')
        && valid_id(&lower)
        && let Some(id) = unique_prefix(root, &lower)
    {
        return (Some(id), tail);
    }
    (None, Some(rest.to_string()))
}

fn unique_prefix(root: &Path, prefix: &str) -> Option<String> {
    let mut hits = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".jsonl").map(str::to_string)
        })
        .filter(|id| id.starts_with(prefix));
    match (hits.next(), hits.next()) {
        (Some(id), None) => Some(id),
        _ => None,
    }
}

pub fn fnv1a_hex(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn canonical(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn recalled(root: &Path, cwd: &Path) -> Option<String> {
    let current = canonical(cwd);
    let path = root
        .join("remembered")
        .join(format!("{}.txt", fnv1a_hex(&current.display().to_string())));
    let content = std::fs::read_to_string(path).ok()?;
    let mut lines = content.lines();
    let stored = PathBuf::from(lines.next()?.trim());
    if canonical(&stored) != current && stored != current {
        return None;
    }
    let id = lines.next()?.trim().to_string();
    (valid_id(&id) && session_file(root, &id).is_file()).then_some(id)
}

fn header_cwd(path: &Path) -> Option<PathBuf> {
    let file = std::fs::File::open(path).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    let header: Value = serde_json::from_str(line.trim()).ok()?;
    header["cwd"].as_str().map(PathBuf::from)
}

fn latest_here(root: &Path, cwd: &Path, skip: &str) -> Option<String> {
    let here = canonical(cwd);
    let mut files: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".jsonl")?.to_string();
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, id))
        })
        .filter(|(_, id)| id != skip && valid_id(id))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files.into_iter().find_map(|(_, id)| {
        let stored = header_cwd(&session_file(root, &id))?;
        if canonical(&stored) != here && stored != here {
            return None;
        }
        let entries = load(&session_file(root, &id))?;
        let first = entries.iter().find_map(real_user_text)?;
        if auxiliary(&first) {
            return None;
        }
        build(root, &id)
    })
}

fn auxiliary(first: &str) -> bool {
    let first = first.trim_start();
    let head: String = first.chars().take(160).collect();
    first.starts_with("[Background task notification]")
        || head.contains("subagent of a parent Gray")
        || (head.starts_with("You are") && head.contains(" worker"))
}

fn load(path: &Path) -> Option<Vec<Value>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut by_id: HashMap<u64, Value> = HashMap::new();
    let mut last = None;
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(id) = v.get("entry_id").and_then(Value::as_u64) {
            last = Some(id);
            by_id.insert(id, v);
        }
    }
    let mut chain = Vec::new();
    let mut at = last;
    while let Some(id) = at {
        let Some(entry) = by_id.remove(&id) else {
            break;
        };
        at = entry.get("parent_id").and_then(Value::as_u64);
        chain.push(entry);
    }
    chain.reverse();
    Some(chain)
}

fn has_real_turns(root: &Path, id: &str) -> bool {
    load(&session_file(root, id)).is_some_and(|e| e.iter().any(|e| real_user_text(e).is_some()))
}

fn text_content(message: &Value) -> String {
    message["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn real_user_text(entry: &Value) -> Option<String> {
    let message = &entry["message"];
    if message["role"] != "user" || message["injected"] == true {
        return None;
    }
    let blocks = message["content"].as_array()?;
    if blocks.iter().any(|b| b["type"] == "tool_result") {
        return None;
    }
    let mut text = text_content(message);
    if text.is_empty() {
        if blocks.iter().any(|b| b["type"] == "image") {
            text = "[Image]".to_string();
        } else if blocks.iter().any(|b| b["type"] == "media") {
            text = "[File]".to_string();
        }
    }
    let head = text.trim_start();
    if head.is_empty() || SYNTHETIC_USER_PREFIXES.iter().any(|p| head.starts_with(p)) {
        return None;
    }
    Some(text)
}

fn redact(text: &str) -> String {
    static CREDENTIAL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(?:(?:fw_|sk[-_]|gh[pousr]_|github_pat_|xox[bap]-)[\w.-]{8,}|(?:bearer\s+|(?:api[_-]?key|password|secret|token)["']?\s*[:=]\s*["']?)[^\s"',;]+)"#).unwrap()
    });
    CREDENTIAL.replace_all(text, "<redacted>").into_owned()
}

fn read_title(root: &Path, id: &str) -> Option<String> {
    let raw = std::fs::read_to_string(root.join(format!("{id}.title"))).ok()?;
    let title: String = redact(&raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect();
    (!title.is_empty()).then_some(title)
}

fn build(root: &Path, id: &str) -> Option<String> {
    let entries = load(&session_file(root, id))?;
    let start = match entries
        .iter()
        .rposition(|e| e["compaction_boundary"] == true)
    {
        Some(i) if i + 1 < entries.len() => i + 1,
        _ => 0,
    };
    let mut active = &entries[start..];
    if start > 0 && !active.iter().any(|e| real_user_text(e).is_some()) {
        let previous = entries[..start - 1]
            .iter()
            .rposition(|e| e["compaction_boundary"] == true);
        active = &entries[previous.map_or(0, |i| i + 1)..];
    }
    let mut requests = Vec::new();
    let mut answered = None;
    for (at, e) in active.iter().enumerate() {
        if final_reply(e) {
            answered = Some(at);
        }
        if let Some(text) = real_user_text(e) {
            for request in unpack(&text) {
                requests.push((at, redact(&request)));
            }
        } else if e["message"]["injected"] == true
            && let Some(blocks) = e["message"]["content"].as_array()
            && blocks
                .first()
                .and_then(|b| b["text"].as_str())
                .is_some_and(|s| {
                    s.starts_with("The user's own messages from the part of the conversation")
                })
        {
            for text in blocks.iter().skip(1).filter_map(|b| b["text"].as_str()) {
                if let Some(text) = text
                    .strip_prefix("<message>\n")
                    .and_then(|s| s.strip_suffix("\n</message>"))
                {
                    for request in unpack(text) {
                        requests.push((at, redact(&request)));
                    }
                }
            }
        }
    }
    let title = read_title(root, id).or_else(|| requests.first().map(|(_, s)| short_title(s)));
    let last_user = requests.pop();
    let last_reply = active.iter().enumerate().rev().find_map(|(at, e)| {
        if e["message"]["role"] != "assistant" {
            return None;
        }
        let text = redact(text_content(&e["message"]).trim());
        (!text.is_empty()).then_some((at, text))
    });
    let asked_at = last_user.as_ref().map(|(at, _)| *at);
    let replied_at = last_reply.as_ref().map(|(at, _)| *at);
    let since = replied_at.unwrap_or(0);
    let steps: Vec<String> = active[since..].iter().flat_map(steps_in).collect();

    let mut out = match &title {
        Some(t) => format!("Continue from the \"{t}\" chat ({id})."),
        None => format!("Continue from chat {id}."),
    };
    let mut quoted_something = false;
    if let Some((_, text)) = &last_user {
        let (head, cut) = head_slice(text, REQUEST_CHARS);
        out.push_str("\n\nLast request:\n");
        out.push_str(&quoted(&head, false, cut));
        quoted_something = true;
    }
    if !requests.is_empty() {
        let mut earlier = Vec::new();
        let mut left = PENDING_CHARS;
        for (at, text) in requests.iter().rev() {
            let pending = answered.is_none_or(|reply| *at > reply);
            if left == 0 || (!pending && earlier.len() >= EARLIER_REQUESTS) {
                break;
            }
            let limit = if pending {
                REQUEST_CHARS
            } else {
                EARLIER_CHARS
            };
            let line = format!("- {}", one_line(text, limit.min(left)));
            left = left.saturating_sub(line.chars().count() + 1);
            earlier.push(line);
        }
        earlier.reverse();
        out.push_str(EARLIER);
        out.push_str(&quoted(&earlier.join("\n"), false, false));
    }
    if let Some((at, text)) = last_reply {
        let (tail, cut) = tail_slice(&text, REPLY_CHARS);
        out.push_str(if Some(at) < asked_at {
            "\n\nThe last reply came before that request. It ended:\n"
        } else {
            "\n\nWhere it left off (end of the last reply):\n"
        });
        out.push_str(&quoted(&tail, cut, false));
        quoted_something = true;
    }
    if !steps.is_empty() {
        let shown = &steps[steps.len().saturating_sub(STEPS)..];
        out.push_str(&format!(
            "\n\nAfter that it took {} more steps without another reply. The last {}:\n",
            steps.len(),
            shown.len()
        ));
        out.push_str(&quoted(&shown.join("\n"), false, false));
        quoted_something = true;
    }
    let spills = collect_recent_spills(active);
    if !spills.is_empty() {
        out.push_str(
            "\n\nSpilled outputs still on disk (inspect with `gray spill head|tail|slice|grep <handle>`):\n",
        );
        out.push_str(&quoted(&spills.join("\n"), false, false));
        quoted_something = true;
    }
    let subagents = collect_session_subagents(id);
    if !subagents.is_empty() {
        out.push_str(
            "\n\nActive or recent subagents for this chat (inspect with `kit subagent_check` / `kit subagent_message`):\n",
        );
        out.push_str(&quoted(&subagents.join("\n"), false, false));
        quoted_something = true;
    }
    if let Some(entry_id) = asked_at.and_then(|at| active[at]["entry_id"].as_u64()) {
        out.push_str(&format!(
            "{RECALL}{id}:{entry_id} --around 5` (raise --around for more). Every step with its output: `{}`.",
            session_file(root, id).display()
        ));
    }
    quoted_something.then(|| redact(&out))
}

fn final_reply(entry: &Value) -> bool {
    let message = &entry["message"];
    message["role"] == "assistant"
        && !message["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "tool_use"))
        && !text_content(message).trim().is_empty()
}

fn unpack(text: &str) -> Vec<String> {
    let (typed, prompt) = match text.split_once("\n<command-prompt>\n") {
        Some((typed, body)) => (
            typed,
            body.trim_end()
                .strip_suffix("\n</command-prompt>")
                .unwrap_or(body),
        ),
        None if text.contains(RECALL) => (text, text),
        None => return vec![text.to_string()],
    };
    if !prompt.starts_with("Continue from ") {
        return vec![typed.to_string()];
    }
    let original = prompt.split_once(RECALL).map_or(prompt, |(body, _)| body);
    let mut requests = Vec::new();
    if let Some((_, earlier)) = original.split_once(EARLIER) {
        requests.extend(
            earlier
                .lines()
                .map_while(|s| s.strip_prefix("> - "))
                .map(str::to_string),
        );
    }
    requests.extend(carried_request(original));
    requests.extend(appended_request(prompt).map(str::to_string));
    requests
}

fn appended_request(prompt: &str) -> Option<&str> {
    prompt
        .split_once(RECALL)
        .and_then(|(_, rest)| rest.split_once("\n\n"))
        .map(|(_, words)| words.trim())
        .filter(|words| {
            !words.is_empty() && !SYNTHETIC_USER_PREFIXES.iter().any(|p| words.starts_with(p))
        })
}

fn steps_in(entry: &Value) -> Vec<String> {
    entry["message"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "tool_use")
        .map(|block| {
            let args = &block["args"];
            let detail = ["command", "path", "query", "url"]
                .iter()
                .find_map(|key| args[*key].as_str())
                .unwrap_or("");
            let name = block["name"].as_str().unwrap_or("tool");
            format!("- {name}: {}", one_line(detail, STEP_CHARS))
        })
        .collect()
}

fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (head, cut) = head_slice(&flat, max);
    if cut { format!("{head}…") } else { head }
}

fn collect_recent_spills(entries: &[Value]) -> Vec<String> {
    let spill_dir = crate::paths::gray_home().join("spill");
    let mut tool_desc: HashMap<String, String> = HashMap::new();
    for entry in entries {
        if entry["message"]["role"] != "assistant" {
            continue;
        }
        let Some(blocks) = entry["message"]["content"].as_array() else {
            continue;
        };
        for block in blocks {
            if block["type"] != "tool_use" {
                continue;
            }
            let Some(id) = block["id"].as_str() else {
                continue;
            };
            let name = block["name"].as_str().unwrap_or("tool");
            let args = &block["args"];
            let detail = args["command"]
                .as_str()
                .or_else(|| args["path"].as_str())
                .or_else(|| args["query"].as_str())
                .map(|s| {
                    let first = s.lines().next().unwrap_or("").trim();
                    let (short, cut) = head_slice(first, 60);
                    if cut { format!("{short}…") } else { short }
                });
            let label = match detail {
                Some(d) if !d.is_empty() => format!("{name}: {d}"),
                _ => name.to_string(),
            };
            tool_desc.insert(id.to_string(), label);
        }
    }
    let mut seen = Vec::new();
    let mut rows = Vec::new();
    for entry in entries.iter().rev() {
        let Some(blocks) = entry["message"]["content"].as_array() else {
            continue;
        };
        for block in blocks {
            if block["type"] != "tool_result" {
                continue;
            }
            let Some(content) = block["content"].as_str() else {
                continue;
            };
            let id = block["id"].as_str().unwrap_or("");
            let mut rest = content;
            let marker = "gray spill head ";
            while let Some(pos) = rest.find(marker) {
                let after = &rest[pos + marker.len()..];
                let handle: String = after.chars().take(16).collect();
                rest = after;
                if handle.len() != 16
                    || !handle
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    || seen.contains(&handle)
                    || !spill_dir.join(format!("{handle}.txt")).is_file()
                {
                    continue;
                }
                seen.push(handle.clone());
                let label = tool_desc
                    .get(id)
                    .map(|s| format!(" ({s})"))
                    .unwrap_or_default();
                rows.push(format!("- {handle}{label}"));
                if rows.len() >= 6 {
                    rows.reverse();
                    return rows;
                }
            }
        }
    }
    rows.reverse();
    rows
}

fn collect_session_subagents(session_id: &str) -> Vec<String> {
    let dir = crate::paths::gray_home().join("subagents").join("runs");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut live: Vec<(std::time::SystemTime, String)> = Vec::new();
    let mut recent: Vec<(std::time::SystemTime, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read(&path) else {
            continue;
        };
        if !raw
            .windows(session_id.len().max(1))
            .any(|w| w == session_id.as_bytes())
        {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
            continue;
        };
        if v["session_id"].as_str() != Some(session_id) {
            continue;
        }
        let name = v["name"].as_str().unwrap_or("");
        let status = v["status"].as_str().unwrap_or("unknown");
        if name.is_empty() {
            continue;
        }
        let model = v["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .map(|m| format!(", {m}"))
            .unwrap_or_default();
        let row = format!("- {name} [{status}{model}]");
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if matches!(status, "running" | "waiting" | "queued" | "stopping") {
            live.push((mtime, row));
        } else {
            recent.push((mtime, row));
        }
    }
    live.sort_by_key(|(t, _)| *t);
    recent.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    recent.truncate(4);
    recent.reverse();
    live.into_iter().chain(recent).map(|(_, row)| row).collect()
}

fn carried_request(text: &str) -> Option<String> {
    if !text.starts_with("Continue from ") {
        return None;
    }
    if let Some(added) = appended_request(text) {
        return Some(added.to_string());
    }
    let (_, rest) = text.split_once("\n\nLast request:\n")?;
    let lines: Vec<&str> = rest
        .lines()
        .map_while(|l| l.strip_prefix('>'))
        .map(|l| l.strip_prefix(' ').unwrap_or(l))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn short_title(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TITLE_CHARS)
        .collect()
}

fn head_slice(text: &str, max: usize) -> (String, bool) {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max).collect();
    (head, chars.next().is_some())
}

fn tail_slice(text: &str, max: usize) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return (text.to_string(), false);
    }
    let mut start = chars.len() - max;
    if let Some(off) = chars[start..].iter().position(|c| c.is_whitespace())
        && start + off + 1 < chars.len()
    {
        start += off + 1;
    }
    (chars[start..].iter().collect(), true)
}

fn quoted(body: &str, leading_ellipsis: bool, trailing_ellipsis: bool) -> String {
    let mut text = body.replace("**", "");
    if leading_ellipsis {
        text.insert(0, '…');
    }
    if trailing_ellipsis {
        text.push('…');
    }
    text.lines()
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod handoff_fix_tests {
    use super::*;

    #[test]
    fn carried_request_prefers_user_text_appended_after_handoff() {
        let prompt = concat!(
            "Continue from the \"old\" chat (abc-123).\n\n",
            "Last request:\n",
            "> old prompt\n\n",
            "Where it left off (end of the last reply):\n",
            "> done\n\n",
            "Earlier turns: `kit recall --id abc-123:10 --around 5` (raise --around for more).\n\n",
            "yeah go ahead and prepare 0.3 and compare with t3code"
        );
        assert_eq!(
            carried_request(prompt).as_deref(),
            Some("yeah go ahead and prepare 0.3 and compare with t3code")
        );
    }

    #[test]
    fn carried_request_ignores_synthetic_wake_tail() {
        let prompt = concat!(
            "Continue from the \"old\" chat (abc-123).\n\n",
            "Last request:\n",
            "> real task\n\n",
            "Earlier turns: `kit recall --id abc-123:10 --around 5` (raise --around for more).\n\n",
            "You can continue now. Pick up the task where you left off."
        );
        assert_eq!(carried_request(prompt).as_deref(), Some("real task"));
    }
}
