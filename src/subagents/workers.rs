use serde_json::{Value, json};

use super::activity::{session_activity, session_model};
use super::procs::{
    descendants_of, env_value, gray_p_prompt, own_session_of_pid, owner_session, proc_argv,
    proc_birth_epoch, proc_stat, signal_proc_or_group, start_ticks, visible_in_session,
};
use super::runs;
use crate::paths;

/// A `gray -p` worker adopted from /proc: everything the row needs plus the
/// identity fields `stop`/`view` resolve names against.
pub struct ForeignWorker {
    pub pid: u64,
    pub name: String,
    pub task: String,
    pub elapsed: f64,
    pub cwd_base: String,
    pub session: Option<String>,
    pub model: String,
    pub activity: String,
}

/// Start window for a running record: the host writes ~/.gray/running/<pid>.json a
/// few seconds after its process is born, so a genuine record's `started` sits
/// just after the process's birth. Anything outside is a stale record whose pid
/// was recycled.
const RECORD_START_WINDOW: std::ops::RangeInclusive<f64> = -5.0..=60.0;

/// Running records keyed by pid, kept only while the pid still belongs to the
/// process that wrote them. A record outlives its process (kill -9 skips the
/// cleanup) and the pid can be recycled to an unrelated process: such a record
/// must neither describe that process nor lend it an owner.
fn current_running_records() -> std::collections::HashMap<u64, Value> {
    let mut out = std::collections::HashMap::new();
    let Ok(dir) = std::fs::read_dir(paths::gray_home().join("running")) else {
        return out;
    };
    for entry in dir.flatten() {
        let Ok(raw) = std::fs::read(entry.path()) else {
            continue;
        };
        let Ok(row) = serde_json::from_slice::<Value>(&raw) else {
            continue;
        };
        let (Some(pid), Some(started)) = (row["pid"].as_u64(), row["started"].as_f64()) else {
            continue;
        };
        let current = proc_birth_epoch(pid)
            .is_some_and(|born| RECORD_START_WINDOW.contains(&(started - born)));
        if current {
            out.insert(pid, row);
        }
    }
    out
}

/// Owner identity of a process: its exported GRAY_SESSION_ID (every supervised
/// child carries its owner's), else the running record's owner, else the
/// record's session. `None` only when the process carries no identity at all.
fn worker_identity(pid: u64, row: Option<&Value>) -> Option<String> {
    env_value(pid, "GRAY_SESSION_ID")
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let row = row?;
            ["owner", "session"]
                .iter()
                .find_map(|k| row[*k].as_str().filter(|s| !s.is_empty()))
                .map(str::to_string)
        })
}

/// Whether a raw worker shows in this viewer's panel. A process with an owner
/// identity is shown only to that owner, never by lineage: an orphaned or
/// recycled process can sit under any tree. Lineage to the viewer's session
/// decides only for a process with no identity at all.
fn adopt_worker(viewer: Option<&str>, identity: Option<&str>, in_lineage: bool) -> bool {
    match identity {
        Some(owner) => viewer == Some(owner),
        None => in_lineage,
    }
}

