mod auto_continue;
mod bots;
mod btw;
mod cd;
mod chats;
mod copy;
mod create;
mod detect;
mod diff;
mod export;
mod folded;
mod fork;
mod git;
mod guard;
mod handoff;
mod host;
mod hotkeys;
mod hub;
mod intro;
mod keep_awake;
mod links;
mod mention;
mod notify;
mod panel;
mod paths;
#[allow(dead_code)]
mod permissions;
mod prompt;
mod recap;
mod scaffold;
mod secrets;
mod self_control;
mod self_memory;
mod sessions;
mod settings;
mod setup;
mod skills;
mod sources;
mod state;
mod stats;
mod status_command;
mod suggest;
mod templates;
#[allow(dead_code)]
mod themes;
mod thinking;
mod title;
mod update;
mod usage;
mod usage_warn;
mod vim;
mod worktree;

use std::io::{BufRead, IsTerminal};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use folded::Folds;
use host::Host;
use hub::Hub;
use vim::{Press, State as VimState};

mod parts;

pub const PLUGIN_NAME: &str = "essentials";
pub const PROTOCOL: &str = "1.2";
pub const DYNAMIC_PROTOCOL: &str = "1.3";
pub const COMMAND: &str = "/essentials";

pub const WELCOME: &str = "Welcome to Gray by alignment\nGray is a minimal agent that runs tools, edits code, and works with any model provider.";

const USAGE: &str = "/essentials               sessions, features, detected tools, updates (alias: /qol)\n\
/essentials setup [tool]  import rules, skills, MCP servers and a subscription plugin\n\
/essentials undo [n]      revert the last n imports (default 1)\n\
/essentials dismiss <t>   never mention a detected tool again\n\
/essentials scanned       what the detector looked at and found\n\
/essentials update        update provider CLIs, plugins and Gray in one go\n\
/essentials first-run     the first-run welcome\n\
/essentials sessions dismiss  clear the interrupted-session hint\n\
\n\
/theme [name]         pick or set a color theme (alias: /palettes)\n\
/permissions [mode]   view or change tool approval mode\n\
/secrets              list secret names, lifetimes and last use (never values)\n\
/skills [name|verb]   list, run, search, install and toggle agent skills\n\
/cd [path]            reopen this chat in another folder\n\
/scaffold [dialect]   show or pin the active per-model tool dialect";

const AMBITION: &str = "Be ambitious about the outcome, conservative about complexity.";
const CUSTOMIZE: &str = "The user can change how Gray itself looks and behaves: its colors, layout, which parts of the window are shown, shortcuts, prompt and plugins. When they ask for that, run `gray --dump-customization` and edit the files it names.";
const CHECK_WORK: &str = "Before you finish, check the result against every requirement stated, and make scripted edits fail when they match nothing.";

