//! argv: `manifest` prints the merged manifest; `sidecar` / bare-on-a-pipe

use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

mod host;
mod parts;

#[allow(dead_code)]
#[path = "mods/goal/mod.rs"]
mod goal;
#[path = "mods/monitor.rs"]
mod monitor;
#[allow(dead_code)]
#[path = "mods/todo.rs"]
mod todo;

#[cfg(test)]
static TEST_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

const PARTS: &[parts::Part] = &[
    parts::Part {
        name: "todo",
        default: false,
        description: "per-project todo list: the todo tool and /todos",
    },
    parts::Part {
        name: "goal",
        default: false,
        description: "persistent goal checklists with an independent auditor",
    },
    parts::Part {
        name: "monitor",
        default: false,
        description: "wakes the session on each line a background command prints",
    },
];

/// Same type as each module's `Ask` alias: the host/ask round-trip.
type Ask<'a> = dyn FnMut(&Value) -> Option<Value> + 'a;
type Pending = Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>>;
/// Internal cap on host/ask waits — under the host's outer TTL (as in todo).
const ASK_TTL: Duration = Duration::from_secs(290);

const META: &str = "/tasks";

fn union_strs(acc: &mut Vec<Value>, m: &Value, key: &str) {
    for v in m.get(key).and_then(Value::as_array).into_iter().flatten() {
        if !acc.contains(v) {
            acc.push(v.clone());
        }
    }
}

fn union_completion(acc: &mut Vec<Value>, m: &Value) {
    let word = |v: &Value| {
        v.as_str()
            .or_else(|| v.get("arg").and_then(Value::as_str))
            .map(str::to_string)
    };
    for v in m
        .get("completion")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(w) = word(v)
            && !acc
                .iter()
                .any(|seen| word(seen).as_deref() == Some(w.as_str()))
        {
            acc.push(v.clone());
        }
    }
}

fn union_tools(acc: &mut Vec<Value>, m: &Value) {
    for t in m
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = t.get("name");
        if !acc.iter().any(|x| x.get("name") == name) {
            acc.push(t.clone());
        }
    }
}

