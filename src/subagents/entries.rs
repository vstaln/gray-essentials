use anyhow::Result;
use serde_json::{Value, json};
use std::path::PathBuf;

use super::activity::{fmt_elapsed, session_activity, transcript};
use super::procs::{now_epoch, owner_session, start_ticks};
use super::runs;
use super::widget::{AgentRow, AgentState, pretty_model, quota_note, state_icon};
use super::workers::foreign_scan;

/// One selectable Agents-menu row: the widget's [`AgentRow`] display plus
/// the identity every verb resolves and the run's own gray session.
pub struct Entry {
    pub row: AgentRow,
    /// What `view`/`stop`/`steer`/`chat`/`open` accept: the run_id for
    /// managed runs; for adopted `gray -p` workers the session slug when
    /// known (foreign_session_id resolves it), else the worker name.
    pub target: String,
    /// The run's own gray session — a real resumable session, the same
    /// model as opencode's child sessions (`parent_id`) and Claude Code's
    /// job sessions. Empty while the child has not reached one, or for
    /// foreign workers holding no `.open` file.
    pub session: String,
    pub host: String,
    /// Registry status verbatim; adopted workers are always "running".
    pub status: String,
    pub owner: String,
    pub parent: String,
    pub model: String,
    pub provider: String,
    pub effort: String,
    /// Registry runs accept steer/chat; raw `gray -p` workers do not.
    pub managed: bool,
    /// Creation time — `last` selects the newest run regardless of the
    /// finished-first display grouping.
    pub created: f64,
}

fn quota_left(reset_at: Option<f64>, now: f64) -> String {
    let Some(reset_at) = reset_at else {
        return String::new();
    };
    let left = (reset_at - now).max(0.0) as u64;
    if left >= 3600 {
        format!("{}h {:02}m", left / 3600, left % 3600 / 60)
    } else {
        format!("{}m", left.div_ceil(60))
    }
}

