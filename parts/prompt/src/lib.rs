//! gray-prompt — prompt files and snippets.
//!
//! `custom` adds `~/.gray/prompt/custom.md` and `<cwd>/.gray-prompt.md` to
//! every session. `snippets` saves text with `/snip` and drops it into a
//! message where it says `@name`.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

mod parts;

#[allow(dead_code)]
#[path = "mods/custom.rs"]
mod custom;
#[allow(dead_code)]
#[path = "mods/snippets.rs"]
mod snippets;

const PARTS: &[parts::Part] = &[
    parts::Part {
        name: "custom",
        default: false,
        description: "layered prompt files: ~/.gray/prompt/custom.md and <cwd>/.gray-prompt.md",
    },
    parts::Part {
        name: "snippets",
        default: false,
        description: "save text with /snip and drop it into a message with @name",
    },
];

fn manifest(parts: &parts::Parts) -> Value {
    let mut m = json!({
        "name": "prompt",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": "2.0",
        "tools": [],
        "description": "prompt files and snippets",
        "commands": [],
        "command_descriptions": {},
        "hooks": [],
        "capabilities": [],
        "parts": parts.manifest(PARTS),
    });
    for (name, part) in [
        ("custom", custom::manifest_custom()),
        ("snippets", snippets::manifest()),
    ] {
        if !parts.on(name) {
            continue;
        }
        for key in ["commands", "hooks"] {
            for v in part[key].as_array().into_iter().flatten() {
                if let Some(all) = m[key].as_array_mut()
                    && !all.contains(v)
                {
                    all.push(v.clone());
                }
            }
        }
        for (command, text) in part["command_descriptions"]
            .as_object()
            .into_iter()
            .flatten()
        {
            m["command_descriptions"][command] = text.clone();
        }
    }
    m
}

/// A module's `result`, or `{}` when it has nothing to say.
fn result_of(reply: (Option<Value>, bool)) -> Value {
    reply
        .0
        .and_then(|r| r.get("result").cloned())
        .unwrap_or_else(|| json!({}))
}

fn prompt_context(req: &Value, parts: &parts::Parts) -> Value {
    let mut texts: Vec<String> = Vec::new();
    for (name, handler) in [
        (
            "custom",
            custom::handle_custom as fn(&Value) -> (Option<Value>, bool),
        ),
        ("snippets", snippets::handle_snippets),
    ] {
        if parts.on(name)
            && let Some(text) = result_of(handler(req))["text"]
                .as_str()
                .filter(|t| !t.is_empty())
        {
            texts.push(text.to_string());
        }
    }
    if texts.is_empty() {
        json!({})
    } else {
        json!({ "text": texts.join("\n\n") })
    }
}

fn handle(req: &Value, parts: &parts::Parts) -> (Option<Value>, bool) {
    let method = req["method"].as_str().unwrap_or("");
    let Some(id) = req.get("id").cloned() else {
        return (None, method == "plugin/shutdown");
    };
    let result = match method {
        "plugin/manifest" => manifest(parts),
        "prompt/context" => prompt_context(req, parts),
        "input/submit" if parts.on("snippets") => result_of(snippets::handle_snippets(req)),
        "input/submit" => json!({}),
        "command/run" => match req["params"]["name"].as_str().unwrap_or("") {
            "/prompt" if parts.on("custom") => result_of(custom::handle_custom(req)),
            "/snip" if parts.on("snippets") => result_of(snippets::handle_snippets(req)),
            name => json!({ "text": format!("unknown command {name}") }),
        },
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

fn start(args: Vec<String>) -> std::io::Result<()> {
    let parts = parts::Parts::load("essentials", PARTS);
    match args.first().map(String::as_str) {
        Some("manifest") => {
            println!("{}", manifest(&parts));
            return Ok(());
        }
        // `gray snippets save …` reaches a merged plugin with the part's name
        // in front.
        Some("snippets" | "snip") if parts.on("snippets") => {
            match snippets::cli(&args[1..]) {
                Ok(text) => println!("{text}"),
                Err(text) => {
                    eprintln!("{text}");
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
        _ => {}
    }
    let mut stdout = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(req) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let (reply, exit) = handle(&req, &parts);
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
        if exit {
            break;
        }
    }
    Ok(())
}

/// `gray-essentials prompt …`
pub fn run(args: Vec<String>) {
    if let Err(e) = start(args) {
        eprintln!("gray prompt: {e:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(on: &[&'static str], method: &str, params: Value) -> Value {
        handle(
            &json!({ "id": 1, "method": method, "params": params }),
            &parts::Parts::with(on),
        )
        .0
        .unwrap()["result"]
            .clone()
    }

    #[test]
    fn snippets_are_offered_only_while_their_part_is_on() {
        let m = manifest(&parts::Parts::with(&["custom"]));
        assert_eq!(m["commands"], json!(["/prompt"]));
        assert_eq!(m["hooks"], json!(["prompt/context"]));
        let m = manifest(&parts::Parts::with(&["custom", "snippets"]));
        assert_eq!(m["commands"], json!(["/prompt", "/snip"]));
        assert_eq!(m["hooks"], json!(["prompt/context", "input/submit"]));
        assert!(PARTS.iter().any(|p| p.name == "snippets" && !p.default));
    }

    #[test]
    fn a_saved_snippet_expands_in_a_message_and_is_named_to_the_model() {
        let home = std::env::temp_dir().join(format!("gray-prompt-snip-{}", std::process::id()));
        let _env = parts::env_lock();
        let before = std::env::var_os("GRAY_HOME");
        unsafe { std::env::set_var("GRAY_HOME", &home) };
        let on = ["snippets"];
        let saved = call(
            &on,
            "command/run",
            json!({ "name": "/snip", "argv": ["save", "py", "use", "python3"] }),
        );
        let sent = call(&on, "input/submit", json!({ "text": "review @py please" }));
        let context = call(&on, "prompt/context", json!({}));
        let off = call(&[], "input/submit", json!({ "text": "review @py please" }));
        match before {
            Some(v) => unsafe { std::env::set_var("GRAY_HOME", v) },
            None => unsafe { std::env::remove_var("GRAY_HOME") },
        }
        let _ = std::fs::remove_dir_all(&home);
        assert!(saved["text"].as_str().unwrap().contains("saved @py"));
        assert_eq!(sent["text"], "review use python3 please");
        assert!(context["text"].as_str().unwrap().contains("@py"));
        assert_eq!(off, json!({}));
    }
}
