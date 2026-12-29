use serde_json::{Value, json};
use std::io::{self, BufRead};
use std::sync::Mutex;

use super::activity::transcript;
use super::{narrow, supervisor::backend};

const USAGE: &str = "Subagents: spawn with `kit subagent_spawn`, never `gray subagents run`. Fan independent work out with `tasks` (1-8). A finished child's report arrives as your next message: end your turn instead of polling with `kit subagent_check`. `kit subagent_message` steers a running child or gives an idle named one more work, `kit subagent_stop` ends. Subagents can start their own subagents and message each other by name. Pass a descriptive `name`; omit `model` to inherit the session's model, or prefix with a connected provider (`provider/model`, e.g. `openai/gpt-6.2-sol`) when routing across providers. Set `isolation: worktree` when parallel runs edit one repo, and pass `cwd: <repo>` when this session's cwd is not that repo — a worktree is cut from `cwd` (default: this session's cwd) and a non-repo base fails before the child starts. Runs are detached and outlive this session. The `gray subagents` CLI is the fallback; `--help` documents it.";

fn continued_from(sid: &str) -> Option<(String, u64)> {
    let file = io::BufReader::new(std::fs::File::open(transcript(sid)).ok()?);
    let first = file
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .find(|row| row["message"]["role"] == "user")?;
    let text = first["message"]["content"]
        .as_array()?
        .iter()
        .find_map(|block| block["text"].as_str())?;
    let line = text.lines().next()?.strip_suffix('.')?;
    let source = match line.strip_prefix("Continue from chat ") {
        Some(id) => id,
        None => {
            line.strip_prefix("Continue from the \"")?
                .strip_suffix(')')?
                .rsplit_once("\" chat (")?
                .1
        }
    };
    Some((source.to_string(), first["timestamp"].as_u64()?))
}

fn adopt_continued_runs(sid: &str) -> bool {
    let Some((source, before_ms)) = continued_from(sid) else {
        return true;
    };
    backend(
        "adopt",
        json!({"source": source, "before_ms": before_ms, "session": {"id": sid}}),
        None,
        None,
    )
    .is_ok_and(|v| v["done"] == true)
}

static ADOPTION_CHECKED: Mutex<Option<String>> = Mutex::new(None);

fn adopt_once(sid: &str) {
    let mut checked = ADOPTION_CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if checked.as_deref() != Some(sid) && adopt_continued_runs(sid) {
        *checked = Some(sid.to_string());
    }
}

fn notices(args: Value) -> String {
    backend("context", args, None, None)
        .ok()
        .and_then(|v| v["text"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn context(params: &Value) -> String {
    if std::env::var_os("GRAY_SUBAGENTS_ACTIVE").is_some() {
        return match std::env::var_os("GRAY_SUBAGENTS_RUN") {
            Some(_) => notices(json!({})),
            None => String::new(),
        };
    }
    let session = params.get("session").cloned().unwrap_or(json!({}));
    if let Some(sid) = session["id"].as_str().filter(|s| !s.is_empty()) {
        adopt_once(sid);
    }
    let cwd = params["cwd"].as_str().unwrap_or("");
    let notices = notices(json!({"cwd": cwd, "session": session}));
    let mut text = format!("{USAGE}\n{notices}");
    let grant = narrow::prompt_context();
    if !grant.is_empty() {
        text.push('\n');
        text.push_str(&grant);
    }
    text
}
