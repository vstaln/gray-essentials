mod activity;
mod catalog;
mod chat;
mod cli;
mod entries;
mod menu;
mod narrow;
mod old_window;
mod panel;
#[cfg(target_os = "linux")]
mod pending;
mod procs;
mod prompt;
mod route;
pub mod runs;
mod settings;
mod supervisor;
mod tools;
mod widget;
mod workers;

use serde_json::{Value, json};

use crate::host::Host;

pub use cli::{run, run_narrow};
pub use prompt::context;

pub const NAME: &str = "subagents";
pub const COMMAND: &str = "/subagents";

pub fn tools() -> Vec<Value> {
    let mut all = vec![narrow::tool_def()];
    if let Value::Array(own) = tools::manifest_tools() {
        all.extend(own);
    }
    all
}

pub fn completions() -> Value {
    json!([
        {"arg": "run", "description": "start a named subagent run"},
        {"arg": "status", "description": "list this session's runs, or show one"},
        {"arg": "view", "description": "transcript tail of a run"},
        {"arg": "steer", "description": "message a run; resumes a finished one"},
        {"arg": "set", "description": "change a run's model or effort"},
        {"arg": "stop", "description": "cancel a run, or all of this session's"},
        {"arg": "places", "description": "computers runs can be sent to"},
        {"arg": "settings", "description": "default model, effort, context, concurrency"},
    ])
}

pub fn is_tool(name: &str) -> bool {
    name == narrow::TOOL || tools::is_subagent_tool(name)
}

pub fn tool_call(host: &Host, params: &Value) -> Value {
    if params["name"] == narrow::TOOL {
        return narrow::tool_call(params);
    }
    let done = tools::handle_tool(host, params);
    old_window::warn(host);
    done
}

pub fn denied(params: &Value) -> Option<Value> {
    Some(narrow::tool_before(params)).filter(|verdict| verdict["decision"] == "deny")
}

pub fn command(params: &Value) -> Result<Value, String> {
    cli::command(params).map_err(|e| e.to_string())
}

#[cfg(test)]
mod manifest_tests {
    use super::*;

    /// gray headlines each tool with its declared label and only humanizes the
    /// wire name when none is set, so every folded-in tool must declare one.
    #[test]
    fn every_folded_tool_has_a_clean_label() {
        let tools = tools();
        assert!(!tools.is_empty());
        for t in &tools {
            let name = t["name"].as_str().unwrap_or("?");
            let label = t["label"].as_str().unwrap_or("").trim();
            assert!(!label.is_empty(), "tool {name} declares no label");
            assert!(
                !label.contains('_'),
                "tool {name} label {label:?} is a wire name"
            );
        }
    }

    /// A {field} or {a.b|filter} placeholder renders empty when the field is not
    /// a call arg, so every head path must be a declared parameter of the tool.
    #[test]
    fn every_folded_tool_preview_references_declared_params() {
        let tools = tools();
        for t in &tools {
            let name = t["name"].as_str().unwrap_or("?");
            let Some(preview) = t["preview"].as_str() else {
                continue;
            };
            let props = &t["parameters"]["properties"];
            let mut rest = preview;
            while let Some(open) = rest.find('{') {
                let Some(rel) = rest[open + 1..].find('}') else {
                    break;
                };
                let head = rest[open + 1..open + 1 + rel]
                    .split('|')
                    .next()
                    .unwrap_or("")
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .trim();
                if !head.is_empty() {
                    assert!(
                        props.get(head).is_some(),
                        "tool {name} preview references undeclared param {head:?}"
                    );
                }
                rest = &rest[open + 1 + rel + 1..];
            }
        }
    }
}
