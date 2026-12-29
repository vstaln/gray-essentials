use anyhow::Result;
use serde_json::{Value, json};

use super::entries::{collect_entries, menu_order, resolve_entry, session_file};
use super::supervisor::backend;
use super::widget::{AgentRow, AgentState, render_menu};

/// The interactive `/subagents` menu: same flat voice as the widget, each
/// row numbered so one word selects it. Session-scoped like the widget.
pub fn menu() -> Result<Value> {
    let entries = menu_order(collect_entries(true, false)?);
    if entries.is_empty() {
        return Ok(json!({"content": "  no runs yet — gray subagents run 'task' to start one"}));
    }
    let running = entries
        .iter()
        .filter(|e| {
            matches!(
                e.row.state,
                AgentState::Running { .. } | AgentState::WaitingQuota { .. }
            )
        })
        .count();
    let rows: Vec<AgentRow> = entries.iter().map(|e| e.row.clone()).collect();
    let mut text = render_menu(&rows);
    text.push_str(&format!(
        "\n  N|NAME open · view N · steer N '…'{}",
        if running > 0 { " · stop N|all" } else { "" }
    ));
    Ok(json!({"content": text}))
}

/// The `open` card: what the run is doing and the one next action. Running
/// runs steer (their session is lock-held — `/resume` refuses); finished
/// runs carry a real resumable session — the opencode/CC child-session
/// model — so the card hands over `/resume <sid>` verbatim.
pub fn open_card(name: &str, status: &str, session: &str, managed: bool) -> Value {
    let head = format!("⬢ {name} — {status}");
    let mut hints: Vec<String> = Vec::new();
    if matches!(status, "running" | "stopping" | "queued") {
        if managed {
            hints.push(format!("steer {name} '…' · view {name} · stop {name}"));
        } else {
            hints.push(format!("view {name} — transcript · stop {name}"));
        }
        if !session.is_empty() {
            hints.push(format!("/resume {session} — refuses while the run is live"));
        }
    } else if session_file(session).is_some() {
        hints.push(format!("/resume {session} · steer {name} '…' continues it"));
    } else {
        hints.push(format!(
            "view {name} — transcript tail{}",
            if !session.is_empty() {
                " · session file is gone"
            } else {
                ""
            }
        ));
    }
    let body = hints
        .iter()
        .map(|h| format!("  {h}"))
        .collect::<Vec<_>>()
        .join("\n");
    json!({"content": format!("{head}\n{body}")})
}

/// `open NAME|N|SLUG`: first this session's menu rows; then a bare session
/// slug; then any managed run in the registry (another session's runs are
/// still enterable — they are sessions too).
pub fn open(target: &str) -> Result<Value> {
    let entries = menu_order(collect_entries(true, false)?);
    if let Some(entry) = resolve_entry(&entries, target) {
        return Ok(open_card(
            &entry.row.name,
            &entry.status,
            &entry.session,
            entry.managed,
        ));
    }
    if session_file(target).is_some() {
        return Ok(
            json!({"content": format!("⬢ {target}\n  /resume {target} — opens that session")}),
        );
    }
    let detail = backend("status", json!({"run_id": target}), None, None)?;
    let name = detail["name"]
        .as_str()
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| target.to_string());
    Ok(open_card(
        &name,
        detail["status"].as_str().unwrap_or("lost"),
        detail["child_session"]
            .as_str()
            .filter(|_| detail["host"].is_null())
            .unwrap_or(""),
        true,
    ))
}
