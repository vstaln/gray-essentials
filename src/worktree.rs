use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{copy, fork, git, handoff, paths};

const USAGE: &str = "/worktree [name]      new worktree and branch, with a copy of this chat\n\
/worktree list        worktrees made here\n\
/worktree rm <name>   remove one, keeping its branch";

pub fn command(params: &Value, cwd: &Path, argv: &[String]) -> Value {
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["help"] => Ok(USAGE.to_string()),
        ["list"] => list(cwd),
        ["rm", name] => remove(cwd, name),
        [] => add(params, cwd, None),
        [name] if *name != "rm" => add(params, cwd, Some(name)),
        _ => Ok(USAGE.to_string()),
    };
    json!({"text": result.unwrap_or_else(|e| format!("worktree: {e}"))})
}

fn main_checkout(cwd: &Path) -> Result<PathBuf, String> {
    let listed = git::text(cwd, ["worktree", "list", "--porcelain"])
        .map_err(|_| "not a git repository".to_string())?;
    listed
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("worktree "))
        .map(PathBuf::from)
        .ok_or_else(|| "git listed no checkouts".to_string())
}

fn bucket(cwd: &Path) -> Result<PathBuf, String> {
    let main = main_checkout(cwd)?;
    let name = main
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_string());
    let hash = handoff::fnv1a_hex(&main.to_string_lossy());
    Ok(paths::gray_home()
        .join("worktrees")
        .join(format!("{name}-{}", &hash[..6])))
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn add(params: &Value, cwd: &Path, name: Option<&str>) -> Result<String, String> {
    let top = git::top_level(cwd).ok_or("not a git repository")?;
    let bucket = bucket(cwd)?;
    let branch_exists = |name: &str| {
        let head = format!("refs/heads/{name}");
        git::text(cwd, ["show-ref", "--verify", "--quiet", head.as_str()]).is_ok()
    };
    let name = match name {
        Some(name) if valid(name) => name.to_string(),
        Some(_) => return Err("use letters, digits, '-', '_' or '.' in the name".to_string()),
        None => (1..1000)
            .map(|n| format!("wt-{n}"))
            .find(|n| !bucket.join(n).exists() && !branch_exists(n))
            .ok_or("too many worktrees")?,
    };
    let path = bucket.join(&name);
    if path.exists() {
        return Err(format!("{} already exists", paths::tilde(&path)));
    }
    std::fs::create_dir_all(&bucket).map_err(|e| e.to_string())?;
    let target = path.to_string_lossy().into_owned();
    if branch_exists(&name) {
        git::text(cwd, ["worktree", "add", target.as_str(), name.as_str()])?;
    } else {
        git::text(
            cwd,
            ["worktree", "add", "-b", name.as_str(), target.as_str()],
        )?;
    }

    let here = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let inside = here
        .strip_prefix(&top)
        .ok()
        .filter(|rel| !rel.as_os_str().is_empty())
        .map(|rel| path.join(rel))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| path.clone());
    let id = params["session"]["id"].as_str().unwrap_or("");
    let resume = if handoff::has_turns(id) {
        match fork::copy(id, Some(&inside), &name) {
            Ok(new) => format!(" -r {new}"),
            Err(e) => {
                return Err(format!(
                    "made {} but could not copy this chat: {e}",
                    paths::tilde(&path)
                ));
            }
        }
    } else {
        String::new()
    };
    let open = format!("cd {} && gray{resume}", quoted(&inside));
    let dirty = git::text(cwd, ["status", "--porcelain"]).is_ok_and(|s| !s.trim().is_empty());
    let mut text = format!("worktree {} on branch {name}\n", paths::tilde(&path));
    if dirty {
        text.push_str("it starts from the last commit, without your uncommitted changes\n");
    }
    text.push_str(if copy::copy_to_clipboard(&open) {
        "paste this in another terminal (copied):\n"
    } else {
        "run this in another terminal:\n"
    });
    text.push_str(&open);
    Ok(text)
}

pub fn quoted(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | ':' | '\\'))
    {
        return raw.into_owned();
    }
    format!("'{}'", raw.replace('\'', "'\\''"))
}

fn made(bucket: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(bucket)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join(".git").is_file())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    found.sort();
    found
}

fn list(cwd: &Path) -> Result<String, String> {
    let rows: Vec<String> = made(&bucket(cwd)?)
        .into_iter()
        .map(|(name, path)| {
            let state = match git::text(&path, ["status", "--porcelain"]) {
                Ok(s) if s.trim().is_empty() => "clean".to_string(),
                Ok(s) => format!("{} changed", s.lines().count()),
                Err(_) => "unreadable".to_string(),
            };
            format!("{name}  {state}  {}", paths::tilde(&path))
        })
        .collect();
    Ok(if rows.is_empty() {
        "no worktrees yet".to_string()
    } else {
        rows.join("\n")
    })
}

fn remove(cwd: &Path, name: &str) -> Result<String, String> {
    let (_, path) = made(&bucket(cwd)?)
        .into_iter()
        .find(|(n, _)| n == name)
        .ok_or_else(|| format!("no worktree named {name}"))?;
    let here = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    if here.starts_with(std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
        return Err("you are inside that worktree".to_string());
    }
    let main = main_checkout(cwd)?;
    let target = path.to_string_lossy().into_owned();
    git::text(&main, ["worktree", "remove", target.as_str()])?;
    Ok(format!("removed {name}, its branch is still there"))
}
