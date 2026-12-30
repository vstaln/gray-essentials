pub use essentials_common::{host, paths, scaffold, settings};

pub mod guard;
#[allow(dead_code)]
pub mod permissions;
pub mod secrets;

use essentials_common::activation;
use essentials_common::host::Host;
use serde_json::{Value, json};

pub const PLUGIN_NAME: &str = "essentials-gate";
pub const PROTOCOL: &str = "1.2";
pub const PART_DESCRIPTIONS: &[(&str, bool, &str)] = &[
    (
        "permissions",
        true,
        "tool approval modes and the approval prompt",
    ),
    (
        "secrets",
        true,
        "secret storage, masking and the secret_request tool",
    ),
    (
        "guard",
        true,
        "warn about dangerous code patterns in files being written",
    ),
];

const COMMANDS: &[(&str, &str, &str)] = &[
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
];

const TURN_LOCAL: &[(&str, &str, &[&str])] = &[
    ("permissions", "/permissions", &["*"]),
    ("secrets", "/secrets", &["*"]),
];

const COMMAND_COMPLETIONS: &[(&str, &str, &[&str])] = &[
    (
        "secrets",
        "/secrets",
        &["set", "rm", "list", "exec", "elevate-setup"],
    ),
    (
        "permissions",
        "/permissions",
        &["auto", "full", "bypass", "read-only"],
    ),
];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Enabled {
    pub permissions: bool,
    pub secrets: bool,
    pub guard: bool,
}

impl Enabled {
    pub fn active() -> Self {
        Self {
            permissions: activation::gate_active("permissions"),
            secrets: activation::gate_active("secrets"),
            guard: activation::gate_active("guard"),
        }
    }

    pub fn any(self) -> bool {
        self.permissions || self.secrets || self.guard
    }
}

pub fn manifest() -> Value {
    let on = Enabled::active();
    let mut tools: Vec<Value> = Vec::new();
    if on.secrets {
        tools.push(secrets::tool_def());
    }
    let mut commands: Vec<String> = Vec::new();
    let mut descriptions = serde_json::Map::new();
    for (part, name, description) in COMMANDS {
        if match *part {
            "permissions" => on.permissions,
            "secrets" => on.secrets,
            _ => false,
        } {
            commands.push((*name).to_string());
            descriptions.insert((*name).to_string(), json!(description));
        }
    }
    let mut turn_local = serde_json::Map::new();
    for (part, name, scopes) in TURN_LOCAL {
        if match *part {
            "permissions" => on.permissions,
            "secrets" => on.secrets,
            _ => false,
        } {
            turn_local.insert((*name).to_string(), json!(scopes));
        }
    }
    let mut command_completions = serde_json::Map::new();
    for (part, name, words) in COMMAND_COMPLETIONS {
        if match *part {
            "permissions" => on.permissions,
            "secrets" => on.secrets,
            _ => false,
        } {
            command_completions.insert((*name).to_string(), json!(words));
        }
    }
    for name in &commands {
        command_completions
            .entry(name.clone())
            .or_insert_with(|| json!([]));
    }
    let parts_on = |part: &str| activation::part_on(part);
    let mut hooks: Vec<&str> = Vec::new();
    if parts_on("permissions") {
        hooks.push("session_start");
    }
    if parts_on("permissions") || parts_on("secrets") {
        hooks.push("agent/before_start");
        hooks.push("turn_end");
    }
    if parts_on("permissions") || parts_on("secrets") || parts_on("guard") {
        hooks.push("tool/before");
    }
    if parts_on("secrets") || parts_on("guard") {
        hooks.push("tool/after");
    }
    if parts_on("secrets") {
        hooks.push("prompt/context");
    }
    let mut capabilities: Vec<&str> = Vec::new();
    if on.permissions || on.secrets {
        capabilities.push("host.ask");
    }
    let required_hooks: Vec<&str> = if parts_on("secrets") || parts_on("guard") {
        vec!["tool/after"]
    } else {
        Vec::new()
    };
    let parts: Vec<Value> = PART_DESCRIPTIONS
        .iter()
        .map(|(name, default, description)| {
            json!({
                "name": name,
                "default": default,
                "enabled": activation::part_on(name),
                "description": description,
            })
        })
        .collect();
    json!({
        "name": PLUGIN_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": PROTOCOL,
        "description": "Gray essentials gate: permissions, secrets and guard",
        "tools": tools,
        "commands": commands,
        "command_descriptions": descriptions,
        "turn_local": turn_local,
        "hooks": hooks,
        "required_hooks": required_hooks,
        "capabilities": capabilities,
        "completion": [],
        "command_completions": command_completions,
        "parts": parts,
    })
}

pub fn command(
    host: &Host,
    gate: &permissions::ApprovalGate,
    name: &str,
    argv: &[String],
    on: Enabled,
) -> Option<Value> {
    if on.permissions && permissions::COMMANDS.contains(&name) {
        return Some(permissions::command(name, gate, argv));
    }
    if on.secrets && name == "/secrets" {
        return Some(secrets::command(host, argv));
    }
    None
}

pub fn tool_before(
    host: &Host,
    gate: &permissions::ApprovalGate,
    params: &Value,
    on: Enabled,
) -> Value {
    if on.guard {
        let verdict = guard::tool_before(params);
        if verdict.get("decision").and_then(Value::as_str) == Some("deny") {
            return verdict;
        }
    }
    if on.secrets
        && let Some(denied) = secrets::precheck(params)
    {
        return denied;
    }
    if !on.permissions {
        return if on.secrets {
            secrets::tool_before(params)
        } else {
            json!({"decision": "allow"})
        };
    }
    let verdict = permissions::tool_before(host, gate, params);
    if !on.secrets {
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

pub fn tool_after(params: &Value, on: Enabled) -> Value {
    let mut result = json!({});
    if on.guard {
        result = guard::tool_after(params);
    }
    if on.secrets {
        let seen = merge_after(params.clone(), result.clone());
        result = merge_after(result, secrets::tool_after(&seen));
    }
    result
}

pub fn prompt_context(on: Enabled) -> String {
    if on.secrets {
        secrets::prompt_context()
    } else {
        String::new()
    }
}

pub fn tool_call(host: &Host, params: &Value, on: Enabled) -> Option<Value> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name == secrets::TOOL_NAME && on.secrets {
        return Some(secrets::tool_call(host, params));
    }
    None
}

pub fn note_host_event(params: &Value, on: Enabled) {
    if on.permissions {
        permissions::note_host_event(params);
    }
}

pub fn init(on: Enabled) {
    if on.secrets {
        secrets::init();
    }
}

pub fn cleanup(on: Enabled) {
    if on.secrets {
        secrets::cleanup();
    }
}

pub fn cli(args: &[String]) -> i32 {
    secrets::run_cli(args)
}
