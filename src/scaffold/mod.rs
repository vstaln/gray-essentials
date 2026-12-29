mod fs;
mod patch;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::host::Host;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Edit,
    Patch,
    Bare,
}

impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Family::Edit => "edit",
            Family::Patch => "patch",
            Family::Bare => "bare",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "edit" | "oppi" | "claude" | "gemini" | "generic" | "open" => Some(Family::Edit),
            "patch" | "codex" | "openai" | "gpt" => Some(Family::Patch),
            "bare" | "none" | "off" | "minimal" => Some(Family::Bare),
            _ => None,
        }
    }
}

pub const TOOLS: &[&str] = &["read", "edit", "write", "apply_patch"];

pub fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name)
}

fn config_path() -> PathBuf {
    let home = std::env::var_os("GRAY_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".gray")))
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".gray")))
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("scaffold.txt")
}

fn override_family() -> Option<Family> {
    for raw in [
        std::env::var("GRAY_SCAFFOLD").ok(),
        std::fs::read_to_string(config_path()).ok(),
    ]
    .into_iter()
    .flatten()
    {
        let t = raw.trim();
        if !t.is_empty() && !t.eq_ignore_ascii_case("auto") {
            return Family::parse(t);
        }
    }
    None
}

fn is_o_series(leaf: &str) -> bool {
    ["o1", "o3", "o4"].iter().any(|p| {
        leaf == *p || leaf.starts_with(&format!("{p}-")) || leaf.starts_with(&format!("{p}."))
    })
}

pub fn clean_path(path: &Path) -> PathBuf {
    fs::clean_path(path)
}

pub fn patch_paths(input: &str) -> Result<Vec<String>, String> {
    patch::patch_paths(input)
}

pub fn patch_added_sections(input: &str) -> Result<Vec<(String, String)>, String> {
    patch::added_sections(input)
}

pub fn detect_family(session: &Value) -> Family {
    if let Some(ov) = override_family() {
        return ov;
    }
    let model = session.get("model");
    let id = model
        .and_then(|m| m.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let provider = model
        .and_then(|m| m.get("provider_id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let leaf = id.rsplit('/').next().unwrap_or(id.as_str());

    if provider.contains("claude-sub") {
        return Family::Bare;
    }
    if (leaf.contains("gpt") && !leaf.contains("gpt-oss"))
        || leaf.contains("codex")
        || is_o_series(leaf)
        || provider.contains("codex")
    {
        return Family::Patch;
    }
    Family::Edit
}

pub fn tool_defs(params: &Value) -> Vec<Value> {
    let session = params.get("session").unwrap_or(&Value::Null);
    tools_for(detect_family(session))
}

pub fn tools_for(family: Family) -> Vec<Value> {
    match family {
        Family::Patch => vec![json!({
            "name": "apply_patch",
            "label": "Patch",
            "preview": "apply_patch",
            "direct_tool": true,
            "description": patch::DESCRIPTION,
            "parameters": {
                "type": "object",
                "properties": {
                    "input": {"type": "string"}
                },
                "required": ["input"]
            }
        })],
        Family::Edit => vec![
            json!({
                "name": "read",
                "label": "Read",
                "preview": "{path}",
                "read_only": true,
                "direct_tool": true,
                "description": "Read a file with line numbers.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "offset": {"type": "integer"},
                        "limit": {"type": "integer"}
                    },
                    "required": ["path"]
                }
            }),
            json!({
                "name": "edit",
                "label": "Edit",
                "preview": "{path}",
                "direct_tool": true,
                "description": "Replace exact text in a file using old_text/new_text or atomic edits ([{old_text, new_text}]).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "old_text": {"type": "string"},
                        "new_text": {"type": "string"},
                        "replace_all": {"type": "boolean"},
                        "edits": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "old_text": {"type": "string"},
                                    "new_text": {"type": "string"}
                                },
                                "required": ["old_text", "new_text"]
                            }
                        }
                    },
                    "required": ["path"]
                }
            }),
            json!({
                "name": "write",
                "label": "Write",
                "preview": "{path}",
                "direct_tool": true,
                "description": "Create or overwrite a file.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "content": {"type": "string"}
                    },
                    "required": ["path", "content"]
                }
            }),
        ],
        Family::Bare => vec![],
    }
}

