use serde_json::{Value, json};

use crate::paths::gray_home;

fn read_flag() -> Option<bool> {
    let raw = std::fs::read_to_string(gray_home().join("config.json")).ok()?;
    serde_json::from_str::<Value>(&raw).ok()?["show_reasoning"].as_bool()
}

fn write_flag(on: bool) -> Result<(), String> {
    let path = gray_home().join("config.json");
    let mut doc: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}));
    if !doc.is_object() {
        doc = json!({});
    }
    doc["show_reasoning"] = json!(on);
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    crate::paths::write_atomic(&path, &(text + "\n")).map_err(|e| e.to_string())
}

pub fn thinking_command(argv: &[String]) -> Value {
    let target = match argv.first().map(String::as_str) {
        Some("on") | Some("show") => Some(true),
        Some("off") | Some("hide") => Some(false),
        Some("toggle") => Some(!read_flag().unwrap_or(true)),
        None => None,
        Some(other) => {
            return json!({"text": format!("usage: /thinking [on|off|toggle] (got `{other}`)")});
        }
    };
    match target {
        Some(on) => match write_flag(on) {
            Ok(()) => json!({"text": if on {
                "Thinking will be shown after /reload or in a new session"
            } else {
                "Thinking will be hidden after /reload or in a new session"
            }}),
            Err(e) => json!({"text": format!("thinking setting not saved: {e}")}),
        },
        None => json!({"text": if read_flag().unwrap_or(true) {
            "Thinking is shown. Hide it with /thinking off"
        } else {
            "Thinking is hidden. Show it with /thinking on"
        }}),
    }
}