fn union_map(acc: &mut serde_json::Map<String, Value>, m: &Value, key: &str) {
    if let Some(map) = m.get(key).and_then(Value::as_object) {
        for (k, v) in map {
            acc.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
}

fn manifest(parts: &parts::Parts) -> Value {
    let mut tools: Vec<Value> = Vec::new();
    let mut commands: Vec<Value> = vec![json!(META)];
    let mut hooks: Vec<Value> = Vec::new();
    let mut subcommands: Vec<Value> = Vec::new();
    let mut completion: Vec<Value> = Vec::new();
    let mut capabilities: Vec<Value> = Vec::new();
    let mut descriptions = serde_json::Map::new();
    let mut turn_local = serde_json::Map::new();
    let enabled: [(&str, Value); 3] = [
        ("todo", todo::manifest_todo()),
        ("goal", goal::manifest_goal()),
        ("monitor", monitor::manifest_monitor()),
    ];
    for (name, m) in &enabled {
        if !parts.on(name) {
            continue;
        }
        union_tools(&mut tools, m);
        union_strs(&mut commands, m, "commands");
        union_strs(&mut hooks, m, "hooks");
        union_strs(&mut subcommands, m, "subcommands");
        union_completion(&mut completion, m);
        union_strs(&mut capabilities, m, "capabilities");
        union_map(&mut descriptions, m, "command_descriptions");
        union_map(&mut turn_local, m, "turn_local");
    }
    descriptions.insert(META.into(), json!("list the task trackers"));
    json!({
        "name": "tasks",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": "2.0",
        "description": "todos, goals and monitors",
        "sidecar_args": ["sidecar"],
        "tools": tools,
        "commands": commands,
        "command_descriptions": descriptions,
        "turn_local": turn_local,
        "subcommands": subcommands,
        "completion": completion,
        "hooks": hooks,
        "capabilities": capabilities,
        "pages": if parts.on("goal") { json!([goal::page::declared()]) } else { json!([]) },
        "composer_actions": if parts.on("goal") { json!([goal::page::action()]) } else { json!([]) },
        "parts": parts.manifest(PARTS),
    })
}

#[derive(Clone, Copy)]
enum Owner {
    Todo,
    Goal,
    Monitor,
}

impl Owner {
    fn part(self) -> &'static str {
        match self {
            Owner::Todo => "todo",
            Owner::Goal => "goal",
            Owner::Monitor => "monitor",
        }
    }
}

fn tool_owner(name: &str) -> Option<Owner> {
    match name {
        "todo" => Some(Owner::Todo),
        goal::TOOL_NAME => Some(Owner::Goal),
        "monitor" => Some(Owner::Monitor),
        _ => None,
    }
}

fn command_owner(name: &str) -> Option<Owner> {
    match name {
        "/todos" => Some(Owner::Todo),
        "/goal" => Some(Owner::Goal),
        "/monitor" => Some(Owner::Monitor),
        _ => None,
    }
}

fn collect_text(acc: &mut Vec<String>, reply: Option<Value>) {
    let Some(reply) = reply else { return };
    let Some(result) = reply.get("result") else {
        return;
    };
    for key in ["text", "message", "append"] {
        if let Some(t) = result.get(key).and_then(Value::as_str) {
            let t = t.trim_end();
            if !t.is_empty() && !acc.iter().any(|seen| seen == t) {
                acc.push(t.to_string());
            }
        }
    }
}

fn joined(texts: Vec<String>) -> Value {
    if texts.is_empty() {
        json!({})
    } else {
        json!({ "text": texts.join("\n\n") })
    }
}

fn dispatch(owner: Owner, req: &Value, ask: &mut Ask, link: &host::HostLink) -> Option<Value> {
    match owner {
        Owner::Todo => todo::handle_todo(req, ask).0,
        Owner::Goal => goal::wire::handle_goal(req).0,
        Owner::Monitor => monitor::handle_monitor(req, link),
    }
}

fn tasks_command(parts: &parts::Parts) -> String {
    let rows: [(&str, &str); 3] = [
        ("todo", "/todos    per-project todo list (tool: todo)"),
        (
            "goal",
            "/goal     persistent goals + independent auditor (tool: goal)",
        ),
        (
            "monitor",
            "/monitor  wake the session on a command's output (tool: monitor)",
        ),
    ];
    let mut out = format!(
        "gray-tasks {} — the parts that are on:",
        env!("CARGO_PKG_VERSION")
    );
    for (name, row) in rows {
        if parts.on(name) {
            out.push_str("\n  ");
            out.push_str(row);
        }
    }
    out
}

fn handle(
    req: &Value,
    ask: &mut Ask,
    link: &host::HostLink,
    parts: &parts::Parts,
) -> (Option<Value>, bool) {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let Some(id) = id else {
        if method == "event/notify"
            && params.get("type").and_then(Value::as_str) == Some("turn_end")
            && parts.on("goal")
        {
            goal::wire::on_turn_end(&params);
            push_goal_status(link, &params);
        }
        return (None, method == "plugin/shutdown");
    };
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let goal_touch = match method {
        "agent/before_start" => true,
        "command/run" => name == "/goal",
        "tool/call" => name == goal::TOOL_NAME,
        _ => false,
    };
    if goal_touch && parts.on("goal") {
        let (reply, _) = handle_inner(req, method, &params, id, ask, link, parts);
        push_goal_status(link, &params);
        return (reply, false);
    }
    handle_inner(req, method, &params, id, ask, link, parts)
}

fn push_goal_status(link: &host::HostLink, params: &Value) {
    let sid = params["session"]["id"].as_str().unwrap_or("");
    let Ok(home) = goal::gray_home() else {
        return;
    };
    let Ok(store) = goal::Store::new(&home) else {
        return;
    };
    let text = goal::footer_status(&store, sid);
    let msg = json!({
        "id": "goal-status",
        "method": "host/status",
        "params": {"key": "goal", "text": text},
    });
    let mut out = link.out.lock().expect("stdout");
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

fn handle_inner(
    req: &Value,
    method: &str,
    params: &Value,
    id: Value,
    ask: &mut Ask,
    link: &host::HostLink,
    parts: &parts::Parts,
) -> (Option<Value>, bool) {
    let params = params.clone();
    let result = match method {
        "plugin/manifest" => manifest(parts),
        "prompt/context" => {
            let mut texts = Vec::new();
            if parts.on("goal") {
                collect_text(&mut texts, goal::wire::handle_goal(req).0);
            }
            joined(texts)
        }
        "agent/before_start" => {
            monitor::stop_others(params["session"]["id"].as_str().unwrap_or(""));
            let mut texts = Vec::new();
            if parts.on("goal") {
                collect_text(&mut texts, goal::wire::handle_goal(req).0);
            }
            joined(texts)
        }
        "tool/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            match tool_owner(name) {
                Some(owner) if parts.on(owner.part()) => {
                    let (reply, _) = match dispatch(owner, req, ask, link) {
                        Some(reply) => (Some(reply), false),
                        None => (None, false),
                    };
                    return (reply, false);
                }
                _ => json!({ "content": format!("unknown tool: {name}"), "is_error": true }),
            }
        }
        "command/run" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            if name == META {
                json!({ "text": tasks_command(parts) })
            } else if let Some(owner) = command_owner(name)
                && parts.on(owner.part())
            {
                let (reply, _) =
                    dispatch(owner, req, ask, link).map_or((None, false), |r| (Some(r), false));
                return (reply, false);
            } else {
                json!({ "text": format!("unknown command {name} — try {META}") })
            }
        }
        "input/submit" => {
            if parts.on("goal") {
                goal::wire::on_input_submit(&params);
            }
            json!({})
        }
        "plugin/shutdown" => return (Some(json!({ "id": id, "result": {} })), true),
        _ => {
            let error = json!({ "code": -32601, "message": format!("method not found: {method}") });
            return (Some(json!({ "id": id, "error": error })), false);
        }
    };
    (Some(json!({ "id": id, "result": result })), false)
}

