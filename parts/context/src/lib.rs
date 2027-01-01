//! gray-context — small things worth having in the prompt, and what it costs.
//!
//! Each part lives in `mods/` with its own `~/.gray/<name>/` state:
//! - `prompt/context` → context-pin, include, dirty-guard, joined.
//! - `input/submit`   → gh-issues (rewrite `#N` mentions with issue titles).
//! - `event/notify`   → cacheopt (`turn_end` usage → cache stats).
//! - `command/run`    → routed by `params.name` to the owning part.
//!
//! Summarizing, capping long tool output and reading rule files are Gray's own
//! now, so the parts that did those are gone.

use std::io::{BufRead, IsTerminal, Write};

use serde_json::{Value, json};

mod parts;

#[allow(dead_code)]
#[path = "mods/cacheopt.rs"]
mod cacheopt;
#[allow(dead_code)]
#[path = "mods/dirty.rs"]
mod dirty;
#[allow(dead_code)]
#[path = "mods/ghissues.rs"]
mod ghissues;
#[allow(dead_code)]
#[path = "mods/include.rs"]
mod include;
#[allow(dead_code)]
#[path = "mods/pin.rs"]
mod pin;

const PARTS: &[parts::Part] = &[
    parts::Part {
        name: "cacheopt",
        default: false,
        description: "prompt-cache hit rate per turn (/cachestats)",
    },
    parts::Part {
        name: "context-pin",
        default: false,
        description: "pinned files and notes in every turn",
    },
    parts::Part {
        name: "include",
        default: false,
        description: "@path expansion in agent context files",
    },
    parts::Part {
        name: "dirty-guard",
        default: false,
        description: "uncommitted-changes note at turn start",
    },
    parts::Part {
        name: "gh-issues",
        default: false,
        description: "React to #N mentions by appending GitHub issue titles",
    },
];

/// Parts with something to add to the prompt, in the order it is added.
const IN_PROMPT: [(&str, Handler); 3] = [
    ("context-pin", pin::handle_pin),
    ("include", include::handle_include),
    ("dirty-guard", dirty::handle_dirty),
];

/// (part, command, what it does)
const COMMANDS: [(&str, &str, &str); 7] = [
    (
        "cacheopt",
        "/cachestats",
        "prompt-cache hit rate and prefix churn",
    ),
    ("context-pin", "/pin", "pin a file or note into every turn"),
    ("context-pin", "/unpin", "drop a pin"),
    ("context-pin", "/pins", "list pins"),
    ("include", "/include", "expand @path includes in AGENTS.md"),
    ("dirty-guard", "/dirty", "toggle dirty work-tree warnings"),
    (
        "gh-issues",
        "/ghissues",
        "toggle GitHub issue lookup for #refs",
    ),
];

type Handler = fn(&Value) -> (Option<Value>, bool);

fn manifest(parts: &parts::Parts) -> Value {
    let mut commands: Vec<&str> = Vec::new();
    let mut descriptions = serde_json::Map::new();
    for (_, command, what) in COMMANDS.iter().filter(|(part, ..)| parts.on(part)) {
        commands.push(command);
        descriptions.insert((*command).into(), json!(what));
    }
    let mut hooks: Vec<&str> = Vec::new();
    if IN_PROMPT.iter().any(|(part, _)| parts.on(part)) {
        hooks.push("prompt/context");
    }
    if parts.on("gh-issues") {
        hooks.push("input/submit");
    }
    // Gray sends an event only to a plugin that lists it here.
    if parts.on("cacheopt") {
        hooks.push("turn_end");
    }
    let completion: &[&str] = if parts.on("cacheopt") {
        &["reset"]
    } else {
        &[]
    };
    json!({
        "name": "context",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": "2.0",
        "sidecar_args": ["sidecar"],
        "tools": [],
        "description": "pins, includes, issue titles and cache stats",
        "commands": commands,
        "command_descriptions": descriptions,
        "completion": completion,
        "hooks": hooks,
        "capabilities": [],
        "parts": parts.manifest(PARTS),
    })
}

/// Unwrap a part's reply to its `result` (or `{}`), for re-wrapping.
fn result_of(reply: Option<Value>) -> Value {
    reply
        .and_then(|r| r.get("result").cloned())
        .unwrap_or_else(|| json!({}))
}

/// Every part that is on may return `{text}`; join what they said.
fn prompt_context(req: &Value, parts: &parts::Parts) -> Value {
    let texts: Vec<String> = IN_PROMPT
        .iter()
        .filter(|(part, _)| parts.on(part))
        .filter_map(|(_, handler)| {
            let text = result_of(handler(req).0)["text"]
                .as_str()?
                .trim_end()
                .to_string();
            (!text.is_empty()).then_some(text)
        })
        .collect();
    if texts.is_empty() {
        json!({})
    } else {
        json!({ "text": texts.join("\n\n") })
    }
}

