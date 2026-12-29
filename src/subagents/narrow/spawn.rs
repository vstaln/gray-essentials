use std::process::Command;

use serde_json::json;

use super::grant::*;
use crate::paths;
use crate::subagents::route;

pub struct Planned {
    pub run_id: String,
    pub env: Vec<(String, String)>,
    pub input: ResolveInput,
    pub out: ResolveOutput,
    pub depth: u32,
    pub max_depth: u32,
}

/// Resolve `request_csv` against this process's grant. `via` labels the
/// ledger event. Err(msg) when the delegation is refused (denied entries,
/// gated without approval, empty result, depth cap, bad ids) — callers
/// propagate the message to the user and do NOT spawn.
pub fn plan(
    request_csv: Option<&str>,
    approve_csv: Option<&str>,
    via: &str,
    cwd: &str,
    run_id: Option<String>,
) -> Result<Planned, String> {
    let (depth, max_depth, malformed) = depth_config();
    if !malformed.is_empty() {
        return Err(format!(
            "refusing to delegate: {} is malformed (non-negative integers only); grant resolution fails closed",
            malformed.join(", ")
        ));
    }
    if depth >= max_depth {
        return Err(format!(
            "refusing to delegate: depth {depth} is at the narrowing bound {max_depth}"
        ));
    }
    let parent = current_grant().unwrap_or_else(|| vec![WILDCARD.to_string()]);
    let requested = match request_csv {
        None => parent.clone(),
        Some(csv) => parse_capability_list(csv)?,
    };
    let approved = match approve_csv {
        Some(csv) => parse_capability_list(csv)?,
        None => Vec::new(),
    };
    let input = ResolveInput {
        requested,
        parent_grant: parent,
        ceiling: None,
        gated: DEFAULT_GATED.iter().map(|s| s.to_string()).collect(),
        approved,
    };
    let out = resolve(&input);
    let run_id = run_id.unwrap_or_else(|| {
        format!(
            "{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        )
    });

    if !out.denied.is_empty() {
        let ev = grant_event(
            via,
            &run_id,
            cwd,
            depth + 1,
            max_depth,
            &input,
            &out,
            "refused",
            "requested capabilities not held by parent",
        );
        let _ = append_ledger(&ev);
        return Err(format!(
            "refused — not held by this session's grant: {}",
            out.denied.join(", ")
        ));
    }
    if !out.gated_blocked.is_empty() {
        let ev = grant_event(
            via,
            &run_id,
            cwd,
            depth + 1,
            max_depth,
            &input,
            &out,
            "refused",
            "gated capabilities not approved",
        );
        let _ = append_ledger(&ev);
        return Err(format!(
            "refused — gated capabilities need explicit approval: {} (pass --approve '{}')",
            out.gated_blocked.join(", "),
            out.gated_blocked.join(",").replace("tool:", "")
        ));
    }
    if out.effective.is_empty() {
        let ev = grant_event(
            via,
            &run_id,
            cwd,
            depth + 1,
            max_depth,
            &input,
            &out,
            "refused",
            "empty effective grant",
        );
        let _ = append_ledger(&ev);
        return Err(
            "refused — the resolved grant is empty (a no-tool child cannot work)".to_string(),
        );
    }
    let grant_value = grant_env_value(&out.effective)?;
    let env = vec![
        (ENV_GRANT.to_string(), grant_value),
        (ENV_DEPTH.to_string(), (depth + 1).to_string()),
        (ENV_MAX_DEPTH.to_string(), max_depth.to_string()),
        (ENV_RUN.to_string(), run_id.clone()),
    ];
    Ok(Planned {
        run_id,
        env,
        input,
        out,
        depth,
        max_depth,
    })
}

pub fn gray_binary() -> String {
    std::env::var("GRAY_SUBAGENTS_BIN").unwrap_or_else(|_| paths::gray_bin())
}

fn child_prompt(task: &str, grant_csv: &str) -> String {
    format!(
        "You are a subagent of a parent Gray session, delegated under a \
         NARROWED TOOL GRANT: {grant_csv}.\n\n\
         # Task\n\n{task}\n\n\
         Tool calls outside your grant are denied and logged; do not try to widen it. \
         Work only on this assignment. Do not spawn more agents. \
         If blocked, report the blocker; do not guess unapproved decisions. \
         Return findings, changed paths, and verification in your final answer."
    )
}

fn spawn_child(
    prompt: &str,
    env: &[(String, String)],
    cwd: &str,
    run_id: &str,
    name: &str,
    route: Option<&route::Route>,
    effort: Option<&str>,
) -> Result<u32, String> {
    let dir = runs_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let log =
        std::fs::File::create(dir.join(format!("{run_id}.log"))).map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let prompt_path = dir.join(format!("{run_id}.prompt"));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&prompt_path).map_err(|e| e.to_string())?;
        f.write_all(prompt.as_bytes()).map_err(|e| e.to_string())?;
    }
    let prompt_in = std::fs::File::open(&prompt_path).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(gray_binary());
    cmd.arg("-p")
        .arg("-")
        .arg("--json")
        .arg("--max-requests")
        .arg(std::env::var("GRAY_SUBAGENTS_MAX_REQUESTS").unwrap_or_else(|_| "256".into()))
        .current_dir(cwd)
        .stdin(std::process::Stdio::from(prompt_in))
        .stdout(std::process::Stdio::from(log))
        .stderr(std::process::Stdio::from(err));
    for (k, v) in env {
        cmd.env(k, v);
    }
    // Matches gray-subagents' child env: marks the session auxiliary and the
    // run detached; GRAY_SUBAGENTS_ACTIVE keeps its own recursion guard working.
    cmd.env_remove("GRAY_SUBAGENTS_RUN")
        .env("GRAY_SUBAGENTS_ACTIVE", "1")
        .env("GRAY_SESSION_ORIGIN", "subagent")
        .env("GRAY_AGENT_NAME", name)
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .env("GRAY_SHOW_REASONING", "0");
    if let Some(route) = route {
        // A routed spec carries the child provider identity env; a stale
        // GRAY_BASE_URL must not override a plugin's declared transport.
        if !route.env.is_empty() {
            cmd.env_remove("GRAY_BASE_URL");
            for (k, v) in &route.env {
                cmd.env(k, v);
            }
        }
        if let Some(provider) = &route.provider {
            cmd.args(["--provider", provider])
                .env_remove("GRAY_BASE_URL")
                .env_remove("GRAY_API_KEY")
                .env("GRAY_PROVIDER_ID", "")
                .env("GRAY_AUTH_REF", "")
                .env("GRAY_CREDENTIAL_SOURCE", "");
        }
        cmd.env("GRAY_MODEL", &route.model);
    }
    if let Some(e) = effort {
        cmd.env("GRAY_THINKING_EFFORT", e);
    }
    // Own process group: the run outlives this spawner like gray-subagents'
    // detached children (start_new_session equivalent for our purposes).
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn()
        .map(|c| c.id())
        .map_err(|e| format!("could not spawn {}: {e}", gray_binary()))
}

