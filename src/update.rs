use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::host::{self, Host};
use crate::paths;

mod clis;
mod prompts;
mod release;

use clis::{Cli, check_cli, installed_version, method_label, update_argv, version_token};
use prompts::{Sidecar, Tty, Up};
use release::{GrayCheck, check_path, gray_check, save_check};
pub use release::{notify, ready_version};

const CHECK_TTL: Duration = Duration::from_secs(20);
const UPDATE_TTL: Duration = Duration::from_secs(600);
const PROVIDER_CLIS: &[&str] = &[
    "claude",
    "codex",
    "opencode",
    "devin",
    "cursor-agent",
    "aider",
];
const RESUME_LABEL: &str = "Continue sessions after restart";

pub struct Out {
    pub ok: bool,
    pub text: String,
}

pub fn run_cmd(argv: &[String], ttl: Duration) -> Out {
    let Some((bin, args)) = argv.split_first() else {
        return Out {
            ok: false,
            text: "empty command".into(),
        };
    };
    let child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1")
        .env("CI", "1")
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            return Out {
                ok: false,
                text: format!("{bin}: {e}"),
            };
        }
    };
    let pipe = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut r) = r {
                let _ = r.read_to_string(&mut s);
            }
            s
        })
    };
    let so = pipe(
        child
            .stdout
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
    );
    let se = pipe(
        child
            .stderr
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
    );
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() > ttl => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(_) => break None,
        }
    };
    let mut text = so.join().unwrap_or_default();
    let err = se.join().unwrap_or_default();
    if !err.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&err);
    }
    match status {
        Some(s) => Out {
            ok: s.success(),
            text,
        },
        None => Out {
            ok: false,
            text: format!("{text}\n(timed out after {}s)", ttl.as_secs()),
        },
    }
}

fn sv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

pub(crate) fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn first_line(s: &str) -> String {
    strip_ansi(s)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

fn plugin_check() -> (Vec<String>, Option<String>) {
    let out = run_cmd(
        &sv(&[&paths::gray_bin(), "plugin", "update", "--check", "all"]),
        CHECK_TTL,
    );
    if !out.ok {
        return (Vec::new(), Some(first_line(&out.text)));
    }
    let rows = strip_ansi(&out.text)
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && *l != "up to date"
                && !l.contains(": skipped")
                && !l.ends_with(": up to date")
        })
        .map(str::to_string)
        .collect();
    (rows, None)
}

fn running_sessions(session: &str) -> Option<usize> {
    let root = paths::gray_home().join("sessions");
    Some(
        std::fs::read_dir(&root)
            .ok()?
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                (path.extension()? == "open").then_some(())?;
                path.file_stem()?.to_str().map(str::to_string)
            })
            .filter(|id| session.is_empty() || id != session)
            .filter(|id| crate::sessions::open(&root, id))
            .count(),
    )
}

fn log_path() -> PathBuf {
    paths::qol_dir()
        .join("logs")
        .join(format!("update-{}.log", paths::now()))
}

fn log(path: &Path, title: &str, out: &Out) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            f,
            "== {title} ({})\n{}\n",
            if out.ok { "ok" } else { "failed" },
            strip_ansi(&out.text).trim_end()
        );
    }
}

pub fn run(host: &Host, session: &str) -> Value {
    run_inner(&Sidecar { host, session })
}

/// `gray-qol update` on a real terminal — no sidecar: plans, asks on
/// stdin, applies via the same subprocesses, and leaves restarting to
/// the user.
pub fn cli() {
    let v = run_inner(&Tty);
    println!("{}", v["text"].as_str().unwrap_or(""));
}

