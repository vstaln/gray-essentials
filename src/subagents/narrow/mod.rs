//! gray-narrow — capability narrowing for delegated gray children. A session
//! with GRAY_NARROW_GRANT may only call the tools it names, and whatever it
//! delegates can only shrink that set.

mod cli;
mod grant;
mod spawn;

pub use cli::narrow_cli;
pub use spawn::gray_binary;

use serde_json::{Value, json};

use grant::{append_ledger, current_grant, deny_event, depth_config, grant_allows, primary_arg};
use spawn::do_run_narrow;

pub const TOOL: &str = "narrow_delegate";

pub fn tool_def() -> Value {
    json!({
        "name": TOOL,
        "label": "Started restricted agent",
        "preview": "{name} · {tools}\n{task|firstline}",
        "description": "Spawn a detached `gray -p` child agent whose tool grant is a strict subset of this session's grant — the child can never exceed the parent set, and every grant is recorded in an append-only ledger (~/.gray/narrow-ledger.jsonl). tools is a comma-separated allowlist: 'read,grep' = those tools; 'bash:git*' = bash constrained to git commands; omit it to inherit this session's full grant. Gated capabilities (bash) need approve='tool:bash'. Use for work that should run with least privilege.",
        "parameters": {
            "type": "object",
            "properties": {
                "task": {"type": "string", "description": "the child's assignment"},
                "tools": {"type": "string", "description": "comma-separated capability allowlist, e.g. 'read,grep,bash:git*'; omit to inherit"},
                "name": {"type": "string", "description": "short descriptive run label like 'auth-survey' or 'fix-flaky-test' [a-zA-Z0-9][a-zA-Z0-9_-]* — shown in the Agents panel; always pass a meaningful name so runs are identifiable (a task-derived slug is used when omitted)"},
                "approve": {"type": "string", "description": "comma-separated gated capabilities to approve, e.g. 'tool:bash'"}
            },
            "required": ["task"]
        }
    })
}

pub fn tool_before(params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("args").cloned().unwrap_or(json!({}));
    let session = params["session"]["id"].as_str().unwrap_or("");
    match grant_allows(name, &args) {
        None | Some(true) => json!({"decision": "allow"}),
        Some(false) => {
            let grant = current_grant().unwrap_or_default();
            let _ = append_ledger(&deny_event(
                session,
                name,
                &primary_arg(name, &args),
                &grant,
            ));
            json!({
                "decision": "deny",
                "reason": format!("{name} is outside this session's narrowed grant ({}) — logged in the narrowing ledger; finish without it or report the blocker", grant.join(","))
            })
        }
    }
}

pub fn prompt_context() -> String {
    let Some(grant) = current_grant() else {
        return String::new();
    };
    let (depth, max, _) = depth_config();
    let held = if grant.is_empty() {
        "nothing (empty grant — every tool call will be denied)".to_string()
    } else {
        grant.join(", ")
    };
    format!(
        "[narrow] This session's tool grant is narrowed to: {held} (depth {depth}/{max}). \
         Calls outside it are denied and logged in the narrowing ledger. You may delegate \
         further with the narrow_delegate tool or `gray narrow run` (which need tool:narrow_delegate \
         / tool:bash in the grant) — grants can only shrink. \
         If a needed tool is denied, report it rather than retrying."
    )
}

/// tool/call → narrow_delegate: same spawn path as `narrow run`.
pub fn tool_call(params: &Value) -> Value {
    let args = &params["args"];
    let task = args["task"].as_str().unwrap_or("").trim();
    if task.is_empty() || task.len() > 32000 || task.contains('\0') {
        return json!({"content": "narrow_delegate: task must be 1–32000 non-NUL characters", "is_error": true});
    }
    let cwd = params["session"]["cwd"]
        .as_str()
        .map(str::to_string)
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| ".".into());
    match do_run_narrow(
        task,
        args["tools"].as_str(),
        args["name"].as_str(),
        args["approve"].as_str(),
        None,
        None,
        &cwd,
        "delegate-tool",
        params["session"]["id"].as_str().unwrap_or(""),
    ) {
        Ok(text) => json!({"content": text}),
        Err(e) => json!({"content": format!("narrow_delegate refused: {e}"), "is_error": true}),
    }
}
