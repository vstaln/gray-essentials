use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const NO_HOOKS: &str = if cfg!(windows) {
    "core.hooksPath=NUL"
} else {
    "core.hooksPath=/dev/null"
};

pub fn output<I, S>(dir: &Path, args: I) -> Option<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", NO_HOOKS])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .output()
        .ok()
}

pub fn text<I, S>(dir: &Path, args: I) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let out = output(dir, args).ok_or("git is not installed")?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let reason = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if reason.is_empty() {
        format!("git exited with {}", out.status)
    } else {
        reason
    })
}

pub fn top_level(dir: &Path) -> Option<PathBuf> {
    let top = text(dir, ["rev-parse", "--show-toplevel"]).ok()?;
    let top = PathBuf::from(top.trim_end_matches(['\n', '\r']));
    let top = std::fs::canonicalize(&top).unwrap_or(top);
    top.is_dir().then_some(top)
}
