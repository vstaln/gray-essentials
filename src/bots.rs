use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::{host::Host, paths};

const AGAIN: u64 = 24 * 60 * 60;

pub fn keep(host: &Host) {
    let home = paths::gray_home();
    let tried = paths::qol_dir().join("bots-tried");
    let last = std::fs::read_to_string(&tried)
        .ok()
        .and_then(|at| at.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if !wanted(&home) || paths::now() < last + AGAIN {
        return;
    }
    let _ = paths::write_atomic(&tried, &paths::now().to_string());
    let installed = Command::new(paths::gray_bin())
        .args(["plugin", "install", "bots"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if installed {
        host.say("Your bots moved from the MCP plugin to a Bots plugin, which is installed now.");
    }
}

fn read(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn wanted(home: &Path) -> bool {
    let bots = read(&home.join("bots/bots.json"));
    let some = bots["bots"].as_object().is_some_and(|all| !all.is_empty())
        || std::fs::read_dir(home.join("mybots")).is_ok_and(|mut all| all.next().is_some());
    some && read(&home.join("plugins/lock.json"))["plugins"]["bots"].is_null()
}
