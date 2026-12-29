use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::io;
use std::path::PathBuf;
use std::process::Stdio;

use super::chat::{chat, rooted};
use super::entries::{entries_json, menu_target};
use super::menu::{menu, open};
use super::procs::owner_session;
use super::settings::{check_context, check_effort, model_for, resolve_model, settings};
use super::supervisor::{backend, places};
use super::widget::widget;
use super::workers::foreign_stop;
use super::{NAME, narrow, panel};

const USAGE_DETAIL: &str = include_str!("usage.md");

#[derive(Parser)]
#[command(
    name = "gray-subagents",
    version,
    about = "Gray subagent plugin: Bash commands and an on-demand agents panel",
    after_help = USAGE_DETAIL
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    #[command(about = "Show or change the default model, effort, context and concurrency")]
    Settings {
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        /// Context ceiling for children, exported as GRAY_COMPACT_AT
        /// ("90k", "300k", "1m", or "auto").
        #[arg(long)]
        context: Option<String>,
        #[arg(long)]
        max_running: Option<u32>,
    },
    #[command(about = "Start a named subagent run")]
    Run {
        #[arg(required = true, num_args = 1..)]
        task: Vec<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        /// Context ceiling for this child (GRAY_COMPACT_AT): "90k", "300k",
        /// "1m", or "auto". Above 200k a Claude model takes its [1m] route.
        #[arg(long)]
        context: Option<String>,
        #[arg(long)]
        name: Option<String>,
        /// Capability allowlist for the child (gray-narrow), e.g.
        /// "read,grep,bash:*". Requires gray-narrow installed; the grant can
        /// only ever shrink a parent's own GRAY_NARROW_GRANT.
        #[arg(long)]
        tools: Option<String>,
        /// Approve gated capabilities for this run (e.g. "tool:bash").
        #[arg(long)]
        approve: Option<String>,
        /// Run the child in its own git worktree — use it when parallel
        /// runs edit the same repository so they cannot collide.
        #[arg(long)]
        isolation: Option<String>,
        /// Working directory for the child, and the repo a worktree is cut
        /// from with --isolation. Defaults to this session's cwd.
        #[arg(long)]
        cwd: Option<String>,
        /// Run the whole child on another computer over ssh: a place from
        /// `gray subagents places`, an ssh alias or user@host, or 'local'. It uses the Gray and sign-ins there, and --cwd is a
        /// folder there (default: the home folder).
        #[arg(long)]
        host: Option<String>,
        /// Phase budget for this run — the task turn plus each steered
        /// follow-up (1-1024, default 32; GRAY_SUBAGENTS_MAX_PHASES overrides).
        #[arg(long)]
        max_phases: Option<u32>,
    },
    #[command(about = "Send a follow-up to a run; a finished run resumes its session")]
    Steer {
        run_id: String,
        #[arg(required_unless_present = "attach", num_args = 1..)]
        message: Vec<String>,
        #[arg(long, value_name = "PATH", help = "Attach a file (repeatable)")]
        attach: Vec<PathBuf>,
    },
    #[command(about = "Change a run's model or effort from its next turn")]
    Set {
        run_id: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
    },
    /// Name the computers runs can be sent to with --host: list, add, remove,
    /// default, check, up and down.
    #[command(disable_help_flag = true)]
    Places {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    #[command(hide = true)]
    Entries {
        /// Include runs from every session, not just this one.
        #[arg(long)]
        all: bool,
        /// Leave out runs that have finished.
        #[arg(long)]
        running: bool,
    },
    #[command(hide = true)]
    Menu,
    #[command(hide = true)]
    Open { target: String },
    #[command(about = "List this session's runs, or show one")]
    Status {
        run_id: Option<String>,
        /// Show every run across all sessions, not just this session's.
        #[arg(long)]
        all: bool,
    },
    /// Print a run or worker's transcript tail (task + tool calls + replies).
    View {
        /// Bare `view` shows the most recent run.
        target: Option<String>,
        #[arg(long, default_value = "40")]
        lines: usize,
    },
    /// Cancel a run by name/id, or bare / `all` for this session's runs.
    /// `--global` stops every running run on this machine, other sessions included.
    Stop {
        run_id: Option<String>,
        /// Stop runs owned by every session, not just this one.
        #[arg(long)]
        global: bool,
    },
    #[command(hide = true)]
    Widget {
        #[arg(long)]
        demo: bool,
        /// Skip the first N agent rows when rendering the band (paging).
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
}

fn execute(action: Action, session: Option<&Value>) -> Result<Value> {
    match action {
        Action::Places { args } => {
            anyhow::ensure!(
                args.first().is_none_or(|a| a != "up"),
                "starting a machine takes minutes: run `gray subagents places up NAME` in a terminal"
            );
            let out = places(&args)?.stdin(Stdio::null()).output()?;
            let text = [out.stdout, out.stderr].concat();
            Ok(json!({"text": String::from_utf8_lossy(&text)}))
        }
        Action::Settings {
            model,
            effort,
            context,
            max_running,
        } => settings(model, max_running, effort, context),
        Action::Run {
            task,
            model,
            effort,
            context,
            name,
            tools,
            approve,
            isolation,
            cwd,
            host,
            max_phases,
        } => {
            let mut args = json!({"task":task.join(" ")});
            if let Some(cwd) = cwd {
                args["cwd"] = json!(cwd);
            }
            if let Some(tools) = tools {
                args["tools"] = json!(tools);
            }
            if let Some(approve) = approve {
                args["approve"] = json!(approve);
            }
            if let Some(isolation) = isolation {
                anyhow::ensure!(isolation == "worktree", "isolation must be 'worktree'");
                args["isolation"] = json!(isolation);
            }
            if let Some(max_phases) = max_phases {
                args["max_phases"] = json!(max_phases);
            }
            if let Some(model) = model {
                args["model"] = json!(model_for(&model, host.as_deref())?);
            }
            if let Some(host) = host {
                args["host"] = json!(host);
            }
            if let Some(effort) = effort {
                args["effort"] = json!(check_effort(&effort)?);
            }
            if let Some(context) = context {
                args["context"] = json!(check_context(&context)?);
            }
            if let Some(name) = name {
                args["name"] = json!(name);
            }
            // Owner: the wire session (its id may be empty), then env, then the
            // process tree. The object always travels so the cwd survives.
            let mut owner = session
                .filter(|s| s.is_object())
                .cloned()
                .unwrap_or_else(|| json!({}));
            if let Some(sid) = owner_session(owner["id"].as_str()) {
                owner["id"] = json!(sid);
            }
            args["session"] = owner;
            backend("run", args, None, None)
        }
        Action::Steer {
            run_id,
            message,
            attach,
        } => {
            let cwd = session.and_then(|s| s["cwd"].as_str()).unwrap_or("");
            chat(&menu_target(&run_id), message, &rooted(cwd, attach)?, None)
        }
        Action::Set {
            run_id,
            model,
            effort,
        } => {
            let mut args = json!({"run_id": menu_target(&run_id)});
            if let Some(model) = model {
                args["model"] = json!(resolve_model(&model)?);
            }
            if let Some(effort) = effort {
                args["effort"] = json!(check_effort(&effort)?);
            }
            let sid = owner_session(session.and_then(|s| s["id"].as_str())).unwrap_or_default();
            args["session"] = json!({"id": sid});
            backend("set", args, None, None)
        }
        Action::Entries { all, running } => entries_json(all, running),
        Action::Menu => menu(),
        Action::Open { target } => open(&target),
        Action::Status {
            run_id: None,
            all: false,
        } => {
            let mut v = menu()?;
            let cwd = std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let notices = backend("notices", json!({"cwd": cwd}), None, None)
                .ok()
                .and_then(|n| n["text"].as_str().map(str::to_owned))
                .unwrap_or_default();
            if !notices.is_empty() {
                let c = v["content"].as_str().unwrap_or_default().to_string();
                v["content"] = json!(format!("{notices}\n\n{c}"));
            }
            Ok(v)
        }
        Action::Status { run_id, all } => backend(
            "status",
            json!({"run_id": run_id.map(|t| menu_target(&t)), "all": all,
                    "session": {"id": owner_session(session.and_then(|s| s["id"].as_str())).unwrap_or_default()}}),
            None,
            None,
        ),
        Action::View { target, lines } => backend(
            "view",
            json!({"run_id": menu_target(target.as_deref().unwrap_or("last")),"lines":lines}),
            None,
            None,
        ),
        Action::Stop { run_id, global } => {
            let rid = run_id
                .map(|t| menu_target(&t))
                .unwrap_or_else(|| "mine".to_string());
            match (rid != "all" && rid != "mine")
                .then(|| foreign_stop(&rid))
                .flatten()
            {
                Some(v) => Ok(v),
                None => {
                    let sid =
                        owner_session(session.and_then(|s| s["id"].as_str())).unwrap_or_default();
                    backend(
                        "stop",
                        json!({"run_id": rid, "global": global, "session": {"id": sid}}),
                        None,
                        None,
                    )
                }
            }
        }
        Action::Widget { demo, offset } => widget(demo, offset),
    }
}

fn present(v: &Value) -> String {
    if let Some(text) = v["content"].as_str() {
        return text.to_string();
    }
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

fn print_out(v: &Value) -> Result<()> {
    use std::io::IsTerminal;
    let plain = v["text"].as_str().or_else(|| v["content"].as_str());
    match plain {
        Some(text) if io::stdout().is_terminal() => println!("{}", text.trim_end()),
        _ => println!("{}", serde_json::to_string_pretty(v)?),
    }
    Ok(())
}

/// `/subagents NAME` and `/subagents 3` select like `open NAME`/`open 3` —
/// the menu's whole point is one-word selection. Applies to the CLI and
/// the sidecar argv alike.
fn preprocess(mut argv: Vec<String>) -> Vec<String> {
    const VERBS: &[&str] = &[
        "settings", "run", "steer", "status", "view", "stop", "widget", "menu", "open", "entries",
        "help", "places", "set",
    ];
    if argv.len() == 2 && !argv[1].starts_with('-') && !VERBS.contains(&argv[1].as_str()) {
        argv.insert(1, "open".to_string());
    }
    argv
}

fn parse(args: &[String]) -> Result<Option<Action>, clap::Error> {
    let argv = std::iter::once("gray-subagents".to_string())
        .chain(args.iter().cloned())
        .collect();
    Cli::try_parse_from(preprocess(argv)).map(|cli| cli.command)
}

fn open_panel() -> Value {
    let text = menu()
        .ok()
        .and_then(|v| v["content"].as_str().map(str::to_string))
        .unwrap_or_default();
    json!({"terminal": [NAME, "panel", "--gray-modal"], "text": text})
}

pub fn command(params: &Value) -> Result<Value> {
    let args: Vec<String> = params["argv"]
        .as_array()
        .context("command argv must be an array")?
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let action = match parse(&args) {
        // Usage/help is an answer, not a crash: the host
        // shows `error` replies as a failed command.
        Err(e) => return Ok(json!({"text": e.render().to_string()})),
        Ok(action) => action,
    };
    match action {
        // Bare `settings` in the TUI opens the host's
        // settings pop-out; flagged stays a text set.
        None
        | Some(Action::Settings {
            model: None,
            effort: None,
            context: None,
            max_running: None,
        }) => Ok(open_panel()),
        Some(action) => {
            let done = execute(action, params.get("session"))?;
            Ok(json!({"text": present(&done)}))
        }
    }
}

fn run_action(args: &[String]) -> Result<i32> {
    let action = match parse(args) {
        Ok(action) => action.unwrap_or(Action::Menu),
        // `gray subagents view` from the composer runs this argv path: a
        // usage slip must print usage, not exit 2 and read as a crash.
        Err(e) => {
            print_out(&json!({"text": e.render().to_string()}))?;
            return Ok(0);
        }
    };
    if let Action::Places { args } = &action {
        return Ok(places(args)?.status()?.code().unwrap_or(1));
    }
    print_out(&execute(action, None)?)?;
    Ok(0)
}

pub fn run_narrow(args: &[String]) -> i32 {
    match narrow::narrow_cli(args.to_vec()) {
        Ok(said) => {
            println!("{said}");
            0
        }
        Err(why) => {
            eprintln!("{why}");
            2
        }
    }
}

pub fn run(args: &[String]) -> i32 {
    let ran = match args.first().map(String::as_str) {
        Some("panel") => panel::run().map(|()| 0),
        Some("narrow") => return run_narrow(&args[1..]),
        Some("plan") => return run_narrow(args),
        _ => run_action(args),
    };
    ran.unwrap_or_else(|e| {
        eprintln!("Error: {e:?}");
        1
    })
}