/// `gray -p` workers no run record owns: mcp `gray_prompt` children and plain
/// scripted fan-outs never register, so the widget adopts them by scanning
/// /proc. Managed children are excluded by pid. Adoption follows the owner
/// (`adopt_worker`); `scoped = false` (`--all`) adopts everything. A worker's
/// name is its GRAY_AGENT_NAME env (set by the spawner — `gray_prompt --name`,
/// scripts), else its session slug (`<id>.open` held by the process), else
/// `worker-<pid>`.
pub fn foreign_scan(managed: &std::collections::HashSet<u64>, scoped: bool) -> Vec<ForeignWorker> {
    let mut workers = Vec::new();
    let Some(uptime) = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
    else {
        return workers;
    };
    let self_pid = std::process::id() as u64;
    let Ok(proc_dir) = std::fs::read_dir("/proc") else {
        return workers;
    };
    let viewer = owner_session(None);
    let records = current_running_records();
    let adopted = |pid: u64, row: Option<&Value>| {
        // Housekeeping workers (memory distiller, etc.) mark themselves
        // GRAY_HIDDEN_WORKER=1: they are plumbing, not subagents, and never
        // show in the panel — not even under --all.
        if env_value(pid, "GRAY_HIDDEN_WORKER").as_deref() == Some("1") {
            return false;
        }
        !scoped || {
            let identity = worker_identity(pid, row);
            let lineage = identity.is_none() && visible_in_session(pid);
            adopt_worker(viewer.as_deref(), identity.as_deref(), lineage)
        }
    };
    for entry in proc_dir.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if pid == self_pid || managed.contains(&pid) {
            continue;
        }
        let Some(argv) = proc_argv(pid) else { continue };
        let Some(prompt) = gray_p_prompt(&argv) else {
            continue;
        };
        if !adopted(pid, records.get(&pid)) {
            continue;
        }
        let task: String = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
        let elapsed = start_ticks(pid)
            .map(|t| (uptime - t as f64 / 100.0).max(0.0))
            .unwrap_or(0.0);
        let cwd_base = std::fs::read_link(entry.path().join("cwd"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "?".into());
        let session = own_session_of_pid(pid);
        let name = env_value(pid, "GRAY_AGENT_NAME")
            .or_else(|| session.clone())
            .unwrap_or_else(|| format!("worker-{pid}"));
        let model = session
            .as_deref()
            .and_then(session_model)
            .unwrap_or_default();
        let activity = session
            .as_deref()
            .and_then(session_activity)
            .unwrap_or_else(|| "starting…".into());
        workers.push(ForeignWorker {
            pid,
            name,
            task,
            elapsed,
            cwd_base,
            session,
            model,
            activity,
        });
    }
    // Self-registered `gray -p` workers: the host writes
    // ~/.gray/running/<pid>.json on startup (removed on exit), so a worker
    // that never went through a spawn tool is discoverable without argv
    // archaeology. Only current records count (see current_running_records).
    for (&pid, row) in &records {
        if pid == self_pid
            || managed.contains(&pid)
            || workers.iter().any(|w| w.pid == pid)
            || !adopted(pid, Some(row))
        {
            continue;
        }
        let session = row["session"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let elapsed = row["started"]
            .as_f64()
            .map(|t| {
                (std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0)
                    - t)
                    .max(0.0)
            })
            .unwrap_or(0.0);
        let cwd_base = row["cwd"]
            .as_str()
            .and_then(|c| c.rsplit('/').next())
            .filter(|s| !s.is_empty())
            .unwrap_or("?")
            .to_string();
        workers.push(ForeignWorker {
            pid,
            name: row["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("worker-{pid}")),
            task: row["task"].as_str().unwrap_or_default().to_string(),
            elapsed,
            cwd_base,
            model: row["model"].as_str().unwrap_or_default().to_string(),
            activity: session
                .as_deref()
                .and_then(session_activity)
                .unwrap_or_else(|| "starting…".into()),
            session,
        });
    }
    workers.sort_by(|a, b| a.elapsed.total_cmp(&b.elapsed));
    workers
}

fn managed_pids() -> std::collections::HashSet<u64> {
    let mut out = std::collections::HashSet::new();
    for job in runs::rows(&runs::dir()).unwrap_or_default() {
        let Some(pid) = job["child_pid"].as_u64() else {
            continue;
        };
        let owned = match job["child_birth"].as_str() {
            Some(birth) => start_ticks(pid).map(|t| t.to_string()).as_deref() == Some(birth),
            None => true,
        };
        if owned {
            out.insert(pid);
        }
    }
    out
}

pub fn foreign_stop(rid: &str) -> Option<Value> {
    let worker = foreign_scan(&managed_pids(), owner_session(None).is_some())
        .into_iter()
        .find(|w| w.name == rid || w.pid.to_string() == rid || w.session.as_deref() == Some(rid))?;
    let mut tree = descendants_of(worker.pid);
    tree.insert(0, worker.pid);
    for pid in &tree {
        signal_proc_or_group(*pid, "-TERM");
    }
    for _ in 0..20 {
        if proc_stat(worker.pid).is_none() {
            return Some(json!({"content": format!("killed worker {}", worker.name)}));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    for pid in &tree {
        signal_proc_or_group(*pid, "-KILL");
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
    Some(json!({"content": if proc_stat(worker.pid).is_none() {
        format!("killed worker {} (SIGKILL)", worker.name)
    } else {
        format!("worker {} did not exit after SIGKILL", worker.name)
    }}))
}