fn command(req: &Value, gh: &mut ghissues::GhIssues, parts: &parts::Parts) -> Value {
    let name = req["params"]["name"].as_str().unwrap_or("");
    let owner = COMMANDS
        .iter()
        .find(|(part, command, _)| *command == name && parts.on(part))
        .map(|(part, ..)| *part);
    let (reply, _) = match owner {
        Some("cacheopt") => cacheopt::handle_cacheopt(req),
        Some("context-pin") => pin::handle_pin(req),
        Some("include") => include::handle_include(req),
        Some("dirty-guard") => dirty::handle_dirty(req),
        Some("gh-issues") => ghissues::handle_ghissues(gh, req),
        _ => return json!({ "text": format!("unknown command {name}") }),
    };
    result_of(reply)
}

fn handle(req: &Value, gh: &mut ghissues::GhIssues, parts: &parts::Parts) -> (Option<Value>, bool) {
    let method = req["method"].as_str().unwrap_or("");
    let Some(id) = req.get("id").cloned() else {
        // event/notify turn_end feeds cacheopt's stats.
        if method == "event/notify" && parts.on("cacheopt") {
            let _ = cacheopt::handle_cacheopt(req);
        }
        return (None, method == "plugin/shutdown");
    };
    let result = match method {
        "plugin/manifest" => manifest(parts),
        "prompt/context" => prompt_context(req, parts),
        "input/submit" if parts.on("gh-issues") => result_of(ghissues::handle_ghissues(gh, req).0),
        "input/submit" => json!({}),
        "command/run" => command(req, gh, parts),
        "plugin/shutdown" => return (Some(json!({ "id": id, "result": {} })), true),
        _ => {
            let error = json!({ "code": -32601, "message": "method not found" });
            return (Some(json!({ "id": id, "error": error })), false);
        }
    };
    (Some(json!({ "id": id, "result": result })), false)
}

/// What the part declares to Gray, with the parts people have switched on.
pub fn manifest_now() -> Value {
    manifest(&parts::Parts::load("essentials", PARTS))
}

/// `gray-essentials context …`
pub fn run(args: Vec<String>) {
    let parts = parts::Parts::load("essentials", PARTS);
    match args.first().map(String::as_str) {
        Some("manifest") => {
            println!("{}", manifest(&parts));
            return;
        }
        Some("sidecar") => {}
        None if !std::io::stdin().is_terminal() => {}
        arg => {
            let mut usage = String::from(
                "gray-context runs inside a Gray session and has no command line of its own.\nIn the TUI it adds these commands:\n",
            );
            let m = manifest(&parts);
            for (cmd, desc) in m["command_descriptions"].as_object().into_iter().flatten() {
                usage.push_str(&format!("  {cmd:<12} {}\n", desc.as_str().unwrap_or("")));
            }
            match arg {
                Some("--help" | "-h" | "help") | None => print!("{usage}"),
                Some(other) => {
                    eprint!("unknown argument '{other}'\n{usage}");
                    std::process::exit(2);
                }
            }
            return;
        }
    }
    let mut gh = ghissues::GhIssues::new();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let (reply, exit) = handle(&req, &mut gh, &parts);
        if let Some(reply) = reply {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{reply}").and_then(|()| out.flush());
        }
        if exit {
            break;
        }
    }
}

#[cfg(test)]
mod test_env {
    pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 5] = [
        "cacheopt",
        "context-pin",
        "include",
        "dirty-guard",
        "gh-issues",
    ];

    fn call(on: &[&'static str], method: &str, params: Value) -> Value {
        handle(
            &json!({ "id": 1, "method": method, "params": params }),
            &mut ghissues::GhIssues::new(),
            &parts::Parts::with(on),
        )
        .0
        .unwrap()["result"]
            .clone()
    }

    #[test]
    fn it_no_longer_claims_what_gray_does_itself() {
        let m = call(&ALL, "plugin/manifest", Value::Null);
        assert_eq!(
            m["hooks"],
            json!(["prompt/context", "input/submit", "turn_end"])
        );
        assert_eq!(m["capabilities"], json!([]));
        let commands = m["commands"].as_array().unwrap();
        for gone in ["/compact", "/truncate", "/rules", "/header", "/resources"] {
            assert!(!commands.contains(&json!(gone)), "{gone}");
        }
        let parts: Vec<&str> = m["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(parts, ALL);
    }

    #[test]
    fn every_command_answers_and_goes_away_with_its_part() {
        let _lock = test_env::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (part, command, _) in COMMANDS {
            let params = json!({ "name": command, "argv": [], "session": {"id": "t", "cwd": "."} });
            let on = call(&[part], "command/run", params.clone());
            assert!(
                !on["text"]
                    .as_str()
                    .unwrap_or("")
                    .contains("unknown command"),
                "{command}"
            );
            let off = call(&[], "command/run", params);
            assert!(off["text"].as_str().unwrap().contains("unknown command"));
        }
    }
}