fn sidecar(parts: &parts::Parts) -> std::io::Result<()> {
    monitor::recover_orphans();
    let stdout = Arc::new(Mutex::new(std::io::stdout()));
    let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
    let counter = Arc::new(Mutex::new(0u64));
    let link = host::HostLink {
        out: stdout.clone(),
    };

    let (work_tx, work_rx) = mpsc::channel::<Value>();
    let reader_pending = pending.clone();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(id) = v.get("id").and_then(Value::as_str)
                && v.get("method").is_none()
            {
                if let Some(tx) = reader_pending.lock().expect("pending").remove(id) {
                    let _ = tx.send(v.get("result").cloned().unwrap_or(Value::Null));
                }
                continue;
            }
            let method = v.get("method").and_then(Value::as_str);
            let notice = matches!(method, Some("plugin/shutdown") | Some("event/notify"));
            if (v.get("id").is_some() || notice) && work_tx.send(v).is_err() {
                break;
            }
        }
    });

    let mut ask = |params: &Value| -> Option<Value> {
        let id = {
            let mut n = counter.lock().expect("id counter");
            *n += 1;
            format!("q{n}")
        };
        let (tx, rx) = mpsc::channel();
        pending.lock().expect("pending").insert(id.clone(), tx);
        {
            let req = json!({"id": id, "method": "host/ask", "params": params});
            let mut o = stdout.lock().expect("stdout");
            let _ = writeln!(o, "{req}");
            let _ = o.flush();
        }
        let reply = rx.recv_timeout(ASK_TTL).ok();
        pending.lock().expect("pending").remove(&id);
        reply
    };

    for req in work_rx {
        let (reply, exit) = handle(&req, &mut ask, &link, parts);
        if let Some(reply) = reply {
            let mut o = stdout.lock().expect("stdout");
            let _ = writeln!(o, "{reply}");
            let _ = o.flush();
        }
        if exit {
            break;
        }
    }
    monitor::shutdown();
    Ok(())
}

