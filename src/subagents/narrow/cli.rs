use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use super::grant::*;
use super::spawn::{do_run_narrow, plan};

const USAGE: &str = "\
gray-narrow — capability narrowing for delegated children.

  gray narrow run [--tools CSV] [--approve CSV] 'task'
  gray narrow plan --request 'read,grep,bash:*'   (integration seam)
  gray narrow grants | status | ledger [--lines N]
  /narrow grants|ledger|help                     (in-session)

Grants only ever narrow: a child can never exceed its parent's set. Tool
patterns: 'read' = tool read, 'bash:git*' = bash calls whose command starts
'git', '*' = everything.";

#[derive(Parser)]
#[command(
    name = "gray-narrow",
    version,
    about = "capability narrowing for delegated gray children",
    disable_help_subcommand = true
)]
struct NarrowCli {
    #[command(subcommand)]
    command: Option<NarrowCmd>,
}

#[derive(Subcommand)]
enum NarrowCmd {
    /// Spawn a detached `gray -p` child under a narrowed grant.
    Run {
        #[arg(required = true, num_args = 1..)]
        task: Vec<String>,
        /// Comma-separated allowlist: read,grep,bash:git*,*
        #[arg(long)]
        tools: Option<String>,
        #[arg(long)]
        name: Option<String>,
        /// Approve gated capabilities (e.g. 'tool:bash')
        #[arg(long)]
        approve: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        /// Working directory for the child (default: cwd)
        #[arg(long)]
        cwd: Option<String>,
    },
    /// Resolve a request against this process's grant; print the child env as
    /// JSON and append the grant event to the ledger. The integration seam:
    /// gray-subagents calls this before spawning a `gray -p` run.
    Plan {
        /// Requested capabilities CSV; omit to inherit the full grant.
        #[arg(long)]
        request: Option<String>,
        #[arg(long)]
        approve: Option<String>,
        /// Label for the ledger's `via` field (e.g. subagents)
        #[arg(long, default_value = "plan")]
        via: String,
        /// Run id to record (default: generated)
        #[arg(long)]
        run_id: Option<String>,
    },
    /// Show this process's grant and delegation depth.
    Grants,
    /// List narrow-spawned runs under this GRAY_HOME.
    Status,
    /// Tail the narrowing ledger.
    Ledger {
        #[arg(long, default_value = "20")]
        lines: usize,
    },
    Help,
}

fn do_plan_narrow(args: NarrowPlanArgs) -> Result<Value, String> {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let planned = plan(
        args.request.as_deref(),
        args.approve.as_deref(),
        &args.via,
        &cwd,
        args.run_id,
    )?;
    let ev = grant_event(
        &args.via,
        &planned.run_id,
        &cwd,
        planned.depth + 1,
        planned.max_depth,
        &planned.input,
        &planned.out,
        "granted",
        "",
    );
    let _ = append_ledger(&ev);
    let env: serde_json::Map<String, Value> = planned
        .env
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    Ok(json!({
        "run_id": planned.run_id,
        "env": env,
        "effective": planned.out.effective,
        "denied": planned.out.denied,
        "clipped": planned.out.clipped,
        "gated_blocked": planned.out.gated_blocked,
        "subsumed_by": planned.out.subsumed_by,
        "depth": planned.depth + 1,
        "max_depth": planned.max_depth,
        "ledger": ledger_path().to_string_lossy(),
    }))
}

struct NarrowPlanArgs {
    request: Option<String>,
    approve: Option<String>,
    via: String,
    run_id: Option<String>,
}

fn do_grants_narrow() -> String {
    let (depth, max, malformed) = depth_config();
    let grant = current_grant()
        .map(|g| {
            if g.is_empty() {
                "(empty — denies everything)".into()
            } else {
                g.join(", ")
            }
        })
        .unwrap_or_else(|| "(ungoverned — no GRAY_NARROW_GRANT; all tools allowed)".into());
    let mut s = format!(
        "grant: {grant}\ndepth: {depth}/{max}\nledger: {}",
        ledger_path().display()
    );
    if !malformed.is_empty() {
        s.push_str(&format!(
            "\nWARNING: malformed depth env(s): {} — delegation is refused",
            malformed.join(", ")
        ));
    }
    s
}

/// Stored-pid liveness for the `status` table: /proc on unix (macOS has
/// none, so rows read "no" there), OpenProcess on Windows.
fn pid_alive(pid: u64) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        std::path::PathBuf::from(format!("/proc/{pid}")).exists()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
            if h.is_null() {
                return false;
            }
            CloseHandle(h);
            true
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn do_status_narrow() -> String {
    let mut rows = vec!["run_id     name                 pid      alive  grant".to_string()];
    let mut found = false;
    if let Ok(rd) = std::fs::read_dir(runs_dir()) {
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
        {
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let Ok(rec) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            found = true;
            let pid = rec["pid"].as_u64().unwrap_or(0);
            let alive = pid_alive(pid);
            rows.push(format!(
                "{:<10} {:<20} {:<8} {:<5} {}",
                &rec["run_id"].as_str().unwrap_or("")
                    [..8.min(rec["run_id"].as_str().unwrap_or("").len())],
                rec["name"].as_str().unwrap_or(""),
                pid,
                if alive { "yes" } else { "no" },
                rec["grant"]
                    .as_array()
                    .map(|a| a
                        .iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(","))
                    .unwrap_or_default()
            ));
        }
    }
    if !found {
        rows.push("no narrow runs recorded".into());
    }
    rows.join("\n")
}

fn do_ledger_narrow(lines: usize) -> String {
    let path = ledger_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let all: Vec<&str> = text.lines().collect();
            let start = all.len().saturating_sub(lines);
            all[start..].join("\n")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            format!("no ledger yet ({})", path.display())
        }
        Err(e) => format!("cannot read {}: {e}", path.display()),
    }
}

/// In-process `gray narrow …` — `args` are the user's argv (no binary name,
/// no "narrow").
pub fn narrow_cli(args: Vec<String>) -> Result<String, String> {
    let argv: Vec<String> = std::iter::once("narrow".to_string()).chain(args).collect();
    let cli = NarrowCli::parse_from(&argv);
    let default_cwd = || {
        std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".into())
    };
    match cli.command.unwrap_or(NarrowCmd::Help) {
        NarrowCmd::Run {
            task,
            tools,
            name,
            approve,
            model,
            effort,
            cwd,
        } => do_run_narrow(
            &task.join(" "),
            tools.as_deref(),
            name.as_deref(),
            approve.as_deref(),
            model.as_deref(),
            effort.as_deref(),
            &cwd.unwrap_or_else(default_cwd),
            "narrow-run",
            &std::env::var("GRAY_SESSION_ID").unwrap_or_default(),
        ),
        NarrowCmd::Plan {
            request,
            approve,
            via,
            run_id,
        } => do_plan_narrow(NarrowPlanArgs {
            request,
            approve,
            via,
            run_id,
        })
        .map(|v| serde_json::to_string_pretty(&v).unwrap_or_default()),
        NarrowCmd::Grants => Ok(do_grants_narrow()),
        NarrowCmd::Status => Ok(do_status_narrow()),
        NarrowCmd::Ledger { lines } => Ok(do_ledger_narrow(lines)),
        NarrowCmd::Help => Ok(USAGE.to_string()),
    }
}
