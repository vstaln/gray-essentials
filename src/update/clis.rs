use super::*;

#[derive(Clone)]
pub(super) enum Method {
    Npm(String),
    Brew(String),
    Pipx(String),
    Uv(String),
    SelfUpdate(Vec<String>),
}

#[derive(Clone)]
pub(super) struct Cli {
    pub(super) name: &'static str,
    pub(super) path: PathBuf,
    resolved: PathBuf,
    pub(super) method: Option<Method>,
    pub(super) current: String,
    pub(super) latest: Option<String>,
    pub(super) has_update: Option<bool>,
    pub(super) running: bool,
    pub(super) blocked: Option<String>,
}

fn npm_package(resolved: &Path) -> Option<(String, PathBuf)> {
    let s = resolved.to_string_lossy();
    let idx = s.rfind("/node_modules/")?;
    let rest = &s[idx + "/node_modules/".len()..];
    let mut parts = rest.split('/');
    let first = parts.next()?;
    let pkg = if first.starts_with('@') {
        format!("{first}/{}", parts.next()?)
    } else {
        first.to_string()
    };
    let root = PathBuf::from(format!("{}/node_modules/{pkg}", &s[..idx]));
    Some((pkg, root))
}

fn self_updater(name: &str) -> Option<Vec<String>> {
    Some(match name {
        "claude" => sv(&["claude", "update"]),
        "devin" => sv(&["devin", "update"]),
        "opencode" => sv(&["opencode", "upgrade"]),
        "cursor-agent" => sv(&["cursor-agent", "update"]),
        "aider" => sv(&["aider", "--upgrade"]),
        _ => return None,
    })
}

fn method_for(name: &str, resolved: &Path) -> Option<Method> {
    let s = resolved.to_string_lossy();
    if let Some((pkg, _)) = npm_package(resolved) {
        return Some(Method::Npm(pkg));
    }
    if let Some(i) = s.find("/Cellar/") {
        let formula = s[i + 8..].split('/').next().unwrap_or(name).to_string();
        return Some(Method::Brew(formula));
    }
    if let Some(i) = s.find("/pipx/venvs/") {
        return Some(Method::Pipx(
            s[i + 12..].split('/').next().unwrap_or(name).to_string(),
        ));
    }
    if let Some(i) = s.find("/uv/tools/") {
        return Some(Method::Uv(
            s[i + 10..].split('/').next().unwrap_or(name).to_string(),
        ));
    }
    self_updater(name).map(Method::SelfUpdate)
}

fn proc_running(name: &str, resolved: &Path) -> bool {
    let me = std::process::id().to_string();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return false;
    };
    for e in rd.flatten() {
        let pid = e.file_name().to_string_lossy().to_string();
        if !pid.chars().all(|c| c.is_ascii_digit()) || pid == me {
            continue;
        }
        if std::fs::read_link(e.path().join("exe")).is_ok_and(|x| x == resolved) {
            return true;
        }
        let Ok(cmd) = std::fs::read(e.path().join("cmdline")) else {
            continue;
        };
        let args: Vec<String> = cmd
            .split(|b| *b == 0)
            .take(2)
            .map(|a| String::from_utf8_lossy(a).to_string())
            .collect();
        if args.iter().any(|a| {
            Path::new(a).file_name().is_some_and(|f| f == name) || Path::new(a) == resolved
        }) {
            return true;
        }
    }
    false
}

fn version_of(path: &Path) -> String {
    let out = run_cmd(
        &[path.to_string_lossy().to_string(), "--version".into()],
        Duration::from_secs(8),
    );
    if out.ok {
        first_line(&out.text)
    } else {
        String::new()
    }
}

fn npm_version(resolved: &Path) -> Option<String> {
    let (_, root) = npm_package(resolved)?;
    std::fs::read_to_string(root.join("package.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["version"].as_str().map(str::to_string))
}

#[cfg(unix)]
fn uid() -> Option<u32> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(unix)]
fn writable(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(m) = std::fs::metadata(dir) else {
        return false;
    };
    match uid() {
        Some(0) => true,
        Some(u) if m.uid() == u => m.mode() & 0o200 != 0,
        _ => m.mode() & 0o002 != 0,
    }
}

// Windows has no uid/mode answer to "can I write here" — create a probe.
#[cfg(not(unix))]
fn writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".qol-wtest-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub(super) fn installed_version(c: &Cli) -> String {
    match &c.method {
        Some(Method::Npm(_)) => npm_version(&c.resolved).unwrap_or_else(|| version_of(&c.path)),
        _ => version_of(&c.path),
    }
}

pub(super) fn check_cli(name: &'static str) -> Option<Cli> {
    let path = paths::which(name)?;
    let resolved = std::fs::canonicalize(&path).unwrap_or(path.clone());
    let method = method_for(name, &resolved);
    let mut blocked = None;
    if matches!(method, Some(Method::Npm(_)))
        && let Some((_, root)) = npm_package(&resolved)
        && let Some(parent) = root.parent()
        && !writable(parent)
    {
        blocked = Some(format!(
            "{} is not writable (needs sudo)",
            paths::tilde(parent)
        ));
    }
    let mut cli = Cli {
        name,
        running: proc_running(name, &resolved),
        path,
        resolved,
        method,
        current: String::new(),
        latest: None,
        has_update: None,
        blocked,
    };
    cli.current = installed_version(&cli);
    let current = cli.current.clone();
    let (latest, has_update) = match &cli.method {
        Some(Method::Npm(pkg)) => {
            let out = run_cmd(&sv(&["npm", "view", pkg, "version"]), CHECK_TTL);
            let latest = first_line(&out.text);
            if out.ok && !latest.is_empty() {
                let newer = latest != current;
                (Some(latest), Some(newer))
            } else {
                (None, None)
            }
        }
        Some(Method::Brew(f)) => {
            let out = run_cmd(&sv(&["brew", "outdated", "--quiet", f]), CHECK_TTL);
            (None, out.ok.then(|| !out.text.trim().is_empty()))
        }
        _ => (None, None),
    };
    cli.latest = latest;
    cli.has_update = has_update;
    Some(cli)
}

pub(super) fn method_label(m: &Method) -> String {
    match m {
        Method::Npm(p) => format!("npm {p}"),
        Method::Brew(f) => format!("brew {f}"),
        Method::Pipx(p) => format!("pipx {p}"),
        Method::Uv(p) => format!("uv tool {p}"),
        Method::SelfUpdate(c) => c.join(" "),
    }
}

pub(super) fn update_argv(m: &Method) -> Vec<String> {
    match m {
        Method::Npm(p) => sv(&["npm", "install", "-g", &format!("{p}@latest")]),
        Method::Brew(f) => sv(&["brew", "upgrade", f]),
        Method::Pipx(p) => sv(&["pipx", "upgrade", p]),
        Method::Uv(p) => sv(&["uv", "tool", "upgrade", p]),
        Method::SelfUpdate(c) => c.clone(),
    }
}

pub(super) fn version_token(line: &str) -> Option<String> {
    line.split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .map(|w| w.trim_start_matches('v'))
        .find(|w| {
            w.split('.').count() >= 2
                && w.split('.')
                    .next()
                    .is_some_and(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
        })
        .map(str::to_string)
}
