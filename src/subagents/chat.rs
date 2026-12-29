use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::PathBuf;

use super::entries::{collect_entries, menu_order, resolve_entry};
use super::menu::open_card;
use super::supervisor::backend;

const MAX_FILES: usize = 8;

pub fn rooted(cwd: &str, files: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let base = std::env::current_dir()?.join(cwd);
    Ok(files.into_iter().map(|file| base.join(file)).collect())
}

fn file_word(path: &std::path::Path) -> Result<String> {
    let path = path
        .to_str()
        .with_context(|| format!("{} is not a UTF-8 path", path.display()))?;
    if path
        .chars()
        .all(|c| c.is_alphanumeric() || "/\\:._-~+=@".contains(c))
    {
        return Ok(path.to_string());
    }
    let path = if cfg!(windows) {
        format!("/{}", path.replace('\\', "/"))
    } else {
        path.to_string()
    };
    let mut word = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/:._-~".contains(&b) {
            word.push(b as char);
        } else {
            word.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(word)
}

fn with_files(message: &str, files: &[PathBuf]) -> Result<String> {
    if files.is_empty() {
        return Ok(message.to_string());
    }
    anyhow::ensure!(
        files.len() <= MAX_FILES,
        "a message carries at most {MAX_FILES} files"
    );
    let mut text = message.trim_end().to_string();
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str("Attached files:");
    for file in files {
        anyhow::ensure!(file.is_file(), "{} is not a file", file.display());
        text.push('\n');
        text.push_str(&file_word(file)?);
    }
    Ok(text)
}

/// `chat NAME|N 'msg'` — a follow-up into the run's own child session.
/// On a live run it queues (lands between turns); on a finished run the
/// supervisor revives the child session — exactly how opencode resumes a
/// subagent session and how Claude Code messages a background task.
/// Raw `gray -p` workers have no supervisor: there is nothing to queue
/// into, so chat says so instead of steering into the void.
pub fn chat(
    target: &str,
    message: Vec<String>,
    files: &[PathBuf],
    sid: Option<&str>,
) -> Result<Value> {
    let text = with_files(&message.join(" "), files)?;
    let teamed = std::env::var_os("GRAY_SUBAGENTS_RUN").is_some() && !text.trim().is_empty();
    let entries = match teamed {
        true => Vec::new(),
        false => menu_order(collect_entries(true, false)?),
    };
    let entry = resolve_entry(&entries, target).map(|e| {
        (
            e.target.clone(),
            e.row.name.clone(),
            e.status.clone(),
            e.session.clone(),
            e.managed,
        )
    });
    let steer = |rid: &str| {
        let mut args = json!({"run_id": rid, "message": text, "files": !files.is_empty()});
        if let Some(id) = sid.filter(|s| !s.is_empty()) {
            args["session"] = json!({"id": id});
        }
        backend("steer", args, None, None)
    };
    if let Some((rid, name, status, session, managed)) = entry {
        if message.is_empty() && files.is_empty() {
            return Ok(open_card(&name, &status, &session, managed));
        }
        if !managed {
            anyhow::bail!(
                "{name} is a raw gray -p worker — no run record to steer through;                  {} once it exits",
                if session.is_empty() {
                    "its session slug was not captured".to_string()
                } else {
                    format!("/resume {session}")
                }
            );
        }
        return steer(&rid);
    }
    if message.is_empty() && files.is_empty() {
        anyhow::bail!("steer needs a target and a message — steer NAME 'follow-up'");
    }
    steer(target)
}
