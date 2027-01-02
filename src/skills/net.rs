use super::*;

pub(super) fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// GET a URL through curl (20s cap, follow redirects). Returns the body.
pub(super) fn get(url: &str) -> Result<String, String> {
    let out = std::process::Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            NET_SECS,
            "--compressed",
            "-A",
            UA,
            "--",
            url,
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let detail = err.lines().last().map(str::trim).unwrap_or("curl failed");
        return Err(format!("fetch {url}: {detail}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// GET a URL into a file (for tarballs / raw SKILL.md).
pub(super) fn get_to(url: &str, dest: &Path, max_bytes: usize) -> Result<(), String> {
    let out = std::process::Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            NET_SECS,
            "--max-filesize",
            &max_bytes.to_string(),
            "-A",
            UA,
            "-o",
        ])
        .arg(dest)
        .arg("--")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let detail = err.lines().last().map(str::trim).unwrap_or("curl failed");
        return Err(format!("fetch {url}: {detail}"));
    }
    Ok(())
}

/// Run `prog args…` under `timeout <secs>` on Unix (or directly on non-Unix); return stdout on success.
pub(super) fn run(secs: &str, prog: &str, args: &[&str]) -> Result<String, String> {
    #[cfg(unix)]
    let out = std::process::Command::new("timeout")
        .arg(secs)
        .arg(prog)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("TERM", "dumb")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("couldn't run {prog}: {e}"))?;
    #[cfg(not(unix))]
    let out = {
        let _ = secs;
        std::process::Command::new(prog)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("TERM", "dumb")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .output()
            .map_err(|e| format!("couldn't run {prog}: {e}"))?
    };
    if out.status.code() == Some(124) {
        return Err(format!("{prog} timed out after {secs}s"));
    }
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let detail = err.lines().last().map(str::trim).unwrap_or("failed");
        return Err(format!("{prog}: {detail}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub(super) fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c2 in chars.by_ref() {
                    if ('@'..='~').contains(&c2) {
                        break;
                    }
                }
            }
            continue;
        }
        if c != '\x07' {
            out.push(c);
        }
    }
    out
}
