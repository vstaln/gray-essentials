use std::process::{Command, Stdio};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::{folded, host, host::Host, paths, prompt};

pub const TOOL: &str = "self_control";
pub const PART: &str = "self-control";

const HELP: &str = "run is one of:\n\
models                  the models you can switch to, with their effort levels\n\
model <id> [effort]     use another model in this chat\n\
effort <level>          think more or less in this chat\n\
compact                 replace the older part of this chat with a summary\n\
fresh                   keep only your note and drop the rest from what you read\n\
back                    undo your work since the user's last message and start it again; files come back only in a git folder\n\
plugins                 the installed plugins and the parts of essentials\n\
on <name>               switch a plugin on, or a part as essentials/<part>; the user is asked\n\
off <name>              switch it off; the user is asked\n\
\n\
Changes to the model, effort and context happen when your reply ends, so end it right after. Put what to do next in note: you carry on from it. Without a note you wait for the user. fresh and back need a note: for fresh everything you still need, for back what went wrong and what to do instead.\n\
on and off work from your next step.\n\
No tool for the job? Write a plugin: `gray plugin docs` says how, `gray plugin install <folder>` installs it, and this chat can use it from the next step. With the plugin-dev plugin, its tools make and check one for you.";

const KEPT: &[&str] = &["permissions", "secrets", "guard", PART];
const BACKS: usize = 3;
const BACKS_WITHIN: u64 = 60 * 60;

static WENT_BACK: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

pub fn tool_def() -> Value {
    json!({
        "name": TOOL,
        "description": "Change yourself in this chat: model, effort, a shorter context, a step back, plugins. Run `help` first.",
        "parameters": {
            "type": "object",
            "properties": {
                "run": {"type": "string"},
                "note": {"type": "string"}
            },
            "required": ["run"]
        }
    })
}

pub fn tool_call(host: &Host, params: &Value) -> Value {
    let run = params["args"]["run"].as_str().unwrap_or_default().trim();
    let note = params["args"]["note"].as_str().unwrap_or_default().trim();
    let words: Vec<&str> = run.split_whitespace().collect();
    let said = match words.as_slice() {
        [] | ["help"] => Ok(HELP.to_string()),
        ["models"] => models(),
        ["model", id] => switch(host, params, Some(id), None, note),
        ["model", id, effort] => switch(host, params, Some(id), Some(effort), note),
        ["effort", effort] => switch(host, params, None, Some(effort), note),
        ["compact"] => change(host, params, json!({"step": "compact"}), note),
        ["fresh"] if note.is_empty() => Err("fresh needs a note: it is all you keep".to_string()),
        ["fresh"] => change(host, params, json!({"step": "start_over"}), note),
        ["back"] => back(host, params, note),
        ["plugins"] => plugins(),
        ["on", name] => toggle(host, name, true),
        ["off", name] => toggle(host, name, false),
        _ => Err(format!("no such command: {run}\n\n{HELP}")),
    };
    match said {
        Ok(text) => json!({"content": text}),
        Err(text) => json!({"content": text, "is_error": true}),
    }
}

fn gray(args: &[&str]) -> Result<String, String> {
    let out = Command::new(paths::gray_bin())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run gray: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        return Ok(text);
    }
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if error.is_empty() { text } else { error })
}

