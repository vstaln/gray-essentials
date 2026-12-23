use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{copy, handoff, paths, worktree};

pub fn command(params: &Value, cwd: &Path, args: &[String]) -> Value {
    let target = args.join(" ");
    let target = absolute(cwd, target.trim());
    let dir = match std::fs::canonicalize(&target) {
        Ok(dir) if dir.is_dir() => dir,
        _ => return json!({"text": format!("not a directory: {}", paths::tilde(&target))}),
    };
    if std::fs::canonicalize(cwd).is_ok_and(|here| here == dir) {
        return json!({"text": format!("already in {}", paths::tilde(&dir))});
    }
    let id = params["session"]["id"].as_str().unwrap_or("");
    let resume = if handoff::has_turns(id) {
        format!(" -r {id}")
    } else {
        String::new()
    };
    let open = format!("cd {} && gray{resume}", worktree::quoted(&dir));
    let how = if copy::copy_to_clipboard(&open) {
        "quit Gray, then paste this (copied):"
    } else {
        "quit Gray, then run this:"
    };
    json!({"text": format!("{how}\n{open}")})
}

fn absolute(cwd: &Path, target: &str) -> PathBuf {
    if target.is_empty() || target == "~" {
        return paths::home();
    }
    match target
        .strip_prefix("~/")
        .or_else(|| target.strip_prefix("~\\"))
    {
        Some(rest) => paths::home().join(rest),
        None => cwd.join(target),
    }
}
