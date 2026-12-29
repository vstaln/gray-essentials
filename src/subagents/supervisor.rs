use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{route, settings::settings};
use crate::paths;

// Retain the tested Python process supervisor while the UI/CLI is native Rust.
// Embedded source makes the installed executable independent of the source tree.
fn runtime() -> Result<PathBuf> {
    let dir = paths::gray_home().join("subagents/runtime");
    std::fs::create_dir_all(&dir)?;
    let embedded: &[u8] = include_bytes!("mod");
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in embedded {
        digest ^= u64::from(*byte);
        digest = digest.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let runtime = dir.join(format!("supervisor-{digest:016x}.py"));
    if !runtime.exists() {
        paths::write_private(&runtime, embedded)?;
    }
    Ok(runtime)
}

pub fn backend(
    action: &str,
    #[allow(unused_mut)] mut args: Value,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Value> {
    #[cfg(target_os = "linux")]
    if matches!(action, "context" | "notices")
        && std::env::var_os("GRAY_SUBAGENTS_ACTIVE").is_none()
        && let Ok(Some(runs)) = super::pending::context_runs(&args)
    {
        if runs.is_empty() {
            return Ok(json!({"text":""}));
        }
        args["runs"] = json!(runs);
    }
    let cfg = settings(None, None, None, None)?;
    let script = concat!(
        "import sys,json\nns={'__name__':'gray_subagents_backend','__file__':sys.argv[1]}\nexec(compile(open(sys.argv[1],encoding='utf-8').read(),sys.argv[1],'exec'),ns)\nargs=json.load(sys.stdin)\naction=sys.argv[2]\n",
        "if action=='run': result=ns['spawn_jobs'](args,args.get('session') or {'cwd':__import__('os').getcwd()})\n",
        "elif action=='status': result=ns['status_job'](args.get('run_id'),(args.get('session') or {}).get('id',''),bool(args.get('all')))\n",
        "elif action=='view': result=ns['view_transcript'](args.get('run_id'),args.get('lines'),args.get('fetch',True))\n",
        "elif action=='stop': result=ns['stop_job'](args.get('run_id'),(args.get('session') or {}).get('id',''),bool(args.get('global')))\n",
        "elif action=='steer': result=ns['steer_job'](args['run_id'],args['message'],(args.get('session') or {}).get('id',''),bool(args.get('files')))\n",
        "elif action=='set': result=ns['set_run'](args['run_id'],args.get('model'),args.get('effort'),(args.get('session') or {}).get('id',''))\n",
        "elif action=='adopt': result=ns['adopt_runs'](args['source'],args['session']['id'],args.get('before_ms'))\n",
        "elif action=='context': result={'text':ns['completion_notices'](args.get('cwd'),(args.get('session') or {}).get('id',''),True,args.get('runs'))}\n",
        "elif action=='notices': result={'text':ns['completion_notices'](args.get('cwd'),(args.get('session') or {}).get('id',''),False,args.get('runs'))}\n",
        "print(json.dumps(result))\n"
    );
    // ValueError is the supervisor's user-facing refusal ("unknown run",
    // "name reserved"): surface its message, not a Python traceback.
    let script = format!(
        "try:\n{}\nexcept ValueError as e:\n    sys.stderr.write(str(e)+'\\n'); sys.exit(1)\n",
        script
            .lines()
            .map(|l| format!("    {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let runtime = runtime()?;
    let mut cmd = Command::new(python_program());
    // gray-narrow is folded into this binary: default GRAY_NARROW_BIN to
    // ourselves so `run --tools` works without a separate install.
    if !std::env::var_os("GRAY_NARROW_BIN").is_some_and(|bin| Path::new(&bin).is_file())
        && let Ok(me) = std::env::current_exe()
    {
        cmd.env("GRAY_NARROW_BIN", me);
    }
    cmd.arg("-c").arg(&script).arg(&runtime).arg(action);
    if let Some(m) = args["session"]["model"].as_object() {
        if let Some(id) = m
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            cmd.env("GRAY_MODEL", id);
        }
        let pid = m
            .get("provider_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        if pid != std::env::var("GRAY_PROVIDER_ID").ok().as_deref() {
            cmd.env_remove("GRAY_AUTH_REF")
                .env_remove("GRAY_BASE_URL")
                .env_remove("GRAY_CREDENTIAL_SOURCE");
            match pid {
                Some(p) => {
                    cmd.env_remove("GRAY_API_KEY");
                    cmd.envs(route::provider_identity_env(p, &paths::gray_home()));
                }
                None => {
                    cmd.env_remove("GRAY_PROVIDER_ID");
                }
            }
            if pid.is_none()
                && let Some(b) = m
                    .get("base_url")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            {
                cmd.env("GRAY_BASE_URL", b)
                    .env("GRAY_PROVIDER_ID", "")
                    .env("GRAY_AUTH_REF", "")
                    .env("GRAY_CREDENTIAL_SOURCE", "");
            }
        }
    }
    if let Some(cap) = cfg["max_running"].as_u64() {
        cmd.env("GRAY_SUBAGENTS_MAX_RUNNING", cap.to_string());
    }
    if let Some(model) = model.or(cfg["model"].as_str()) {
        cmd.env("GRAY_MODEL", model)
            .env("GRAY_SUBAGENTS_MODEL_CHOSEN", "1");
    } else {
        cmd.env_remove("GRAY_SUBAGENTS_MODEL_CHOSEN");
    }
    if let Some(effort) = effort.or(cfg["effort"].as_str()) {
        cmd.env("GRAY_THINKING_EFFORT", effort);
    }
    if let Some(context) = cfg["context"].as_str() {
        cmd.env("GRAY_COMPACT_AT", context);
    }
    // GRAY_SUBAGENTS_BIN is the explicit override; GRAY_BIN only fills it in
    // when unset, so a caller's chosen binary is never clobbered.
    if std::env::var_os("GRAY_SUBAGENTS_BIN").is_none()
        && let Some(bin) = std::env::var_os("GRAY_BIN")
    {
        cmd.env("GRAY_SUBAGENTS_BIN", bin);
    }
    // Owning-session marker for the whole tree under this call: the
    // supervisor's children inherit os.environ, so GRAY_SESSION_ID here
    // scopes grandchildren to the caller's session without /proc sniffs.
    if let Some(sid) = args["session"]["id"].as_str().filter(|s| !s.is_empty()) {
        cmd.env("GRAY_SESSION_ID", sid);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Python 3 is required for the process supervisor")?;
    child
        .stdin
        .take()
        .context("Python 3 stdin was not piped")?
        .write_all(args.to_string().as_bytes())?;
    let out = child.wait_with_output()?;
    anyhow::ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

pub fn places(args: &[String]) -> Result<Command> {
    let mut cmd = Command::new(python_program());
    cmd.arg(runtime()?).arg("--places").args(args);
    cmd.env("GRAY_HOME", paths::gray_home());
    Ok(cmd)
}

/// Interpreter for the bundled supervisor: `python3` on unix; elsewhere the
/// first of python3/python/py on PATH (Windows has no python3 alias — `py`
/// is the installed launcher), keeping "python3" as the fallback so the
/// spawn error names what it looked for.
fn python_program() -> &'static str {
    if cfg!(unix) {
        return "python3";
    }
    ["python3", "python", "py"]
        .into_iter()
        .find(|name| paths::which(name).is_some())
        .unwrap_or("python3")
}
