#[cfg(unix)]
pub mod cli;
mod curl;
#[cfg(unix)]
pub mod exec;
pub mod hosts;
pub mod mask;
#[cfg(unix)]
pub mod store;
#[cfg(unix)]
pub mod util;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(not(unix))]
mod fallback {
    use serde_json::{Value, json};

    use super::{hosts, mask::Masker};
    use crate::host::Host;

    pub const TOOL_NAME: &str = "secret_request";

    pub fn prompt_context() -> String {
        hosts::prompt().unwrap_or_default()
    }

    pub fn tool_def() -> Value {
        json!({
            "name": TOOL_NAME,
            "description": "Ask the user for a secret (API key, password, token) via a masked prompt. The value is stored in the keyring or kept in session memory and is never shown to the model; use {{secret:NAME}} in bash commands to reference it (for quoted heredocs like <<'EOF', pass it as `NAME={{secret:NAME}} cmd <<'EOF'` and read `NAME` from the environment).",
            "parameters": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Secret identifier (letters, digits, underscores; starts with a letter)."
                    },
                    "purpose": {
                        "type": "string",
                        "description": "Short explanation shown to the user for why the secret is needed."
                    }
                },
                "required": ["name", "purpose"]
            }
        })
    }

    pub fn init() {}
    pub fn cleanup() {}

    pub fn precheck(_params: &Value) -> Option<Value> {
        None
    }

    pub fn tool_before(params: &Value) -> Value {
        let command = params["args"]["command"].as_str().unwrap_or("");
        if params["name"] == "bash"
            && let Some((command, _)) = hosts::add_keys(command, hosts::as_text)
        {
            let mut args = params["args"].clone();
            args["command"] = json!(command);
            return json!({"decision": "modify", "args": args});
        }
        json!({"decision": "allow"})
    }

    pub fn tool_after(params: &Value) -> Value {
        let content = params["content"].as_str().unwrap_or("");
        let values = hosts::values();
        let masker = Masker::new(values.iter().map(|(h, v)| (h.as_str(), v.as_str())));
        let masked = masker.mask(content);
        if masked == content {
            json!({})
        } else {
            json!({"content": masked})
        }
    }

    pub fn tool_call(_host: &Host, _params: &Value) -> Value {
        json!({
            "content": "gray-secrets is only supported on Unix systems.",
            "is_error": true
        })
    }

    pub fn command(_host: &Host, _argv: &[String]) -> Value {
        json!({"text": "gray-secrets is only supported on Unix systems."})
    }

    pub fn run_cli(args: &[String]) -> i32 {
        if args.first().is_some_and(|word| word == "host") {
            return hosts::cli(&args[1..], |_| false);
        }
        eprintln!("gray-secrets is only supported on Unix systems.");
        1
    }
}

#[cfg(not(unix))]
pub use fallback::*;