fn run_record(run_id: &str, name: &str, task: &str, cwd: &str, grant: &[String], pid: u32) {
    let rec = json!({
        "run_id": run_id, "name": name,
        "task": task, "cwd": cwd, "pid": pid,
        "grant": grant, "status": "running",
        "created": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64()).unwrap_or_default(),
    });
    let _ = std::fs::write(runs_dir().join(format!("{run_id}.json")), rec.to_string());
}

/// Fallback run label: first words of the task slugified, suffixed with a
/// short run-id for uniqueness — "e2e-smoke-7f3a" beats "run-7f3a1b2c".
fn name_from_task(task: &str, run_id: &str) -> String {
    let mut slug = String::new();
    for w in task.split_whitespace() {
        let w: String = w
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let w = w.trim_matches('-');
        if w.is_empty() {
            continue;
        }
        let would = slug.len() + usize::from(!slug.is_empty()) + w.len();
        if would > 24 && !slug.is_empty() {
            break;
        }
        if !slug.is_empty() {
            slug.push('-');
        }
        slug.push_str(&w[..w.len().min(24)]);
    }
    if slug.is_empty() {
        slug = "run".to_string()
    }
    format!("{slug}-{}", &run_id[..4])
}

#[allow(clippy::too_many_arguments)]
pub fn do_run_narrow(
    task: &str,
    tools: Option<&str>,
    name: Option<&str>,
    approve: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    cwd: &str,
    via: &str,
    session: &str,
) -> Result<String, String> {
    let planned = plan(tools, approve, via, cwd, None)?;
    let grant_csv = grant_env_value(&planned.out.effective)?;
    let prompt = child_prompt(task, &grant_csv);
    let name = name
        .map(str::to_string)
        .unwrap_or_else(|| name_from_task(task, &planned.run_id));
    // provider/model specs onto an enabled plugin provider resolve to the bare
    // id plus the provider env the child's connection needs.
    let route = match model {
        Some(m) => Some(
            route::resolve_route(m, &paths::gray_home())
                .map_err(|e| format!("model '{m}': {e}"))?,
        ),
        None => None,
    };
    let arrow = route
        .as_ref()
        .filter(|r| !r.label.is_empty())
        .map(|r| format!(" → {}", r.label))
        .unwrap_or_default();
    // Forward the owning-session marker: the child's own descendants
    // (and foreign_scan adoption) scope back to this session's tree.
    let mut env = planned.env.clone();
    if !session.is_empty() {
        env.push(("GRAY_SESSION_ID".into(), session.into()));
    }
    let pid = spawn_child(
        &prompt,
        &env,
        cwd,
        &planned.run_id,
        &name,
        route.as_ref(),
        effort,
    )?;
    let ev = grant_event(
        via,
        &planned.run_id,
        cwd,
        planned.depth + 1,
        planned.max_depth,
        &planned.input,
        &planned.out,
        "granted",
        "",
    );
    let _ = append_ledger(&ev);
    run_record(
        &planned.run_id,
        &name,
        task,
        cwd,
        &planned.out.effective,
        pid,
    );
    let mut note = String::new();
    if !planned.out.subsumed_by.is_empty() {
        note = format!(
            " (subsumed by parent grant: {})",
            planned.out.subsumed_by.join(", ")
        );
    }
    Ok(format!(
        "Started narrowed run {name} [{}] pid {pid}{arrow} — grant: {grant_csv}{note}. \
         Ledger: {}. Log: {}",
        planned.run_id,
        ledger_path().display(),
        runs_dir().join(format!("{}.log", planned.run_id)).display()
    ))
}