pub fn collect_entries(include_stale: bool, all: bool) -> Result<Vec<Entry>> {
    let cwd = std::env::current_dir()?;
    let my_sid = owner_session(None);
    let dir = runs::dir();
    let mut managed_pids = std::collections::HashSet::new();
    let mut entries = Vec::new();
    if dir.is_dir() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs_f64();
        let mut jobs = runs::rows(&dir)?;
        jobs.sort_by(|a, b| {
            a["created"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&b["created"].as_f64().unwrap_or(0.0))
                .then_with(|| a["run_id"].as_str().cmp(&b["run_id"].as_str()))
        });
        for job in jobs {
            let status = job["status"].as_str().unwrap_or("lost");
            let host = job["host"]
                .as_str()
                .filter(|h| !h.is_empty())
                .map(|h| job["place"].as_str().unwrap_or(h))
                .unwrap_or("");
            let active = matches!(status, "running" | "stopping" | "waiting");
            // A queued run holds no slot and has no `finished` stamp yet, so it
            // is live for the stale-row filter as well.
            let live = active || status == "queued";
            // Any run whose child is still alive is managed, whatever its status:
            // a stopped or finished run can leave its child running for a while,
            if let Some(pid) = job["child_pid"].as_u64()
                && match job["child_birth"].as_str() {
                    Some(birth) => {
                        start_ticks(pid).map(|t| t.to_string()).as_deref() == Some(birth)
                    }
                    None => true,
                }
            {
                managed_pids.insert(pid);
            }
            let job_sid = job["session_id"].as_str().unwrap_or("");
            let visible = if job_sid.is_empty() {
                my_sid.is_none() && job["cwd"].as_str().map(PathBuf::from).as_ref() == Some(&cwd)
            } else {
                my_sid.as_deref() == Some(job_sid)
                    || my_sid.is_some() && my_sid.as_deref() == job["team"].as_str()
            };
            if !all && !visible {
                continue;
            }
            // The widget fades finished runs quickly; the menu keeps them
            // selectable (that's where `open`/`chat` act on them).
            if !include_stale && !live && now - job["finished"].as_f64().unwrap_or(0.0) > 30.0 {
                continue;
            }
            let state = match status {
                "running" | "stopping" => AgentState::Running {
                    activity: if status == "stopping" {
                        "stopping…".into()
                    } else {
                        // The child's own transcript says `$ ls src`; the
                        // registry only knows the bare tool name. Rows
                        // show the command — the `$ ` prompt marker stays
                        // in the record, not the UI.
                        let a = job["child_session"]
                            .as_str()
                            .filter(|s| !s.is_empty() && host.is_empty())
                            .and_then(session_activity)
                            .unwrap_or_else(|| job["activity"].as_str().unwrap_or("").into());
                        let a = a.strip_prefix("$ ").unwrap_or(&a);
                        if a.is_empty() {
                            "working…".into()
                        } else {
                            a.into()
                        }
                    },
                },
                "waiting" => AgentState::WaitingQuota {
                    reset_in: quota_left(job["quota_reset"].as_f64(), now),
                },
                "queued" => AgentState::Queued,
                "completed" => AgentState::Completed,
                "stopped" => AgentState::Stopped,
                _ => AgentState::Failed {
                    error: job["error"].as_str().unwrap_or(status).into(),
                },
            };
            entries.push(Entry {
                row: AgentRow {
                    name: job["name"]
                        .as_str()
                        .or_else(|| job["run_id"].as_str().and_then(|r| r.get(..8)))
                        .unwrap_or("run")
                        .into(),
                    description: {
                        let t: String = job["task"]
                            .as_str()
                            .unwrap_or("")
                            .chars()
                            .take(160)
                            .collect();
                        if job["task"].as_str().unwrap_or("").chars().count() > 160 {
                            format!("{t}…")
                        } else {
                            t
                        }
                    },
                    stats: fmt_elapsed(
                        (job["finished"].as_f64().unwrap_or(now)
                            - job["created"].as_f64().unwrap_or(now))
                        .max(0.0),
                    ),
                    model: {
                        let mut m = pretty_model(job["model"].as_str().unwrap_or(""));
                        for part in [
                            job["effort"].as_str().unwrap_or("").to_string(),
                            job["context"]
                                .as_str()
                                .filter(|c| !c.is_empty())
                                .map(|c| format!("ctx {c}"))
                                .unwrap_or_default(),
                            Some(host)
                                .filter(|h| !h.is_empty())
                                .map(|h| format!("on {h}"))
                                .unwrap_or_default(),
                        ] {
                            if !part.is_empty() {
                                m.push_str(&format!(" · {part}"));
                            }
                        }
                        m
                    },
                    result: job["result"].as_str().unwrap_or("").into(),
                    state,
                },
                target: job["run_id"].as_str().unwrap_or("").into(),
                session: job["child_session"]
                    .as_str()
                    .filter(|_| host.is_empty())
                    .unwrap_or("")
                    .into(),
                host: host.into(),
                status: status.into(),
                owner: job["session_id"].as_str().unwrap_or("").into(),
                parent: job["parent_run"].as_str().unwrap_or("").into(),
                model: job["model"].as_str().unwrap_or("").into(),
                provider: job["provider_arg"].as_str().unwrap_or("").into(),
                effort: job["effort"].as_str().unwrap_or("").into(),
                managed: true,
                created: job["created"].as_f64().unwrap_or(0.0),
            });
        }
    }
    for w in foreign_scan(&managed_pids, !all) {
        entries.push(Entry {
            target: w.session.clone().unwrap_or_else(|| w.name.clone()),
            session: w.session.clone().unwrap_or_default(),
            host: String::new(),
            status: "running".into(),
            owner: String::new(),
            parent: String::new(),
            model: String::new(),
            provider: String::new(),
            effort: String::new(),
            managed: false,
            created: now_epoch() - w.elapsed,
            row: AgentRow {
                name: w.name,
                description: if w.task.is_empty() {
                    "gray -p".into()
                } else {
                    w.task.chars().take(160).collect()
                },
                model: pretty_model(&w.model),
                result: String::new(),
                stats: format!(
                    "{}{}",
                    fmt_elapsed(w.elapsed),
                    if w.cwd_base.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", w.cwd_base)
                    }
                ),
                state: AgentState::Running {
                    activity: w.activity,
                },
            },
        });
    }
    Ok(entries)
}