const PARTS: &[parts::Part] = &[
    parts::Part {
        name: "quality-of-life",
        default: true,
        description: "the /essentials panel and first-run welcome",
    },
    parts::Part {
        name: "vim",
        default: true,
        description: "vim keybindings in the input box",
    },
    parts::Part {
        name: "themes",
        default: true,
        description: "color themes and palettes",
    },
    parts::Part {
        name: "permissions",
        default: true,
        description: "tool approval modes and the approval prompt",
    },
    parts::Part {
        name: "guard",
        default: true,
        description: "warn about dangerous code patterns in files being written",
    },
    parts::Part {
        name: "secrets",
        default: true,
        description: "secret storage, masking and the secret_request tool",
    },
    parts::Part {
        name: "skills",
        default: true,
        description: "skill discovery, listing and the skill tools",
    },
    parts::Part {
        name: "auto-continue",
        default: true,
        description: "continue a turn after a usage-limit reset",
    },
    parts::Part {
        name: "btw",
        default: true,
        description: "side questions in a non-blocking card above the composer",
    },
    parts::Part {
        name: "cd",
        default: true,
        description: "move this chat to another folder",
    },
    parts::Part {
        name: "diff",
        default: true,
        description: "show uncommitted changes, new files included",
    },
    parts::Part {
        name: "fork",
        default: true,
        description: "branch this chat and keep the original",
    },
    parts::Part {
        name: "worktree",
        default: true,
        description: "copy this chat into a new git worktree",
    },
    parts::Part {
        name: "chats",
        default: true,
        description: "list open chats by whether they need you",
    },
    parts::Part {
        name: "ambition",
        default: true,
        description: "ask the model to aim high and keep things simple",
    },
    parts::Part {
        name: "customize",
        default: true,
        description: "tell the model where to read how Gray can be changed",
    },
    parts::Part {
        name: self_control::PART,
        default: true,
        description: "let the agent change its model, effort, context and plugins",
    },
    parts::Part {
        name: create::PART,
        default: true,
        description: "make plugins for Gray in the chat, with /create or when the agent needs one",
    },
    parts::Part {
        name: "check-work",
        default: true,
        description: "ask the model to check its work before it finishes",
    },
    parts::Part {
        name: "command-titles",
        default: true,
        description: "title simple shell commands Viewed, Read, Listed or Searched",
    },
    parts::Part {
        name: "continue",
        default: true,
        description: "carry on from a short note instead of the whole chat with /continue",
    },
    parts::Part {
        name: "copy",
        default: true,
        description: "copy the last reply to the clipboard",
    },
    parts::Part {
        name: "detect",
        default: true,
        description: "notice other agent CLIs worth importing from",
    },
    parts::Part {
        name: "export",
        default: true,
        description: "export the session as markdown or text",
    },
    parts::Part {
        name: "hotkeys",
        default: true,
        description: "show keybindings and their overrides",
    },
    parts::Part {
        name: "intro",
        default: true,
        description: "toggle the logo intro",
    },
    parts::Part {
        name: "thinking",
        default: true,
        description: "hide or show reasoning text in the transcript",
    },
    parts::Part {
        name: "keep-awake",
        default: true,
        description: "stop the computer going to sleep during a turn",
    },
    parts::Part {
        name: "links",
        default: true,
        description: "link #123 in replies to the repo's issues",
    },
    parts::Part {
        name: "mention",
        default: true,
        description: "pick files and folders with @ in the input box",
    },
    parts::Part {
        name: "notify",
        default: true,
        description: "desktop notification when a turn finishes while away",
    },
    parts::Part {
        name: "recap",
        default: true,
        description: "recap what you were doing when you come back",
    },
    parts::Part {
        name: "scaffold",
        default: false,
        description: "opt-in per-model direct file and edit tools",
    },
    parts::Part {
        name: "self-memory",
        default: false,
        description: "let the model clear old command output from its own context",
    },
    parts::Part {
        name: "sessions",
        default: true,
        description: "interrupted-session hint and idle-session pruning",
    },
    parts::Part {
        name: "setup",
        default: true,
        description: "import rules, skills and MCP servers from other tools",
    },
    parts::Part {
        name: "status-command",
        default: true,
        description: "run a shell command for the status line",
    },
    parts::Part {
        name: "suggest",
        default: true,
        description: "suggest the next prompt as ghost text",
    },
    parts::Part {
        name: "templates",
        default: true,
        description: "prompt templates from .gray/prompts as slash commands",
    },
    parts::Part {
        name: "title",
        default: true,
        description: "name sessions automatically",
    },
    parts::Part {
        name: "update",
        default: true,
        description: "update provider CLIs, plugins and Gray in one go",
    },
    parts::Part {
        name: "usage",
        default: true,
        description: "token usage and cost figures",
    },
    parts::Part {
        name: "observe",
        default: false,
        description: "keep a log of every turn and tool call, read with /observe",
    },
    parts::Part {
        name: "stamp",
        default: false,
        description: "time turns and tools, read with /stamps",
    },
    parts::Part {
        name: "usage-warn",
        default: true,
        description: "warn at 75, 90 and 95 percent of a usage limit",
    },
];

const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "observe",
        "/observe",
        "show today's log of turns and tool calls",
    ),
    ("stamp", "/stamps", "show how long turns and tools took"),
    (
        "quality-of-life",
        "/essentials",
        "sessions, features, detected tools, and updates",
    ),
    ("quality-of-life", "/qol", "alias for /essentials"),
    (
        "setup",
        "/setup",
        "import rules, skills and MCP servers from other tools",
    ),
    ("usage", "/cost", "show token usage and cost estimates"),
    (
        "btw",
        "/btw",
        "ask a side question without interrupting the main turn",
    ),
    (
        "copy",
        "/copy",
        "copy the last reply, or the nth latest, to the clipboard",
    ),
    (
        "chats",
        "/chats",
        "list open chats by whether they need you",
    ),
    (
        "continue",
        "/continue",
        "carry on from a short note instead of the whole chat",
    ),
    (
        "export",
        "/export",
        "export the session as markdown or text (clipboard or file)",
    ),
    ("hotkeys", "/hotkeys", "show keybindings and your overrides"),
    ("intro", "/intro", "toggle the logo intro"),
    (
        "thinking",
        "/thinking",
        "hide or show reasoning text in the transcript",
    ),
    ("cd", "/cd", "move this chat to another folder"),
    (
        "diff",
        "/diff",
        "show uncommitted changes, new files included",
    ),
    (
        create::PART,
        create::COMMAND,
        "make a new tool, command or page for Gray from a description",
    ),
    ("fork", "/fork", "branch this chat and keep the original"),
    (
        "worktree",
        "/worktree",
        "copy this chat into a new git worktree",
    ),
    ("themes", "/theme", "pick or apply a color theme"),
    ("themes", "/palettes", "list or install color palettes"),
    (
        "permissions",
        "/permissions",
        "view or set tool approval mode",
    ),
    (
        "permissions",
        "/confirm",
        "list or toggle dangerous-command prompts",
    ),
    ("permissions", "/gate", "deny tools by name, permanently"),
    (
        "secrets",
        "/secrets",
        "list secret names, lifetimes and last use (never values)",
    ),
    (
        "skills",
        "/skills",
        "list, search, install and toggle skills",
    ),
    (
        "scaffold",
        "/scaffold",
        "show or pin the active per-model tool dialect",
    ),
];

const SETTING_PARTS: &[(&str, &str)] = &[
    ("away_recap", "recap"),
    ("prompt_suggestions", "suggest"),
    ("auto_titles", "title"),
    ("issue_links", "links"),
    ("session_cleanup", "sessions"),
    ("auto_continue", "auto-continue"),
    ("usage_warnings", "usage-warn"),
    ("notify_on_finish", "notify"),
    ("keep_awake", "keep-awake"),
    ("break_reminder", "notify"),
    ("vim_mode", "vim"),
    ("permissions_mode", "permissions"),
];