fn run_inner(up: &dyn Up) -> Value {
    let gray = std::thread::spawn(gray_check);
    let plugins = std::thread::spawn(plugin_check);
    let clis: Vec<_> = PROVIDER_CLIS
        .iter()
        .map(|n| std::thread::spawn(move || check_cli(n)))
        .collect();
    let gray = gray.join().unwrap_or(GrayCheck {
        line: String::new(),
        available: false,
        ok: false,
    });
    if gray.ok {
        save_check(&gray);
    }
    let (plugin_rows, plugin_err) = plugins.join().unwrap_or_default();
    let clis: Vec<Cli> = clis
        .into_iter()
        .filter_map(|h| h.join().ok().flatten())
        .collect();
    let sessions = up.sessions();

    let mut lines = Vec::new();
    let mut current = Vec::new();
    if gray.available {
        lines.push(format!("• Gray: {}", gray.line));
    } else if gray.ok {
        current.push("Gray".to_string());
    } else {
        lines.push(format!(
            "• Gray: version check failed ({}), skipped",
            if gray.line.is_empty() {
                "no output"
            } else {
                &gray.line
            }
        ));
    }
    if !plugin_rows.is_empty() {
        lines.push(format!("• plugins: {}", plugin_rows.join("; ")));
    } else if let Some(e) = &plugin_err {
        lines.push(format!("• plugins: check failed ({e}), skipped"));
    } else {
        current.push("plugins".to_string());
    }
    let mut todo: Vec<Cli> = Vec::new();
    for c in &clis {
        let Some(m) = &c.method else {
            lines.push(format!("• {}: no known updater, skipped", c.name));
            continue;
        };
        if c.has_update == Some(false) {
            current.push(c.name.to_string());
            continue;
        }
        let what = match (&c.latest, c.has_update) {
            (Some(l), _) => format!("{} → {l} via {}", c.current, method_label(m)),
            (None, Some(true)) => format!("{} has an update via {}", c.current, method_label(m)),
            _ => format!("{} · checks via {}", c.current, method_label(m)),
        };
        if let Some(why) = &c.blocked {
            lines.push(format!("• {}: {what} — skipped, {why}", c.name));
            continue;
        }
        if c.running {
            lines.push(format!(
                "• {}: {what} — skipped, {} is running",
                c.name, c.name
            ));
            continue;
        }
        lines.push(format!("• {}: {what}", c.name));
        todo.push(c.clone());
    }
    if !current.is_empty() {
        lines.push(format!("• current: {}", current.join(", ")));
    }
    let restart = gray.available || !plugin_rows.is_empty();
    if !restart && todo.is_empty() {
        return json!({"text": format!("everything is up to date\n{}", lines.join("\n"))});
    }
    match sessions {
        Some(n) if restart => lines.push(format!(
            "• {n} running session{} will be interrupted",
            if n == 1 { "" } else { "s" }
        )),
        None if restart => {
            lines.push("• running sessions: unknown (host/sessions unavailable)".into())
        }
        _ => {}
    }
    let mut steps = Vec::new();
    if !todo.is_empty() {
        steps.push("provider CLIs");
    }
    if !plugin_rows.is_empty() {
        steps.push("gray plugin update all");
    }
    if gray.available {
        steps.push("gray update");
    }
    if restart {
        steps.push("restart");
    }
    let question = format!(
        "Update everything?\n{}\n\nOrder: {}",
        lines.join("\n"),
        steps.join(" → ")
    );
    let mut questions = vec![json!({
        "id": "confirm",
        "header": "Update",
        "question": question,
        "options": [
            {"label": "Update", "description": steps.join(" → ")},
            {"label": "Cancel", "description": "change nothing"},
        ],
    })];
    if restart {
        questions.push(json!({
            "id": "resume",
            "header": "Restart",
            "question": "After the restart:",
            "options": [{"label": RESUME_LABEL, "description": "reopen this session where it left off"}],
            "multi": true,
            "default_all": true,
        }));
    }
    let answer = match up.ask(&questions, &lines) {
        Ok(a) => a,
        Err(e) => {
            return json!({"text": format!("/essentials update needs an interactive session ({e}). Pending:\n{}", lines.join("\n"))});
        }
    };
    let yes =
        host::answer_labels(&answer, "confirm").is_some_and(|l| l.iter().any(|s| s == "Update"));
    if !yes {
        return json!({"text": "update cancelled — nothing changed"});
    }
    let resume = host::answer_labels(&answer, "resume")
        .map(|l| l.iter().any(|s| s == RESUME_LABEL))
        .unwrap_or(true);

    let logp = log_path();
    let mut results = Vec::new();
    for c in &todo {
        let Some(m) = &c.method else { continue };
        let out = run_cmd(&update_argv(m), UPDATE_TTL);
        log(&logp, &format!("{} ({})", c.name, method_label(m)), &out);
        let after = installed_version(c);
        let row = if !out.ok {
            format!("✗ {}: failed — {}", c.name, paths::tilde(&logp))
        } else if !after.is_empty() && after != c.current && !c.current.contains(&after) {
            format!("✓ {}: updated {} → {after}", c.name, c.current)
        } else {
            format!("· {}: current ({})", c.name, c.current)
        };
        results.push(row);
    }
    let mut gray_failed = false;
    if !plugin_rows.is_empty() {
        let out = run_cmd(
            &sv(&[&paths::gray_bin(), "plugin", "update", "all"]),
            UPDATE_TTL,
        );
        log(&logp, "gray plugin update all", &out);
        if out.ok {
            for l in strip_ansi(&out.text).lines().map(str::trim) {
                if l.is_empty() || l.contains(": skipped") || l == "up to date" {
                    continue;
                }
                let mark = if l.contains("failed") { "✗" } else { "✓" };
                results.push(format!("{mark} plugin {l}"));
            }
        } else {
            gray_failed = true;
            results.push(format!("✗ plugins: failed — {}", paths::tilde(&logp)));
        }
    }
    if gray.available {
        let out = run_cmd(&sv(&[&paths::gray_bin(), "update"]), UPDATE_TTL);
        log(&logp, "gray update", &out);
        if out.ok {
            let _ = std::fs::remove_file(check_path());
            results.push(match version_token(&gray.line) {
                Some(v) => format!("✓ Gray: updated to {v}"),
                None => "✓ Gray: updated".to_string(),
            });
        } else {
            gray_failed = true;
            results.push(format!("✗ Gray: failed — {}", paths::tilde(&logp)));
        }
    }
    let mut text = results.join("\n");
    if restart && !gray_failed {
        text.push_str(&format!(
            "\n{}",
            if up.restart(true).is_none() {
                "updated".to_string()
            } else if resume {
                "restarting and resuming…".to_string()
            } else {
                "restarting…".to_string()
            }
        ));
        up.say(&text);
        match up.restart(resume) {
            Some(Ok(())) => {}
            Some(Err(e)) => text.push_str(&format!("\n✗ restart: {e} — run /restart")),
            None => text.push_str("\nrestart Gray to run the new build"),
        }
    } else if restart {
        text.push_str("\nnot restarting after a failure; see the log, then /restart");
    }
    json!({"text": text})
}
