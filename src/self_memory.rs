use std::sync::{Mutex, MutexGuard};

use serde_json::{Value, json};

pub const TOOL_NAME: &str = "context_trim";

const WORTH_IT: u64 = 15_000;

struct State {
    old_output: u64,
    told_at: u64,
    asked: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    old_output: 0,
    told_at: 0,
    asked: false,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn tool_def() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": "Stop sending yourself the command output older than your last 10 steps. Each one is replaced by a line that says how to read it back. Write in notes what you still need from it: findings, paths, numbers, decisions. The next request misses the cache, so use it seldom.",
        "parameters": {
            "type": "object",
            "required": ["notes"],
            "properties": {"notes": {"type": "string", "description": "What you still need from the old output"}}
        },
        "label": "Cleared old output",
        "preview": "{notes|firstline}"
    })
}

pub fn tool_call(params: &Value) -> Value {
    let notes = params["args"]["notes"].as_str().unwrap_or("").trim();
    let mut state = state();
    if notes.is_empty() || state.old_output < WORTH_IT {
        return json!({"content": "Nothing was cleared: it needs --notes and a lot of old output.", "is_error": true});
    }
    state.asked = true;
    json!({"content": format!("Old output is cleared from the next step on. Your notes:\n{notes}")})
}

pub fn context_trim(params: &Value) -> Value {
    let mut state = state();
    state.old_output = params["old_output"].as_u64().unwrap_or(0);
    state.told_at = state.told_at.min(state.old_output);
    json!({"clear": std::mem::take(&mut state.asked)})
}

pub fn tool_after(params: &Value) -> Value {
    let mut state = state();
    if state.asked || state.old_output < state.told_at + WORTH_IT {
        return json!({});
    }
    state.told_at = state.old_output;
    let content = params["content"].as_str().unwrap_or("");
    json!({"content": format!(
        "{content}\n\n[About {}k tokens of your context are old command output. Once you are done with it, `kit {TOOL_NAME} --notes \"what you still need from it\"` clears it.]",
        state.old_output / 1000
    )})
}