fn part_cli(part: &str, args: &[String], parts: &parts::Parts) -> std::io::Result<()> {
    match part {
        "goal" if args.first().is_some_and(|a| a == "page") => {
            if let Err(e) = goal::page::run(&args[1..]) {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
            Ok(())
        }
        "goal" => {
            match goal::cli::args_for(args.to_vec()) {
                Ok(parsed) => match goal::cli::run(&parsed) {
                    Ok(reply) => print!("{}", reply.text),
                    Err(e) => {
                        eprintln!("{e:#}");
                        std::process::exit(1);
                    }
                },
                Err(e) => e.exit(),
            }
            Ok(())
        }
        other => {
            eprintln!(
                "gray-tasks {other} has no CLI — it answers the sidecar wire only (tools and slash commands stay as in gray-{other})"
            );
            let _ = parts;
            Ok(())
        }
    }
}

fn usage(parts: &parts::Parts) -> String {
    let mut out = format!(
        "gray-tasks {} — one sidecar for todo, goal and monitor.\n\
         They are parts of Essentials: switch them with `gray plugin parts essentials`.\n\n\
         Parts:",
        env!("CARGO_PKG_VERSION")
    );
    for p in PARTS {
        out.push_str(&format!(
            "\n  {:<12} {}  {}",
            p.name,
            if parts.on(p.name) { "on " } else { "off" },
            p.description
        ));
    }
    out.push_str(
        "\n\nUsage: gray tasks <part> <args…>   (goal)\n\
         \x20      gray tasks manifest        print the merged manifest\n\
         \x20      gray tasks sidecar         run the sidecar (default on a pipe)",
    );
    out
}

pub fn manifest_now() -> Value {
    manifest(&parts::Parts::load("essentials", PARTS))
}

fn start(args: Vec<String>) -> std::io::Result<()> {
    let parts = parts::Parts::load("essentials", PARTS);
    let mut args = args;
    if args.first().is_some_and(|word| word == "audit-run") {
        args.insert(0, "goal".to_string());
    }
    match args.first().map(String::as_str) {
        Some("manifest") => {
            println!("{}", manifest(&parts));
            Ok(())
        }
        Some("sidecar") => sidecar(&parts),
        Some(part) if PARTS.iter().any(|p| p.name == part) => {
            if parts.on(part) {
                part_cli(part, &args[1..], &parts)
            } else {
                eprintln!(
                    "the {part} part is off — enable it with `gray plugin enable essentials/{part}`"
                );
                Ok(())
            }
        }
        None if std::io::stdin().is_terminal() => {
            println!("{}", usage(&parts));
            Ok(())
        }
        None => sidecar(&parts),
        Some("-h" | "--help" | "help") => {
            println!("{}", usage(&parts));
            Ok(())
        }
        Some(other) => {
            eprintln!("unknown part '{other}'\n\n{}", usage(&parts));
            std::process::exit(2);
        }
    }
}

pub fn run(args: Vec<String>) {
    if let Err(e) = start(args) {
        eprintln!("gray tasks: {e:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kanban_is_gone_and_a_saved_switch_for_it_does_no_harm() {
        let parts = parts::Parts::from_enabled(&["todo", "kanban"], PARTS);
        let m = manifest(&parts);
        assert_eq!(m["commands"], json!([META, "/todos"]));
        assert!(!m.to_string().contains("kanban"));
    }
}