const TURN_LOCAL: &[(&str, &str, &[&str])] = &[
    ("usage", "/cost", &["*"]),
    ("btw", "/btw", &["*"]),
    ("copy", "/copy", &["*"]),
    ("chats", "/chats", &["*"]),
    ("export", "/export", &["*"]),
    ("hotkeys", "/hotkeys", &["*"]),
    ("intro", "/intro", &["*"]),
    ("thinking", "/thinking", &["*"]),
    ("quality-of-life", "/essentials", &["scanned"]),
    ("quality-of-life", "/qol", &["scanned"]),
    ("permissions", "/permissions", &["*"]),
    ("diff", "/diff", &["*"]),
    ("secrets", "/secrets", &["*"]),
    ("scaffold", "/scaffold", &["*"]),
];

const COMMAND_COMPLETIONS: &[(&str, &str, &[&str])] = &[
    ("btw", "/btw", &["clear", "log", "promote"]),
    ("copy", "/copy", &["btw"]),
    ("export", "/export", &["clip", "md", "txt", "help"]),
    ("setup", "/setup", &["undo", "dismiss", "scanned"]),
    ("worktree", "/worktree", &["list", "rm", "help"]),
    (
        "secrets",
        "/secrets",
        &["set", "rm", "list", "host", "exec", "elevate-setup"],
    ),
    (
        "permissions",
        "/permissions",
        &["auto", "full", "bypass", "read-only"],
    ),
    (
        "scaffold",
        "/scaffold",
        &["status", "auto", "edit", "patch", "bare"],
    ),
];

fn setting_rows(parts: &parts::Parts) -> Value {
    let rows = settings::manifest_rows();
    Value::Array(
        rows.as_array()
            .into_iter()
            .flatten()
            .filter(|row| {
                let key = row.get("key").and_then(Value::as_str).unwrap_or("");
                SETTING_PARTS
                    .iter()
                    .find(|(k, _)| *k == key)
                    .is_none_or(|(_, part)| parts.on(part))
            })
            .cloned()
            .collect(),
    )
}

fn tool_defs(parts: &parts::Parts) -> Vec<Value> {
    let mut tools: Vec<Value> = Vec::new();
    if parts.on("secrets") {
        tools.push(secrets::tool_def());
    }
    if parts.on("skills") {
        tools.extend(skills::tool_defs());
    }
    if parts.on(self_control::PART) {
        tools.push(self_control::tool_def());
    }
    if parts.on(create::PART) {
        tools.push(create::tool_def());
    }
    if parts.on("self-memory") {
        tools.push(self_memory::tool_def());
    }
    tools
}

