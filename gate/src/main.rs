use std::io::{BufRead, IsTerminal};
use std::sync::Arc;

use essentials_common::chats;
use essentials_common::host::Host;
use essentials_gate::permissions;
use essentials_gate::{Enabled, PLUGIN_NAME};
use serde_json::{Value, json};

const USAGE: &str =
    "essentials-gate is the Gray essentials gate plugin (permissions, secrets, guard)";

fn session_id(params: &Value) -> String {
    params["session"]["id"].as_str().unwrap_or("").to_string()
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

fn on_event(params: &Value, on: Enabled) {
    essentials_gate::note_host_event(params, on);
}

fn handle(
    host: &Arc<Host>,
    gate: &permissions::ApprovalGate,
    id: Value,
    method: &str,
    params: &Value,
    on: Enabled,
) -> Value {
    chats::enter(params);
    match method {
        "plugin/manifest" => json!({"id": id, "result": essentials_gate::manifest()}),
        "plugin/tools" => {
            let mut tools: Vec<Value> = Vec::new();
            if on.secrets {
                tools.push(essentials_gate::secrets::tool_def());
            }
            json!({"id": id, "result": {"tools": tools}})
        }
        "command/run" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("/permissions");
            let argv = argv_of(params);
            let result = essentials_gate::command(host, gate, name, &argv, on)
                .unwrap_or_else(|| json!({"text": format!("unknown command {name}")}));
            json!({"id": id, "result": result})
        }
        "tool/before" => {
            json!({"id": id, "result": essentials_gate::tool_before(host, gate, params, on)})
        }
        "tool/after" => json!({"id": id, "result": essentials_gate::tool_after(params, on)}),
        "prompt/context" => {
            json!({"id": id, "result": {"text": essentials_gate::prompt_context(on)}})
        }
        "tool/call" => {
            let result = essentials_gate::tool_call(host, params, on).unwrap_or_else(|| {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                json!({"content": format!("unknown tool: {name}"), "is_error": true})
            });
            json!({"id": id, "result": result})
        }
        "agent/before_start" => json!({"id": id, "result": {}}),
        other => json!({"id": id, "error": {
            "code": -32601,
            "message": format!("method not found: {other}")
        }}),
    }
}

fn self_heal() {
    let live = essentials_gate::manifest();
    let path = essentials_common::activation::cache_path();
    let cached = std::fs::read(&path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    if cached.as_ref() != Some(&live) {
        let _ = essentials_common::paths::write_atomic(&path, &format!("{live}\n"));
    }
}

fn sidecar() {
    self_heal();
    let on = Enabled::active();
    essentials_gate::init(on);
    let host = Arc::new(Host::new());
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
            chats::shutdown();
            essentials_gate::cleanup(on);
            if let Some(id) = v.get("id").cloned() {
                host.write(&json!({"id": id, "result": {}}));
            }
            break;
        }
        if method.is_empty() {
            if let Some(id) = v.get("id").and_then(Value::as_str) {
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
        if let Some(running) = running
            && (on.permissions || on.secrets)
        {
            chats::turn(&session_id(&params), running);
        }
        let Some(id) = v.get("id").cloned() else {
            if method == "event/notify" {
                let params = params.clone();
                workers.push(std::thread::spawn(move || on_event(&params, on)));
            }
            continue;
        };
        let method = method.to_string();
        let host = host.clone();
        let gate = gate.clone();
        workers.push(std::thread::spawn(move || {
            let reply = handle(&host, &gate, id, &method, &params, on);
            host.write(&reply);
        }));
    }
    host.close();
    chats::shutdown();
    for w in workers {
        let _ = w.join();
    }
    essentials_gate::cleanup(on);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("manifest") => println!("{}", essentials_gate::manifest()),
        Some("sidecar") => sidecar(),
        Some("secrets") => std::process::exit(essentials_gate::cli(&args[1..])),
        Some("set" | "rm" | "list" | "exec" | "elevate-setup" | "reap") => {
            std::process::exit(essentials_gate::cli(&args))
        }
        Some(_) => println!("{USAGE}"),
        None if std::io::stdin().is_terminal() => {
            eprintln!(
                "{PLUGIN_NAME} is a Gray plugin sidecar — install with `gray plugin install`"
            );
        }
        None => sidecar(),
    }
}
