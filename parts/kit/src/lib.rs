use std::io;
use std::process::Command;

use serde_json::{Value, json};

pub fn again(part: &str) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg(part);
    Ok(command)
}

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

pub fn address_text(page: &str, part: &str) -> String {
    match serde_json::from_str::<Value>(page) {
        Ok(mut value) => {
            address(&mut value, part);
            value.to_string()
        }
        Err(_) => page.to_string(),
    }
}