fn known_models() -> Result<Vec<Value>, String> {
    let all: Value = serde_json::from_str(&gray(&["--dump-models", "cached"])?)
        .map_err(|e| format!("could not read the models: {e}"))?;
    Ok(all["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|provider| provider["id"] == all["active"])
        .and_then(|provider| provider["models"].as_array().cloned())
        .unwrap_or_default())
}

fn efforts(model: &Value) -> Vec<&str> {
    let all = model["efforts"].as_array().into_iter().flatten();
    all.filter_map(Value::as_str).collect()
}

fn models() -> Result<String, String> {
    let rows: Vec<String> = known_models()?
        .iter()
        .filter_map(|model| Some((model["id"].as_str()?, efforts(model))))
        .map(|(id, efforts)| match efforts.is_empty() {
            true => id.to_string(),
            false => format!("{id}  ({})", efforts.join(", ")),
        })
        .collect();
    match rows.is_empty() {
        true => Err("Gray has no list of models for this provider yet".to_string()),
        false => Ok(rows.join("\n")),
    }
}

fn switch(
    host: &Host,
    params: &Value,
    model: Option<&str>,
    effort: Option<&str>,
    note: &str,
) -> Result<String, String> {
    if let Some(id) = model {
        let known = known_models()?;
        let found = known.iter().find(|m| m["id"] == id);
        if found.is_none() && !known.is_empty() {
            return Err(format!("no model {id} here; run models to see them"));
        }
        if let (Some(found), Some(effort)) = (found, effort)
            && !efforts(found).contains(&effort)
        {
            return Err(format!("{id} takes effort {}", efforts(found).join(", ")));
        }
    }
    change(
        host,
        params,
        json!({"model": model, "effort": effort}),
        note,
    )
}

fn back(host: &Host, params: &Value, note: &str) -> Result<String, String> {
    if note.is_empty() {
        return Err("back needs a note: what went wrong and what to do instead".to_string());
    }
    let (session, now) = (prompt::session_id(params), paths::now());
    let mut went = WENT_BACK.lock().unwrap_or_else(|e| e.into_inner());
    went.retain(|(_, at)| now < at + BACKS_WITHIN);
    if went.iter().filter(|(of, _)| *of == session).count() >= BACKS {
        return Err("You went back several times already. Ask the user how to go on.".to_string());
    }
    let said = change(host, params, json!({"step": "back"}), note)?;
    went.push((session, now));
    Ok(said)
}

fn change(host: &Host, params: &Value, mut wanted: Value, note: &str) -> Result<String, String> {
    wanted["session"] = json!(prompt::session_id(params));
    wanted["then"] = json!(note);
    host.call("host/control", wanted, host::HOST_TTL)
        .map_err(|e| match e.contains("unknown host method") {
            true => "this needs a newer Gray".to_string(),
            false => e,
        })?;
    Ok("This happens when your reply ends. End it now.".to_string())
}

fn plugins() -> Result<String, String> {
    let all = gray(&["plugin", "list"])?;
    let parts = gray(&["plugin", "parts", "essentials"]).unwrap_or_default();
    Ok(format!("{all}\n\n{parts}"))
}

fn manifest_of(name: &str) -> Option<Value> {
    let path = paths::gray_home().join("plugins");
    let text = std::fs::read_to_string(path.join(format!("{name}-manifest.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

fn checks_you(manifest: &Value) -> bool {
    let lists = |key: &str| manifest[key].as_array().cloned().unwrap_or_default();
    lists("hooks").contains(&json!("tool/before")) || !lists("required_hooks").is_empty()
}

fn stays(name: &str) -> bool {
    match name.split_once('/') {
        Some(("essentials", part)) => {
            KEPT.contains(&part)
                || folded::ALL
                    .iter()
                    .filter(|f| f.name == part || f.words.contains(&part))
                    .any(|f| checks_you(&(f.manifest)()))
        }
        Some(_) => true,
        None => name == "essentials" || manifest_of(name).is_none_or(|m| checks_you(&m)),
    }
}

fn toggle(host: &Host, name: &str, on: bool) -> Result<String, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_/".contains(c);
    if name.starts_with('-') || !name.chars().all(plain) {
        return Err(format!("no plugin called {name}"));
    }
    if !on && stays(name) {
        return Err(format!(
            "{name} can check what you do, so only the user can switch it off"
        ));
    }
    let rights = manifest_of(name)
        .and_then(|m| m["capabilities"].as_array().cloned())
        .unwrap_or_default();
    let rights: Vec<&str> = rights.iter().filter_map(Value::as_str).collect();
    let word = if on { "on" } else { "off" };
    let detail = match rights.is_empty() || !on {
        true => "This holds for all your chats.".to_string(),
        false => format!(
            "This holds for all your chats. It may use: {}.",
            rights.join(", ")
        ),
    };
    let yes = format!("Switch {word}");
    let answer = host.ask(json!([{
        "id": "switch",
        "header": "Plugin",
        "question": format!("The agent wants to switch {name} {word}. Allow it?"),
        "detail": detail,
        "no_other": true,
        "options": [
            {"label": yes, "description": "You can switch it back at any time."},
            {"label": "No", "description": "Leave it as it is."}
        ],
    }]))?;
    if host::answer_labels(&answer, "switch").is_none_or(|picked| picked != [yes]) {
        return Err("The user said no. Don't try another way.".to_string());
    }
    gray(&["plugin", if on { "enable" } else { "disable" }, name])
}
