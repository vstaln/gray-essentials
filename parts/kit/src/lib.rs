//! What every part folded into `gray-essentials` shares.
//!
//! A part used to be a program of its own. It now runs as
//! `gray-essentials <part> …`, so a part that starts itself again, stores its
//! own path, or hands Gray arguments to call it with has to put its name first.

use std::io;
use std::process::Command;

use serde_json::{Value, json};

/// This program, told to be `part` again.
pub fn again(part: &str) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(part);
    Ok(command)
}

/// Put `part` in front of every argument list in a page declaration or in what
/// a page prints, since Gray adds those to `gray-essentials` and not to the part.
pub fn address(page: &mut Value, part: &str) {
    match page {
        Value::Array(items) => items.iter_mut().for_each(|item| address(item, part)),
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::Array(args)
                        if matches!(key.as_str(), "argv" | "toggle" | "seen" | "terminal")
                            && args.iter().all(Value::is_string) =>
                    {
                        if !args.is_empty() {
                            args.insert(0, json!(part));
                        }
                    }
                    _ => address(value, part),
                }
            }
        }
        _ => {}
    }
}

/// [`address`] for a page that is already text. Text that is no JSON is left alone.
pub fn address_text(page: &str, part: &str) -> String {
    match serde_json::from_str::<Value>(page) {
        Ok(mut value) => {
            address(&mut value, part);
            value.to_string()
        }
        Err(_) => page.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_call_back_in_a_page_names_the_part() {
        let mut page = json!({
            "seen": ["page", "seen"],
            "actions": [{"label": "Setup", "terminal": "gray comms setup"}],
            "sections": [{"rows": [{
                "title": "One", "toggle": ["page", "off"],
                "actions": [{"label": "Drop", "argv": ["page", "drop", "1"]}],
            }]}],
            "live": {"argv": ["live"]},
        });
        address(&mut page, "memory");
        assert_eq!(page["seen"], json!(["memory", "page", "seen"]));
        let row = &page["sections"][0]["rows"][0];
        assert_eq!(row["toggle"], json!(["memory", "page", "off"]));
        assert_eq!(
            row["actions"][0]["argv"],
            json!(["memory", "page", "drop", "1"])
        );
        assert_eq!(page["live"]["argv"], json!(["memory", "live"]));
        assert_eq!(page["actions"][0]["terminal"], "gray comms setup");
    }

    #[test]
    fn text_that_is_no_page_stays_as_it_is() {
        assert_eq!(address_text("no memory yet", "memory"), "no memory yet");
    }
}