fn manifest(parts: &parts::Parts) -> Value {
    let prompts = if parts.on("templates") {
        templates::list()
    } else {
        Vec::new()
    };
    let mut commands: Vec<String> = Vec::new();
    let mut descriptions = serde_json::Map::new();
    for (part, name, description) in COMMANDS {
        if parts.on(part) {
            commands.push((*name).to_string());
            descriptions.insert((*name).to_string(), json!(description));
        }
    }
    let mut turn_local = serde_json::Map::new();
    for (part, name, scopes) in TURN_LOCAL {
        if parts.on(part) {
            turn_local.insert((*name).to_string(), json!(scopes));
        }
    }
    let mut command_completions = serde_json::Map::new();
    for (part, name, words) in COMMAND_COMPLETIONS {
        if parts.on(part) {
            command_completions.insert((*name).to_string(), json!(words));
        }
    }
    if parts.on("skills") {
        command_completions.insert(
            "/skills".to_string(),
            Value::Array(skills::verb_completions()),
        );
    }
    for name in commands
        .iter()
        .filter(|c| !matches!(c.as_ref(), "/essentials" | "/qol"))
    {
        command_completions
            .entry(name.to_string())
            .or_insert_with(|| json!([]));
    }
    let mut completion: Vec<String> = Vec::new();
    if parts.on("quality-of-life") {
        completion.extend(
            [
                "setup",
                "undo",
                "dismiss",
                "scanned",
                "update",
                "first-run",
                "cd",
                "sessions",
            ]
            .iter()
            .map(|s| (*s).to_string()),
        );
    }
    for template in &prompts {
        let name = format!("/{}", template.name);
        descriptions.insert(name.clone(), json!(template.description));
        commands.push(name);
        completion.push(template.name.clone());
    }
    let tools = tool_defs(parts);
    let mut hooks: Vec<&str> = Vec::new();
    if parts.on("sessions")
        || parts.on("detect")
        || parts.on("update")
        || parts.on("links")
        || parts.on("templates")
        || parts.on("status-command")
    {
        hooks.push("session_start");
    }
    if parts.on("status-command")
        || parts.on("usage")
        || parts.on("sessions")
        || parts.on("auto-continue")
        || parts.on("notify")
        || parts.on("title")
        || parts.on("suggest")
        || parts.on("usage-warn")
        || parts.on("chats")
        || parts.on("keep-awake")
        || parts.on("observe")
        || parts.on("stamp")
    {
        hooks.push("turn_end");
    }
    // Gray sends an event only to a plugin that lists it here.
    if parts.on("observe") || parts.on("stamp") {
        hooks.extend(["pre_tool", "post_tool"]);
    }
    if parts.on("chats") || parts.on("keep-awake") {
        hooks.push("agent/before_start");
    }
    if parts.on("sessions") || parts.on("recap") {
        hooks.push("user_return");
    }
    if parts.on("vim") {
        hooks.push("input/key");
    }
    if parts.on("mention") {
        hooks.push("input/mention");
    }
    if parts.on("secrets") || parts.on("permissions") || parts.on("guard") {
        hooks.push("tool/before");
    }
    if parts.on("secrets") || parts.on("guard") || parts.on("self-memory") {
        hooks.push("tool/after");
    }
    if parts.on("self-memory") {
        hooks.push("context/trim");
    }
    if [
        "skills",
        "secrets",
        "ambition",
        "customize",
        "check-work",
        "stamp",
    ]
    .iter()
    .any(|part| parts.on(part))
    {
        hooks.push("prompt/context");
    }
    let mut capabilities: Vec<&str> = Vec::new();
    if parts.on("auto-continue")
        || parts.on("diff")
        || parts.on("recap")
        || parts.on("setup")
        || parts.on("update")
        || parts.on("usage-warn")
    {
        capabilities.push("host.say");
    }
    if parts.on("links") {
        capabilities.push("host.links");
    }
    if parts.on("setup")
        || parts.on("update")
        || parts.on("sessions")
        || parts.on("skills")
        || parts.on("btw")
    {
        capabilities.push("host.turn");
    }
    if parts.on("sessions") || parts.on("update") {
        capabilities.push("host.sessions");
    }
    if parts.on("recap")
        || parts.on("suggest")
        || parts.on("title")
        || parts.on("usage-warn")
        || parts.on("notify")
    {
        capabilities.push("session.read");
    }
    if parts.on("title") {
        capabilities.push("session.write");
    }
    if parts.on(self_control::PART) {
        capabilities.push("session.control");
    }
    if parts.on("suggest") {
        capabilities.push("composer.ghost");
    }
    if parts.on("setup") {
        capabilities.push("plugins.manage");
    }
    if parts.on("permissions")
        || parts.on("secrets")
        || parts.on("export")
        || parts.on("setup")
        || parts.on("update")
        || parts.on(self_control::PART)
    {
        capabilities.push("host.ask");
    }
    if parts.on("update") || parts.on("themes") {
        capabilities.push("host.restart");
    }
    let required_hooks: Vec<&str> = if parts.on("secrets") || parts.on("guard") {
        vec!["tool/after"]
    } else {
        Vec::new()
    };
    json!({
        "name": PLUGIN_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": if parts.on("scaffold") { DYNAMIC_PROTOCOL } else { PROTOCOL },
        "description": "Gray essentials: UX bundle, vim mode, themes, permissions, secrets, skills, setup, and updates",
        "tools": tools,
        "commands": commands,
        "command_descriptions": descriptions,
        "turn_local": turn_local,
        "hooks": hooks,
        "required_hooks": required_hooks,
        "first_run": parts.on("quality-of-life") || parts.on("setup"),
        "capabilities": capabilities,
        "settings": setting_rows(parts),
        "completion": completion,
        "command_completions": command_completions,
        "parts": parts.manifest(PARTS),
        "command_labels": if parts.on("command-titles") { command_labels() } else { json!([]) },
    })
}

fn command_labels() -> Value {
    let media = [
        "png", "jpg", "jpeg", "gif", "webp", "bmp", "pdf", "mp4", "mov", "webm", "mp3", "wav",
    ]
    .map(|ext| format!("cat *.{ext}"));
    json!([
        {"label": "Viewed", "commands": media},
        {"label": "Read", "commands": ["cat *", "bat *", "head -n *", "head *", "tail -n *", "tail *", "sed -n *"]},
        {"label": "Listed", "commands": ["ls *", "tree *", "eza *"]},
        {"label": "Searched", "commands": ["rg *", "grep *", "ag *"]},
    ])
}

fn declared(parts: &parts::Parts, folds: &Folds) -> Value {
    let mut all = manifest(parts);
    folds.declare(&mut all);
    all
}