/// Display order for the menu and the Agents panel: live work first —
/// running/queued rows you check on — then finished ones; each group
/// newest-first. Menu numbers follow this order.
pub fn menu_order(mut entries: Vec<Entry>) -> Vec<Entry> {
    let live = |e: &Entry| {
        matches!(
            e.row.state,
            AgentState::Running { .. } | AgentState::WaitingQuota { .. } | AgentState::Queued
        )
    };
    entries.sort_by(|a, b| {
        live(b)
            .cmp(&live(a))
            .then(b.created.total_cmp(&a.created))
            .then(b.target.cmp(&a.target))
    });
    entries
}

/// `N` (a menu number), exact name, session slug, run-id prefix, or `last`
/// → the entry. Names win over numbers so a run literally called `2`
/// stays addressable.
pub fn resolve_entry<'a>(entries: &'a [Entry], target: &str) -> Option<&'a Entry> {
    entries
        .iter()
        .find(|e| e.row.name == target)
        .or_else(|| {
            target
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| entries.get(i))
        })
        .or_else(|| {
            entries
                .iter()
                .find(|e| !e.session.is_empty() && e.session == target)
        })
        .or_else(|| {
            entries
                .iter()
                .find(|e| target.len() >= 4 && !e.target.is_empty() && e.target.starts_with(target))
        })
        .or_else(|| {
            (target == "last")
                .then_some(
                    entries
                        .iter()
                        .max_by(|a, b| a.created.total_cmp(&b.created)),
                )
                .flatten()
        })
}

/// A menu number resolves against this session's rows; anything else
/// passes through for the backend's own name/prefix/`last` resolution.
/// (`all`/`mine`/names parse as non-numeric and pass untouched.)
pub fn menu_target(target: &str) -> String {
    if target.parse::<usize>().is_err() {
        return target.to_string();
    }
    let Ok(entries) = collect_entries(true, false) else {
        return target.to_string();
    };
    let entries = menu_order(entries);
    resolve_entry(&entries, target)
        .map(|e| e.target.clone())
        .unwrap_or_else(|| target.to_string())
}

/// JSON rows for the host's agents panel: the same entries the text menu
/// numbers, plus the session/target fields its actions need.
pub fn entries_json(all: bool, running: bool) -> Result<Value> {
    let mut entries = menu_order(collect_entries(true, all)?);
    if running {
        entries.retain(|e| {
            matches!(
                e.status.as_str(),
                "running" | "stopping" | "waiting" | "queued"
            )
        });
    }
    let rows: Vec<Value> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let running = matches!(
                e.row.state,
                AgentState::Running { .. } | AgentState::WaitingQuota { .. }
            );
            let activity = match &e.row.state {
                AgentState::Running { activity } => activity.clone(),
                AgentState::WaitingQuota { reset_in } => quota_note(reset_in),
                _ => String::new(),
            };
            let error = match &e.row.state {
                AgentState::Failed { error } => error.clone(),
                _ => String::new(),
            };
            json!({
                "i": i + 1,
                "name": e.row.name,
                "task": e.row.description,
                "icon": state_icon(&e.row.state),
                "status": e.status,
                "stats": if e.row.model.is_empty() {
                    e.row.stats.clone()
                } else {
                    format!("{} · {}", e.row.stats, e.row.model)
                },
                "activity": activity,
                "session": e.session,
                "owner": e.owner,
                "parent": e.parent,
                "model": e.model,
                "provider": e.provider,
                "effort": e.effort,
                "host": e.host,
                "target": e.target,
                "managed": e.managed,
                "running": running,
                "resumable": session_file(&e.session).is_some(),
                "error": error,
            })
        })
        .collect();
    Ok(json!({"entries": rows}))
}

/// The session file a `open`/`/resume` needs: present once the child has
/// started its first turn, gone only if sessions were pruned.
pub fn session_file(session: &str) -> Option<PathBuf> {
    if session.is_empty() {
        return None;
    }
    let path = transcript(session);
    path.is_file().then_some(path)
}
