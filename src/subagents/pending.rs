use anyhow::Result;
use serde_json::Value;

use super::procs::{now_epoch, owner_session, start_ticks};
use super::runs;
use crate::paths;

#[cfg(target_os = "linux")]
pub fn context_runs(args: &Value) -> Result<Option<Vec<String>>> {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Index {
        modified: std::time::SystemTime,
        active: bool,
        sessions: std::collections::BTreeSet<String>,
    }
    let Some(sid) = owner_session(args["session"]["id"].as_str()) else {
        return Ok(None);
    };
    let root = paths::gray_home().join("subagents");
    let dir = runs::dir();
    if !dir.is_dir() {
        return Ok(Some(Vec::new()));
    }
    let lock = std::fs::File::open(dir.join(".lock"))?;
    lock.lock_shared()?;
    let modified = dir.metadata()?.modified()?;
    let path = root.join("context-index-v1.json");
    let known = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
        .filter(|index| index.modified == modified);
    if known
        .as_ref()
        .is_some_and(|index| !index.active && !index.sessions.contains(&sid))
    {
        return Ok(Some(Vec::new()));
    }
    let mut index = Index {
        modified,
        active: false,
        sessions: Default::default(),
    };
    let now = now_epoch();
    let mut runs = Vec::new();
    let (mut mine, mut queued, mut orphaned) = (false, false, false);
    for job in runs::rows(&dir)? {
        let status = job["status"].as_str().unwrap_or("lost");
        let owner = job["session_id"].as_str().unwrap_or("");
        let active = matches!(status, "running" | "waiting" | "stopping");
        let live = active || status == "queued";
        index.active |= live;
        queued |= status == "queued";
        orphaned |= active
            && job["supervisor_birth"].as_str().is_some_and(|birth| {
                let pid = job["supervisor_pid"].as_u64().unwrap_or(0);
                start_ticks(pid).map(|t| t.to_string()).as_deref() != Some(birth)
            });
        let told = !live
            && job["noticed"] == true
            && (job["name"].is_null()
                || job["finished"]
                    .as_f64()
                    .is_some_and(|t| t != 0.0 && now - t > 86400.0));
        if !live && !told {
            index.sessions.insert(owner.to_string());
        }
        let wanted = !told && owner == sid;
        mine |= wanted;
        if (live || wanted)
            && let Some(rid) = job["run_id"].as_str()
        {
            runs.push(rid.to_string());
        }
    }
    if known.is_none() {
        paths::write_private(&path, &serde_json::to_vec(&index)?)?;
    }
    if queued {
        return Ok(None);
    }
    if !mine && !orphaned {
        runs.clear();
    }
    Ok(Some(runs))
}
