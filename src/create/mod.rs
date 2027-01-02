use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::paths;

mod check;

pub const PART: &str = "create";
pub const TOOL: &str = "create";
pub const COMMAND: &str = "/create";

const MAIN: &str = include_str!("main.py");
const RUN: &str = r#"#!/bin/sh
exec python3 "$(dirname -- "$0")/main.py" "$@"
"#;

const GUIDE: &str = "Gray can be changed while it runs. Colors, layout, shortcuts, prompt and your own /commands are plain files: `gray --dump-customization` lists them, and a file is enough when one fits. Write a plugin for a new tool, a hook, a page, or a /command that runs code.\n\
1. Pick a short name and say in one line what the plugin will do. If the user didn't ask for a plugin, ask them first: it is installed for all their chats.\n\
2. `kit create --run \"new <name>\" --about \"<what it does>\"` makes a folder with a small plugin that already works.\n\
3. Write it in main.py with Python's own library only, or replace plugin.sh to use another language. Only replies go to stdout. `gray plugin docs` explains hooks, pages, settings and what a plugin can ask of Gray.\n\
4. `kit create --run \"check <name>\"` until it passes.\n\
5. `gray plugin install <folder>/plugin.sh`. It works from your next step, and so does every later edit; a plugin that hooks into tool calls waits for the user's /reload.\n\
6. Try every tool with real input through `kit`, and every /command with `gray cmd run <name> <words>`. Fix it until the results are right.\n\
7. Tell the user what it does and how to use it. If it asks for capabilities, name them: only the user turns them on, with `gray plugin capabilities <name> --all`. `gray plugin remove <name>` takes the plugin out and keeps the folder.\n\
To change a plugin that someone else made, copy its source first and give the copy its own name.";

pub fn tool_def() -> Value {
    json!({
        "name": TOOL,
        "description": "Change Gray itself: add a tool, /command, hook or page, or change its look or prompt. Run `guide` first.",
        "parameters": {
            "type": "object",
            "properties": {
                "run": {"type": "string", "description": "guide, new <name> or check <name>"},
                "about": {"type": "string", "description": "for new: one line on what the plugin does"}
            },
            "required": ["run"]
        }
    })
}

pub fn tool_call(params: &Value) -> Value {
    let run = params["args"]["run"].as_str().unwrap_or_default();
    let about = params["args"]["about"].as_str().unwrap_or_default();
    let words: Vec<&str> = run.split_whitespace().collect();
    let said = match words.as_slice() {
        [] | ["guide" | "help"] => Ok(GUIDE.to_string()),
        ["new", name] => new(name, about.trim()),
        ["check", name] => folder(name).and_then(|dir| check::run(name, &dir)),
        _ => Err(format!("no such command: {run}\n\n{GUIDE}")),
    };
    match said {
        Ok(text) => json!({"content": text}),
        Err(text) => json!({"content": text, "is_error": true}),
    }
}

pub fn command(params: &Value, argv: &[String]) -> Value {
    let raw = params["raw"].as_str().unwrap_or_default().trim();
    let wanted = match raw {
        "" => argv.join(" "),
        raw => raw.to_string(),
    };
    if wanted.is_empty() {
        return json!({"text": "usage: /create <what Gray should be able to do>"});
    }
    json!({"prompt": format!("Make this for Gray: {wanted}\n\n{GUIDE}")})
}

fn folder(name: &str) -> Result<PathBuf, String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if name.len() > 64
        || !name.starts_with(|c: char| c.is_ascii_lowercase())
        || name.ends_with('-')
        || !name.chars().all(plain)
    {
        return Err(format!(
            "{name} can't be a plugin's name: use lowercase letters, digits and -"
        ));
    }
    let all = paths::gray_home().join("plugins-dev");
    Ok(all.join(format!("gray-{name}")))
}

fn new(name: &str, about: &str) -> Result<String, String> {
    let dir = folder(name)?;
    if dir.exists() {
        return Err(format!("{} is already there", dir.display()));
    }
    let lock = std::fs::read_to_string(paths::gray_home().join("plugins/lock.json"));
    let lock: Value = serde_json::from_str(&lock.unwrap_or_default()).unwrap_or_default();
    let taken = &lock["plugins"][name];
    if taken.is_object() && taken["removed"] != true {
        return Err(format!(
            "a plugin called {name} is installed; pick another name"
        ));
    }
    let about = match about {
        "" => name,
        about => about,
    };
    let about = json!(about).to_string();
    let main = MAIN
        .replace("{{NAME}}", name)
        .replace("{{TOOL}}", &name.replace('-', "_"))
        .replace("{{ABOUT}}", &about[1..about.len() - 1]);
    write(&dir, &main).map_err(|e| format!("could not write {}: {e}", dir.display()))?;
    let python = match paths::which("python3") {
        Some(_) => "",
        None => {
            "\npython3 isn't on this computer, so write it in a language that is, and start that from plugin.sh."
        }
    };
    Ok(format!(
        "{0}/main.py has the tool {1} and the command /{name}, which only repeat what they are given.\n{0}/plugin.sh starts it.{python}",
        dir.display(),
        name.replace('-', "_"),
    ))
}

fn write(dir: &Path, main: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("main.py"), main)?;
    let start = dir.join("plugin.sh");
    std::fs::write(&start, RUN)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&start, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}
