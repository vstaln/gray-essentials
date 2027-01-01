//! Two local records of what Gray did, folded in from gray-stats and each a
//! part that is off unless switched on.
//!
//! - `observe`: every turn and tool event, as JSON lines in `~/.gray/observe/`.
//! - `stamp`: how long turns and tools took, in `~/.gray/stamps/`, with one
//!   line about the last turn for the model.
//!
//! gray-stats also counted tokens. That was the same code as `/cost` here,
//! writing to the same files, so it is not a part of its own.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::{Value, json};

use crate::parts::Parts;

#[allow(dead_code)]
mod observe;
#[allow(dead_code)]
mod stamp;

static STAMPS: LazyLock<stamp::State> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn result_of(reply: Option<Value>) -> Value {
    reply
        .and_then(|r| r.get("result").cloned())
        .unwrap_or_else(|| json!({}))
}

/// One event. Called in the order events arrive: `stamp` times a tool from its
/// start to its end.
pub fn on_event(params: &Value, parts: &Parts) {
    let note = json!({"method": "event/notify", "params": params});
    if parts.on("observe") {
        let _ = observe::handle_observe(&note, &observe::observe_dir());
    }
    if parts.on("stamp") {
        let _ = stamp::handle_stamp(&note, &STAMPS);
    }
}

pub fn prompt_context(params: &Value) -> Option<String> {
    let req = json!({"id": 1, "method": "prompt/context", "params": params});
    result_of(stamp::handle_stamp(&req, &STAMPS).0)["text"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

pub fn command(name: &str, params: &Value) -> Value {
    let req = json!({"id": 1, "method": "command/run", "params": params});
    result_of(match name {
        "/observe" => observe::handle_observe(&req, &observe::observe_dir()).0,
        _ => stamp::handle_stamp(&req, &STAMPS).0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_reach_their_record() {
        for name in ["/observe", "/stamps"] {
            let params = json!({"name": name, "argv": ["path"], "session": {"id": "none"}});
            assert!(command(name, &params)["text"].is_string(), "{name}");
        }
    }
}