fn argv_of(params: &Value) -> Vec<String> {
    let argv: Vec<String> = params
        .get("argv")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if !argv.is_empty() {
        return argv;
    }
    params
        .get("args")
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

fn input_key(vim_state: &Mutex<VimState>, params: &Value, parts: &parts::Parts) -> Value {
    if !parts.on("vim") {
        return json!({"handled": false});
    }
    if !settings::on("vim_mode") {
        return json!({"handled": false});
    }
    let key = params.get("key").cloned().unwrap_or(Value::Null);
    let code = key.get("code").and_then(Value::as_str).unwrap_or("");
    let press = Press {
        code: code.to_string(),
        ctrl: key.get("ctrl").and_then(Value::as_bool).unwrap_or(false),
        alt: key.get("alt").and_then(Value::as_bool).unwrap_or(false),
    };
    let text = params.get("text").and_then(Value::as_str).unwrap_or("");
    let cursor = params.get("cursor").and_then(Value::as_u64).unwrap_or(0) as usize;
    let completing = params
        .get("completing")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut state = vim_state.lock().unwrap_or_else(|e| e.into_inner());
    let reply = state.handle(&press, text, cursor, completing);
    if !reply.handled {
        state.clear_pending();
    }
    reply.to_json()
}

fn session_cwd(params: &Value) -> std::path::PathBuf {
    params["session"]["cwd"]
        .as_str()
        .filter(|c| !c.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

fn command_run(
    host: &Arc<Host>,
    gate: &permissions::ApprovalGate,
    params: &Value,
    parts: &parts::Parts,
) -> Value {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(COMMAND);
    let argv = argv_of(params);
    if let Some(owner) = COMMANDS
        .iter()
        .find(|(_, cmd, _)| *cmd == name)
        .map(|(part, _, _)| *part)
        && !parts.on(owner)
    {
        return json!({"text": format!("unknown command {name}")});
    }
    if (name == "/theme" || name == "/palettes") && parts.on("themes") {
        return themes::command(host, name, &argv);
    }
    if permissions::COMMANDS.contains(&name) && parts.on("permissions") {
        return permissions::command(name, gate, &argv);
    }
    if name == "/diff" && parts.on("diff") {
        return diff::command(&session_cwd(params), &argv);
    }
    if name == create::COMMAND && parts.on(create::PART) {
        return create::command(params, &argv);
    }
    if name == "/fork" && parts.on("fork") {
        return fork::command(params);
    }
    if name == "/worktree" && parts.on("worktree") {
        return worktree::command(params, &session_cwd(params), &argv);
    }
    if name == "/secrets" && parts.on("secrets") {
        return secrets::command(host, &argv);
    }
    if name == skills::COMMAND && parts.on("skills") {
        return skills::command(params);
    }
    if name == "/setup" && parts.on("setup") {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        return match words.as_slice() {
            ["undo"] => setup::undo(1),
            ["undo", n] => match n.parse::<usize>() {
                Ok(n) if n > 0 => setup::undo(n),
                _ => json!({"text": "usage: /setup undo [n]"}),
            },
            ["dismiss", tool] => setup::dismiss(tool),
            ["dismiss"] => json!({"text": "usage: /setup dismiss <tool>"}),
            ["scanned"] => detect::scanned_report(),
            _ => setup::command(host, words.first().copied()),
        };
    }
    if name == "/cd" && parts.on("cd") {
        return cd::command(host, params, &session_cwd(params), &argv);
    }
    let session = params["session"]["id"].as_str().unwrap_or("").to_string();
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    match name {
        "/observe" | "/stamps" => return stats::command(name, params),
        "/cost" if parts.on("usage") => return usage::usage_command(&argv),
        "/copy" if parts.on("copy") => return copy::copy_command_with(&session, &argv),
        "/chats" if parts.on("chats") => return chats::command(&session, &words),
        "/btw" if parts.on("btw") => {
            let raw = params.get("raw").and_then(Value::as_str).unwrap_or("");
            return btw::command(host, params, &argv, raw);
        }
        "/continue" if parts.on("continue") => return handoff::command(params),
        "/export" if parts.on("export") => {
            return export::export_command(Some(host), &session, &argv);
        }
        "/hotkeys" if parts.on("hotkeys") => return hotkeys::hotkeys_command(&argv),
        "/intro" if parts.on("intro") => return intro::intro_command(&argv),
        "/thinking" if parts.on("thinking") => return thinking::thinking_command(&argv),
        "/scaffold" if parts.on("scaffold") => return scaffold::command(host, params, &argv),
        _ => {}
    }
    let rest = params.get("raw").and_then(Value::as_str).unwrap_or("");
    if parts.on("templates")
        && let Some(outcome) = templates::run(&templates::list(), name, rest)
    {
        return outcome;
    }
    if name == "/update" && parts.on("update") {
        return match words.first() {
            Some(&"everything") => update::run(host, &session),
            _ => json!({"text": "usage: /update everything"}),
        };
    }
    if !parts.on("quality-of-life") {
        return json!({"text": format!("unknown command {name}")});
    }
    match words.as_slice() {
        [] => panel::open(host, params),
        ["--pick", .., pick] => panel::pick(host, params, &session, pick),
        ["help"] => json!({"text": USAGE}),
        ["setup", rest @ ..] if parts.on("setup") => setup::command(host, rest.first().copied()),
        ["cd", ..] if parts.on("cd") => cd::command(host, params, &session_cwd(params), &argv[1..]),
        ["undo"] if parts.on("setup") => setup::undo(1),
        ["undo", n] if parts.on("setup") => match n.parse::<usize>() {
            Ok(n) if n > 0 => setup::undo(n),
            _ => json!({"text": "usage: /essentials undo [n]"}),
        },
        ["dismiss", tool] if parts.on("setup") => setup::dismiss(tool),
        ["dismiss"] if parts.on("setup") => json!({"text": "usage: /essentials dismiss <tool>"}),
        ["scanned"] if parts.on("detect") => detect::scanned_report(),
        ["update", ..] if parts.on("update") => update::run(host, &session),
        ["first-run"] if parts.on("setup") => setup::first_run(host),
        ["sessions", "dismiss"] if parts.on("sessions") => sessions::dismiss_command(host, params),
        ["sessions"] if parts.on("sessions") => {
            json!({"text": "usage: /essentials sessions dismiss"})
        }
        _ => json!({"text": format!("unknown: {name} {}\n{USAGE}", argv.join(" "))}),
    }
}

fn on_event(host: &Arc<Host>, params: &Value, parts: &parts::Parts) {
    if parts.on("permissions") {
        permissions::note_host_event(params);
    }
    match params.get("type").and_then(Value::as_str) {
        Some("session_start") => {
            if parts.on("status-command") {
                status_command::on_event(host, params);
            }
            if parts.on("templates") {
                templates::session_start(host, params);
            }
            if parts.on("links") {
                links::session_start(host, params);
            }
            if prompt::interactive(params) {
                if parts.on("sessions") {
                    sessions::session_start(host, params);
                }
                if parts.on("detect") {
                    detect::notify(host);
                }
                if parts.on("update") {
                    let host = Arc::clone(host);
                    let _ = std::thread::spawn(move || update::notify(&host));
                }
            }
        }
        Some("user_return") => {
            if parts.on("sessions") {
                sessions::refresh(host, params);
            }
            if parts.on("recap") {
                recap::user_return(host, params);
            }
        }
        Some("turn_end") => {
            if parts.on("status-command") {
                status_command::on_event(host, params);
            }
            if parts.on("usage") {
                usage::record_turn(&prompt::session_id(params), &params["usage"]);
            }
            if parts.on("sessions") {
                sessions::refresh(host, params);
            }
            if parts.on("auto-continue") {
                auto_continue::turn_end(host, params);
            }
            if parts.on("notify") {
                notify::turn_end(host, params);
            }
            let mut workers: Vec<fn(&Host, &Value)> = Vec::new();
            if parts.on("title") {
                workers.push(title::turn_end);
            }
            if parts.on("suggest") {
                workers.push(suggest::turn_end);
            }
            if parts.on("usage-warn") {
                workers.push(usage_warn::turn_end);
            }
            for worker in workers {
                let host = Arc::clone(host);
                let params = params.clone();
                let _ = std::thread::spawn(move || worker(&host, &params));
            }
        }
        _ => {}
    }
}

fn tool_before(
    host: &Host,
    gate: &permissions::ApprovalGate,
    hub: &Arc<Hub>,
    params: &Value,
    parts: &parts::Parts,
) -> Value {
    let first = hub.tool_before(params);
    match first["decision"].as_str() {
        Some("deny") => first,
        Some("modify") => {
            let mut changed = params.clone();
            changed["args"] = first["args"].clone();
            let then = own_tool_before(host, gate, &changed, parts);
            if then["decision"] == "allow" {
                first
            } else {
                then
            }
        }
        _ => own_tool_before(host, gate, params, parts),
    }
}

fn own_tool_before(
    host: &Host,
    gate: &permissions::ApprovalGate,
    params: &Value,
    parts: &parts::Parts,
) -> Value {
    if parts.on("guard") {
        let verdict = guard::tool_before(params);
        if verdict.get("decision").and_then(Value::as_str) == Some("deny") {
            return verdict;
        }
    }
    if parts.on("secrets")
        && let Some(denied) = secrets::precheck(params)
    {
        return denied;
    }
    if !parts.on("permissions") {
        return if parts.on("secrets") {
            secrets::tool_before(params)
        } else {
            json!({"decision": "allow"})
        };
    }
    let verdict = permissions::tool_before(host, gate, params);
    if !parts.on("secrets") {
        return verdict;
    }
    match verdict.get("decision").and_then(Value::as_str) {
        Some("allow") => secrets::tool_before(params),
        Some("modify") => {
            let mut modified = params.clone();
            if let Some(args) = verdict.get("args") {
                modified["args"] = args.clone();
            }
            let after = secrets::tool_before(&modified);
            if after.get("decision").and_then(Value::as_str) == Some("allow") {
                verdict
            } else {
                after
            }
        }
        _ => verdict,
    }
}

fn merge_after(mut base: Value, next: Value) -> Value {
    if let (Some(base), Value::Object(next)) = (base.as_object_mut(), next) {
        base.extend(next);
    }
    base
}

#[allow(clippy::too_many_arguments)]
fn handle(
    host: &Arc<Host>,
    vim_state: &Mutex<VimState>,
    gate: &permissions::ApprovalGate,
    hub: &Arc<Hub>,
    id: Value,
    method: &str,
    params: &Value,
    enabled: &parts::Parts,
) -> Value {
    chats::enter(params);
    match method {
        "plugin/manifest" => {
            if enabled.on("skills") {
                skills::publish_completion_for_params(params);
            }
            json!({"id": id, "result": declared(enabled, &Folds::load())})
        }
        "plugin/tools" => {
            let mut tools = tool_defs(enabled);
            if enabled.on("scaffold") {
                tools.extend(scaffold::tool_defs(params));
            }
            tools.extend(hub.tools());
            json!({"id": id, "result": {"tools": tools}})
        }
        "command/run" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            match hub.command(name, params) {
                Some(reply) => answered(id, reply),
                None => json!({"id": id, "result": command_run(host, gate, params, enabled)}),
            }
        }
        "agent/before_start" => {
            let texts = hub.texts("agent/before_start", params);
            let result = if texts.is_empty() {
                json!({})
            } else {
                json!({"text": texts.join("\n\n")})
            };
            json!({"id": id, "result": result})
        }
        "input/submit" => json!({"id": id, "result": hub.submit(params)}),
        "input/key" => json!({"id": id, "result": input_key(vim_state, params, enabled)}),
        "input/mention" => json!({"id": id, "result": mention::list(params)}),
        "tool/before" => {
            json!({"id": id, "result": tool_before(host, gate, hub, params, enabled)})
        }
        "tool/after" => {
            let mut result = json!({});
            if enabled.on("guard") {
                result = guard::tool_after(params);
            }
            if enabled.on("secrets") {
                let seen = merge_after(params.clone(), result.clone());
                result = merge_after(result, secrets::tool_after(&seen));
            }
            if enabled.on("self-memory") {
                let seen = merge_after(params.clone(), result.clone());
                result = merge_after(result, self_memory::tool_after(&seen));
            }
            json!({"id": id, "result": result})
        }
        "context/trim" => {
            let result = if enabled.on("self-memory") {
                self_memory::context_trim(params)
            } else {
                json!({})
            };
            json!({"id": id, "result": result})
        }
        "prompt/context" => {
            let mut texts = Vec::new();
            for (part, text) in [
                ("ambition", AMBITION),
                ("customize", CUSTOMIZE),
                ("check-work", CHECK_WORK),
            ] {
                if enabled.on(part) {
                    texts.push(text.to_string());
                }
            }
            if enabled.on("secrets") {
                let guidance = secrets::prompt_context();
                if !guidance.is_empty() {
                    texts.push(guidance);
                }
            }
            if enabled.on("skills")
                && let Some(listing) = skills::prompt_context(params)
                && !listing.is_empty()
            {
                texts.push(listing);
            }
            if enabled.on("stamp")
                && let Some(line) = stats::prompt_context(params)
            {
                texts.push(line);
            }
            texts.extend(hub.texts("prompt/context", params));
            json!({"id": id, "result": {"text": texts.join("

")}})
        }
        "tool/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let result = if name == secrets::TOOL_NAME && enabled.on("secrets") {
                secrets::tool_call(host, params)
            } else if skills::TOOLS.contains(&name) && enabled.on("skills") {
                skills::tool_call(name, params)
            } else if name == self_control::TOOL && enabled.on(self_control::PART) {
                self_control::tool_call(host, params)
            } else if name == create::TOOL && enabled.on(create::PART) {
                create::tool_call(params)
            } else if scaffold::is_tool(name) && enabled.on("scaffold") {
                scaffold::tool_call(name, params)
            } else if name == self_memory::TOOL_NAME && enabled.on("self-memory") {
                self_memory::tool_call(params)
            } else if let Some(reply) = hub.tool(name, params) {
                return answered(id, reply);
            } else {
                json!({"content": format!("unknown tool: {name}"), "is_error": true})
            };
            json!({"id": id, "result": result})
        }
        other => match hub.other(other, params) {
            Some(reply) => answered(id, reply),
            None => json!({"id": id, "error": {
                "code": -32601,
                "message": format!("method not found: {other}")
            }}),
        },
    }
}

fn answered(id: Value, mut reply: Value) -> Value {
    reply["id"] = id;
    reply
}

fn turn(session: &str, running: bool, enabled: &parts::Parts) {
    if enabled.on("chats") {
        chats::turn(session, running);
    }
    if enabled.on("keep-awake") {
        keep_awake::turn(session, running);
    }
}

fn sidecar(enabled: Arc<parts::Parts>) {
    settings::migrate();
    if enabled.on("secrets") {
        secrets::init();
    }
    let host = Arc::new(Host::new());
    let hub = Hub::new(Arc::clone(&host), Folds::load());
    hub.watch();
    if hub.has("mcp") {
        let host = Arc::clone(&host);
        std::thread::spawn(move || bots::keep(&host));
    }
    let vim_state = Arc::new(Mutex::new(VimState::default()));
    let gate = Arc::new(permissions::new_gate());
    let mut workers: Vec<std::thread::JoinHandle<()>> = Vec::new();
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        workers.retain(|w| !w.is_finished());
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = v.get("method").and_then(Value::as_str).unwrap_or("");
        if method == "plugin/shutdown" {
            keep_awake::release();
            chats::shutdown();
            secrets::cleanup();
            hub.close(&v["params"]);
            if let Some(id) = v.get("id").cloned() {
                host.write(&json!({"id": id, "result": {}}));
            }
            break;
        }
        if method.is_empty() {
            if let Some(id) = v.get("id").and_then(Value::as_str)
                && !hub.answer(id, v.clone())
            {
                host.deliver(id, v.clone());
            }
            continue;
        }
        let params = v.get("params").cloned().unwrap_or(Value::Null);
        let running = match (method, params["type"].as_str()) {
            ("agent/before_start", _) => Some(true),
            ("event/notify", Some("turn_end")) => Some(false),
            _ => None,
        };
        if let Some(running) = running {
            turn(&prompt::session_id(&params), running, &enabled);
        }
        let Some(id) = v.get("id").cloned() else {
            if method == "event/notify" {
                stats::on_event(&params, &enabled);
                hub.event(&params);
                let host = host.clone();
                let enabled = Arc::clone(&enabled);
                workers.push(std::thread::spawn(move || {
                    on_event(&host, &params, &enabled)
                }));
            }
            continue;
        };
        let method = method.to_string();
        let host = host.clone();
        let vim_state = vim_state.clone();
        let gate = gate.clone();
        let hub = Arc::clone(&hub);
        let enabled = Arc::clone(&enabled);
        workers.push(std::thread::spawn(move || {
            let reply = handle(
                &host, &vim_state, &gate, &hub, id, &method, &params, &enabled,
            );
            host.write(&reply);
        }));
    }
    host.close();
    hub.close(&json!({"reason": "session_end"}));
    keep_awake::release();
    chats::shutdown();
    for w in workers {
        let _ = w.join();
    }
    secrets::cleanup();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if std::env::args_os()
        .next()
        .is_some_and(|me| std::path::Path::new(&me).file_stem() == Some("crew".as_ref()))
    {
        return gray_comms::app::run(args);
    }
    if let Some((folded, as_typed)) = args.first().and_then(|word| Folds::for_word(word)) {
        return (folded.main)(args[usize::from(!as_typed)..].to_vec());
    }
    let enabled = parts::Parts::load("essentials", PARTS);
    let disabled = |part: &str| !enabled.on(part);
    match args.first().map(String::as_str) {
        Some("manifest") => {
            settings::migrate();
            if enabled.on("skills") {
                skills::publish_completion_cwd();
            }
            println!("{}", declared(&enabled, &Folds::load()));
        }
        Some("sidecar") => sidecar(Arc::new(enabled)),
        Some("update") if disabled("update") => println!("update is off in this install"),
        Some("update") => update::cli(),
        Some("usage") | Some("cost") if disabled("usage") => {
            println!("usage is off in this install")
        }
        Some("usage") | Some("cost") => {
            println!(
                "{}",
                usage::usage_command(&args[1..])["text"]
                    .as_str()
                    .unwrap_or("")
            );
        }
        Some("copy") if disabled("copy") => println!("copy is off in this install"),
        Some("copy") => println!(
            "{}",
            copy::copy_command_with("", &args[1..])["text"]
                .as_str()
                .unwrap_or("")
        ),
        Some("export") if disabled("export") => println!("export is off in this install"),
        Some("export") => println!(
            "{}",
            export::export_command(None, "", &args[1..])["text"]
                .as_str()
                .unwrap_or("")
        ),
        Some("hotkeys") if disabled("hotkeys") => println!("hotkeys is off in this install"),
        Some("hotkeys") => println!(
            "{}",
            hotkeys::hotkeys_command(&args[1..])["text"]
                .as_str()
                .unwrap_or("")
        ),
        Some("intro") if disabled("intro") => println!("intro is off in this install"),
        Some("intro") => println!(
            "{}",
            intro::intro_command(&args[1..])["text"]
                .as_str()
                .unwrap_or("")
        ),
        Some("thinking") if disabled("thinking") => println!("thinking is off in this install"),
        Some("thinking") => println!(
            "{}",
            thinking::thinking_command(&args[1..])["text"]
                .as_str()
                .unwrap_or("")
        ),
        Some("scanned") if disabled("detect") => println!("detect is off in this install"),
        Some("scanned") => {
            println!(
                "{}",
                detect::scanned_report()["text"].as_str().unwrap_or("")
            )
        }
        Some("secrets") if disabled("secrets") => println!("secrets is off in this install"),
        Some("secrets") => std::process::exit(secrets::run_cli(&args[1..])),
        Some("set" | "rm" | "list" | "exec" | "elevate-setup" | "reap") if disabled("secrets") => {
            println!("secrets is off in this install")
        }
        Some("set" | "rm" | "list" | "exec" | "elevate-setup" | "reap") => {
            std::process::exit(secrets::run_cli(&args))
        }
        Some(_) => println!("{USAGE}"),
        None if std::io::stdin().is_terminal() => {
            eprintln!(
                "gray-essentials is a Gray plugin sidecar — install with `gray plugin install`"
            );
        }
        None => sidecar(Arc::new(enabled)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_includes_skills_and_secrets() {
        let m = manifest(&parts::Parts::load("essentials", PARTS));
        assert_eq!(m["name"], "essentials");
        let commands: Vec<&str> = m["commands"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(commands.contains(&"/skills"));
        assert!(commands.contains(&"/secrets"));
        assert!(commands.contains(&"/essentials"));
        let tools: Vec<&str> = m["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(
            tools,
            [
                "secret_request",
                "skill",
                "skills_search",
                "skills_install",
                "self_control",
                "create"
            ]
        );
        assert!(m["command_completions"]["/skills"].is_array());
    }

    #[test]
    fn records_are_off_by_default_and_ask_for_every_event_when_on() {
        let off = manifest(&parts::Parts::with(&["usage"]));
        assert!(
            !off["hooks"]
                .as_array()
                .unwrap()
                .contains(&json!("pre_tool"))
        );
        for (part, command) in [("observe", "/observe"), ("stamp", "/stamps")] {
            assert!(PARTS.iter().any(|p| p.name == part && !p.default));
            let on = manifest(&parts::Parts::with(&[part]));
            assert_eq!(on["commands"], json!([command]));
            for hook in ["pre_tool", "post_tool", "turn_end"] {
                assert!(
                    on["hooks"].as_array().unwrap().contains(&json!(hook)),
                    "{part} needs {hook}"
                );
            }
        }
    }
}