fn run_tool(name: &str, args: &Value, cwd: &Path) -> fs::ToolRes {
    match name {
        "apply_patch" => patch::run(cwd, args),
        "read" => {
            let p = fs::get_str_any(args, &["path", "file_path"])?;
            let offset = fs::get_usize_any(args, &["offset", "start_line"]).unwrap_or(1);
            let limit = fs::get_usize_any(args, &["limit"])
                .unwrap_or(500)
                .clamp(1, 2000);
            fs::read_lines(cwd, p, offset, limit)
        }
        "edit" => {
            let p = fs::get_str_any(args, &["path", "file_path"])?;
            let edits = if let Some(arr) = args.get("edits").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err("edits array is empty.".into());
                }
                let mut pairs = Vec::with_capacity(arr.len());
                for item in arr {
                    let t = fs::get_str_any(item, &["old_text", "oldText", "old_string"])?;
                    let r = fs::get_str_any(item, &["new_text", "newText", "new_string"])?;
                    pairs.push((t.to_string(), r.to_string()));
                }
                pairs
            } else {
                let t = fs::get_str_any(args, &["old_text", "oldText", "old_string"])?;
                let r = fs::get_str_any(args, &["new_text", "newText", "new_string"])?;
                vec![(t.to_string(), r.to_string())]
            };
            let all = fs::get_bool_any(args, &["replace_all"]).unwrap_or(false);
            fs::apply_edits(cwd, p, &edits, all)
        }
        "write" => {
            let p = fs::get_str_any(args, &["path", "file_path"])?;
            let content = fs::get_str_any(args, &["content"])?;
            fs::write_text(cwd, p, content)
        }
        other => Err(format!("unknown scaffold tool: {other}")),
    }
}

pub fn tool_call(name: &str, params: &Value) -> Value {
    let args = params.get("args").unwrap_or(&Value::Null);
    let cwd_str = params
        .get("session")
        .and_then(|s| s.get("cwd"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    match run_tool(name, args, Path::new(cwd_str)) {
        Ok(content) => json!({"content": content, "is_error": false}),
        Err(msg) => json!({"content": msg, "is_error": true}),
    }
}

pub fn command(host: &Host, params: &Value, argv: &[String]) -> Value {
    let session = params.get("session").unwrap_or(&Value::Null);
    let arg = argv.first().map(|s| s.trim()).unwrap_or("");
    if arg.is_empty() || arg.eq_ignore_ascii_case("status") {
        let fam = detect_family(session);
        let model_id = session
            .get("model")
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("(unset)");
        let ov = override_family().map(|f| f.as_str()).unwrap_or("auto");
        let defs = tools_for(fam);
        let names: Vec<&str> = defs
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        let tools_str = if names.is_empty() {
            "bash only".to_string()
        } else {
            format!("bash + {}", names.join(", "))
        };
        return json!({"text": format!("scaffold: {} (override={ov}, model={model_id}) -> {tools_str}", fam.as_str())});
    }
    if arg.eq_ignore_ascii_case("auto") {
        let _ = std::fs::remove_file(config_path());
        host.write(&json!({"method": "host/tools_changed", "params": {}}));
        return json!({"text": format!("scaffold: auto ({})", detect_family(session).as_str())});
    }
    if let Some(fam) = Family::parse(arg) {
        let p = config_path();
        if let Err(e) = fs::write_atomic(&p, format!("{}\n", fam.as_str()).as_bytes()) {
            return json!({"text": format!("scaffold: failed to save {}: {e}", p.display())});
        }
        host.write(&json!({"method": "host/tools_changed", "params": {}}));
        return json!({"text": format!("scaffold: pinned to {}", fam.as_str())});
    }
    json!({"text": "usage: /scaffold [status|auto|edit|patch|bare]"})
}
