use std::process::Command;

/// /proc/<pid>/stat fields after the comm: index 1 is ppid, index 19 is the
/// starttime clock tick (the birth check supervisors use).
pub fn proc_stat(pid: u64) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let tail = stat.rsplit_once(") ").map(|(_, t)| t)?;
    let fields: Vec<String> = tail.split_whitespace().map(str::to_owned).collect();
    (fields.first().map(String::as_str) != Some("Z")).then_some(fields)
}

fn ppid_of(pid: u64) -> Option<u64> {
    proc_stat(pid)?.get(1)?.parse().ok()
}

pub fn start_ticks(pid: u64) -> Option<u64> {
    proc_stat(pid)?.get(19)?.parse().ok()
}

pub fn proc_argv(pid: u64) -> Option<Vec<String>> {
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let argv: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    (!argv.is_empty()).then_some(argv)
}

fn exe_basename(argv: &[String]) -> &str {
    argv.first()
        .and_then(|e| std::path::Path::new(e).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
}

/// The task text of a `gray -p` invocation, or None when argv carries no
/// prompt flag (interactive TUI, subcommands, plugin calls).
pub fn gray_p_prompt(argv: &[String]) -> Option<String> {
    if exe_basename(argv) != "gray" {
        return None;
    }
    for (i, arg) in argv.iter().enumerate().skip(1) {
        if arg == "-p" || arg == "--prompt" {
            return Some(argv.get(i + 1).cloned().unwrap_or_default());
        }
        if let Some(v) = arg
            .strip_prefix("--prompt=")
            .or_else(|| arg.strip_prefix("-p="))
        {
            return Some(v.into());
        }
        if arg.len() > 2
            && let Some(v) = arg.strip_prefix("-p")
        {
            return Some(v.into());
        }
    }
    None
}

/// The session's interactive gray process: nearest ancestor that is `gray`
/// without a prompt flag. The widget/command sidecars are spawned by it, so
/// any process sharing it as an ancestor belongs to this session.
pub fn session_root() -> Option<u64> {
    let mut pid = std::process::id() as u64;
    let mut hops = 0;
    while let Some(ppid) = ppid_of(pid) {
        if ppid <= 1 || hops > 64 {
            return None;
        }
        if proc_argv(ppid)
            .is_some_and(|argv| exe_basename(&argv) == "gray" && gray_p_prompt(&argv).is_none())
        {
            return Some(ppid);
        }
        pid = ppid;
        hops += 1;
    }
    None
}

/// Worker processes belong to a session when the session's interactive gray
/// is one of their ancestors — run-all.sh subshells and mcp sidecars both
/// keep that lineage. No root (manual CLI invocation) matches no workers.
pub fn visible_in_session(pid: u64) -> bool {
    let Some(root) = session_root() else {
        return false;
    };
    let mut cur = pid;
    let mut hops = 0;
    while let Some(ppid) = ppid_of(cur) {
        if ppid == root {
            return true;
        }
        if ppid <= 1 || hops > 64 {
            return false;
        }
        cur = ppid;
        hops += 1;
    }
    false
}

/// The session id (slug) a process holds open: `~/.gray/sessions/<id>.open`
/// is flock-held for the session's life, so it shows up under /proc/<pid>/fd.
/// Owning session of a process tree: the exported GRAY_SESSION_ID marker
/// first (the root session the tree belongs to), then the process's own
/// held session via `own_session_of_pid` for pre-env spawns.
pub fn session_of_pid(pid: u64) -> Option<String> {
    env_value(pid, "GRAY_SESSION_ID").or_else(|| own_session_of_pid(pid))
}

/// The session a call acts for, resolved the same way everywhere: the explicit
/// wire session id, then this process's exported GRAY_SESSION_ID (which survives
/// orphaning, e.g. `(gray subagents run ... &)` reparented to init), then the
/// process-tree walk. An exported-but-empty marker means the caller cleared it
/// on purpose — the process is session-less and the walk must not re-attach it.
/// Mirrored by `owner_session` in `mod` — keep them in step.
pub fn owner_session(explicit: Option<&str>) -> Option<String> {
    explicit
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| match std::env::var("GRAY_SESSION_ID") {
            Ok(sid) if !sid.is_empty() => Some(sid),
            Ok(_) => None,
            Err(_) => session_root().and_then(session_of_pid),
        })
}

/// The session id a process holds open itself: `~/.gray/sessions/<id>.open`
/// is flock-held for the session's life, so it shows up under /proc/<pid>/fd.
pub fn own_session_of_pid(pid: u64) -> Option<String> {
    for entry in std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?.flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else {
            continue;
        };
        let in_sessions = target
            .parent()
            .is_some_and(|p| p.file_name().is_some_and(|n| n == "sessions"));
        if !in_sessions {
            continue;
        }
        let Some(name) = target.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let name = name.strip_suffix(" (deleted)").unwrap_or(name);
        if let Some(id) = name
            .strip_suffix(".open")
            .or_else(|| name.strip_suffix(".jsonl"))
            && !id.is_empty()
        {
            return Some(id.to_string());
        }
    }
    None
}

/// One `K=V` from a live process's environment (`/proc/<pid>/environ`).
pub fn env_value(pid: u64, key: &str) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let prefix = format!("{key}=");
    raw.split(|b| *b == 0)
        .filter_map(|kv| std::str::from_utf8(kv).ok())
        .find_map(|kv| kv.strip_prefix(&prefix))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

pub fn now_epoch() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// When a process was born, in epoch seconds (boot time + starttime ticks).
pub fn proc_birth_epoch(pid: u64) -> Option<f64> {
    let btime = std::fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("btime ")?.trim().parse::<f64>().ok())?;
    Some(btime + start_ticks(pid)? as f64 / 100.0)
}

/// Live descendants of root_pid via /proc ppid links. Scanned BEFORE the
/// root is signalled — ppid links die with it, and orphaned plugin
/// sidecars (a worker carries ~a dozen) would otherwise linger.
pub fn descendants_of(root_pid: u64) -> Vec<u64> {
    let mut children: std::collections::HashMap<u64, Vec<u64>> = std::collections::HashMap::new();
    if let Ok(dir) = std::fs::read_dir("/proc") {
        for entry in dir.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u64>() else {
                continue;
            };
            if let Some(ppid) = ppid_of(pid) {
                children.entry(ppid).or_default().push(pid);
            }
        }
    }
    let mut out = Vec::new();
    let mut stack: Vec<u64> = children.get(&root_pid).cloned().unwrap_or_default();
    while let Some(pid) = stack.pop() {
        out.push(pid);
        stack.extend(children.get(&pid).cloned().unwrap_or_default());
    }
    out
}

/// Signal a pid's process group first, the lone pid when it leads no
/// group — the supervisor's kill_tree semantics for unmanaged workers.
#[cfg(unix)]
pub fn signal_proc_or_group(pid: u64, sig: &str) {
    let grouped = Command::new("kill")
        .args([sig, &format!("-{pid}")])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !grouped {
        let _ = Command::new("kill").args([sig, &pid.to_string()]).status();
    }
}

#[cfg(windows)]
pub fn signal_proc_or_group(pid: u64, _sig: &str) {
    let _ = Command::new("taskkill")
        .args(["/F", "/T", "/PID"])
        .arg(pid.to_string())
        .status();
}
