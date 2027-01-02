use super::*;

/// Parse YAML-ish frontmatter: file must open with a `---` line and close
/// with `---` or `...`. Returns (name, description) — either may be missing.
pub(super) fn frontmatter(text: &str) -> Option<(Option<String>, Option<String>)> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    if !matches!(lines.next().map(str::trim_end), Some("---")) {
        return None;
    }
    let mut name = None;
    let mut desc = None;
    let mut closed = false;
    for line in lines.take(80) {
        let t = line.trim_end();
        if t == "---" || t == "..." {
            closed = true;
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
            match k.trim() {
                "name" if name.is_none() => name = Some(v),
                "description" if desc.is_none() => desc = Some(v),
                _ => {}
            }
        }
    }
    closed.then_some((name, desc))
}

/// Filesystem-safe skill dir name: lowercase alnum + - _ ., else '-'.
pub(super) fn safe_name(s: &str) -> String {
    let mut n = String::with_capacity(s.len().min(64));
    for c in s.trim().to_lowercase().chars() {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
            c
        } else {
            '-'
        };
        if c == '-' && n.ends_with('-') {
            continue;
        }
        n.push(c);
    }
    n.trim_matches(|c| c == '-' || c == '.' || c == '_')
        .chars()
        .take(64)
        .collect()
}

/// Walk `root` (depth ≤ 5) for dirs containing a SKILL.md with frontmatter.
pub(super) fn find_skill_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 5 || out.len() >= 25 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !e.file_name().to_string_lossy().starts_with('.') {
                    stack.push((p, depth + 1));
                }
            } else if ft.is_file()
                && e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("skill.md")
                && std::fs::read_to_string(&p)
                    .ok()
                    .and_then(|t| frontmatter(&t))
                    .is_some()
            {
                out.push(dir.clone());
            }
        }
    }
    out.sort();
    out
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let ft = e.file_type()?;
        let target = dst.join(e.file_name());
        if ft.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else if ft.is_file() {
            std::fs::copy(e.path(), &target)?;
        }
    }
    Ok(())
}

pub(super) enum Source {
    Npm(String),
    Git {
        url: String,
        subdir: Option<String>,
        hint: Option<String>,
    },
    Raw(String),
}

pub(super) fn classify(source: &str) -> Result<Source, String> {
    let s = source.trim();
    if s.is_empty() {
        return Err("missing required argument: source".into());
    }
    if let Some(rest) = s.strip_prefix("npm:") {
        return Ok(Source::Npm(rest.trim().to_string()));
    }
    if let Some(rest) = s.strip_prefix("raw:") {
        return Ok(Source::Raw(rest.trim().to_string()));
    }
    let s = s
        .strip_prefix("gh:")
        .or_else(|| s.strip_prefix("github:"))
        .unwrap_or(s);
    if s.starts_with("http://") || s.starts_with("https://") {
        let after = s
            .split_once("github.com/")
            .map(|(_, t)| t.trim_end_matches('/').to_string());
        if let Some(rest) = after.as_deref() {
            let parts: Vec<&str> = rest.split('/').collect();
            if parts.len() >= 2 {
                let repo_url = format!(
                    "https://github.com/{}/{}.git",
                    parts[0],
                    parts[1].trim_end_matches(".git")
                );
                if parts.len() > 4 && (parts[2] == "blob" || parts[2] == "tree") {
                    let path = parts[4..].join("/");
                    if parts[2] == "blob" {
                        if !path.to_lowercase().ends_with("skill.md") {
                            return Err(format!(
                                "github blob URL must point at a SKILL.md (got …/{path})"
                            ));
                        }
                        return Ok(Source::Raw(format!(
                            "https://raw.githubusercontent.com/{}/{}/{}/{}",
                            parts[0], parts[1], parts[3], path
                        )));
                    }
                    return Ok(Source::Git {
                        url: repo_url,
                        subdir: Some(path),
                        hint: None,
                    });
                }
                return Ok(Source::Git {
                    url: repo_url,
                    subdir: None,
                    hint: None,
                });
            }
        }
        if s.to_lowercase().ends_with("skill.md") {
            return Ok(Source::Raw(s.to_string()));
        }
        if let Some(rest) = after {
            return Err(format!("github URL needs owner/repo (got …{rest})"));
        }
        return Err(format!(
            "unsupported URL: {s} — expected github.com/owner/repo or a raw SKILL.md URL"
        ));
    }
    if let Some(rest) = s.strip_prefix('@') {
        return Ok(Source::Npm(format!("@{rest}")));
    }
    if s.contains('/') {
        let mut parts = s.splitn(3, '/');
        let owner = parts.next().unwrap_or("");
        let repo_part = parts.next().unwrap_or("");
        if owner.is_empty() || repo_part.is_empty() {
            return Err(format!("github source needs owner/repo (got {s})"));
        }
        let (repo, hint) = match repo_part.split_once('@') {
            Some((r, h)) => (r, Some(h.to_string())),
            None => (repo_part, None),
        };
        let subdir = parts.next().map(str::to_string);
        return Ok(Source::Git {
            url: format!("https://github.com/{owner}/{repo}.git"),
            subdir,
            hint,
        });
    }
    Ok(Source::Npm(s.to_string()))
}

fn fetch_npm(staging: &Path, name: &str) -> Result<(), String> {
    let reg_name = name.replace('/', "%2f");
    let meta = get(&format!("https://registry.npmjs.org/{reg_name}"))?;
    let v: Value = serde_json::from_str(&meta).map_err(|e| format!("npm: bad json: {e}"))?;
    let latest = v["dist-tags"]["latest"]
        .as_str()
        .ok_or_else(|| format!("npm: no dist-tags.latest for {name}"))?;
    let tar = v["versions"][latest]["dist"]["tarball"]
        .as_str()
        .ok_or_else(|| format!("npm: no tarball URL for {name}@{latest}"))?
        .to_string();
    let tgz = staging.join("pack.tgz");
    get_to(&tar, &tgz, MAX_TARBALL)?;
    let out = std::process::Command::new("tar")
        .arg("xzf")
        .arg(&tgz)
        .arg("-C")
        .arg(staging)
        .output()
        .map_err(|e| format!("couldn't run tar: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tar failed on {name}@{latest}: {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .next()
                .unwrap_or("")
        ));
    }
    Ok(())
}

fn fetch_git(staging: &Path, url: &str, subdir: Option<&str>) -> Result<(), String> {
    let dest = staging.join("repo");
    let mut args = vec!["clone", "--depth", "1"];
    if subdir.is_some() {
        args.push("--filter=blob:none");
        args.push("--sparse");
    }
    args.push(url);
    let dest_s = dest.to_string_lossy().to_string();
    args.push(&dest_s);
    run("40", "git", &args)?;
    if let Some(sub) = subdir {
        run(
            NET_SECS,
            "git",
            &["-C", &dest_s, "sparse-checkout", "set", sub],
        )?;
    }
    Ok(())
}

pub(super) fn install_staged_into(
    staging: &Path,
    hint: Option<&str>,
    dest_root: &Path,
) -> Result<Vec<String>, String> {
    let dirs = find_skill_dirs(staging);
    if dirs.is_empty() {
        return Err("no SKILL.md with frontmatter found in that pack".into());
    }
    let dirs: Vec<PathBuf> = match hint {
        Some(h) if dirs.len() > 1 => {
            let hl = h.to_lowercase();
            let narrowed: Vec<PathBuf> = dirs
                .iter()
                .filter(|d| {
                    d.file_name()
                        .map(|n| n.to_string_lossy().to_lowercase() == hl)
                        .unwrap_or(false)
                })
                .cloned()
                .collect();
            if narrowed.is_empty() { dirs } else { narrowed }
        }
        _ => dirs,
    };
    std::fs::create_dir_all(dest_root).map_err(|e| format!("can't create {dest_root:?}: {e}"))?;
    let mut report = Vec::new();
    for dir in dirs.iter().take(20) {
        let md = std::fs::read_dir(dir).ok().and_then(|mut it| {
            it.find_map(|e| {
                let e = e.ok()?;
                e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("skill.md")
                    .then(|| e.path())
            })
        });
        let fm = md
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| frontmatter(&t));
        let raw_name = fm
            .as_ref()
            .and_then(|(n, _)| n.clone())
            .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default();
        let name = safe_name(&raw_name);
        if name.is_empty() {
            report.push(format!("- skipped {}: unusable name", dir.display()));
            continue;
        }
        let dest = dest_root.join(&name);
        if dest.exists() {
            std::fs::remove_dir_all(&dest)
                .map_err(|e| format!("can't replace {}: {e}", dest.display()))?;
        }
        copy_dir(dir, &dest).map_err(|e| format!("copy {} failed: {e}", dir.display()))?;
        let desc = fm.and_then(|(_, d)| d).unwrap_or_default();
        report.push(format!(
            "- {name} → {}{}",
            dest.display(),
            if desc.is_empty() {
                String::new()
            } else {
                format!(" — {}", clip(&desc, 90))
            }
        ));
    }
    Ok(report)
}

pub(super) fn tool_install(args: &Value) -> Result<String, String> {
    let src = classify(args.get("source").and_then(Value::as_str).unwrap_or(""))?;
    let dest_root = skills_dir();
    let staging = dest_root.join(format!(".staging-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("can't stage in ~/.gray/skills: {e}"))?;
    let cleanup = |staging: &Path| {
        let _ = std::fs::remove_dir_all(staging);
    };
    let hint = match &src {
        Source::Git { hint, .. } => hint.clone(),
        _ => None,
    };
    let fetched: Result<(), String> = match &src {
        Source::Npm(name) => fetch_npm(&staging, name),
        Source::Git { url, subdir, .. } => fetch_git(&staging, url, subdir.as_deref()),
        Source::Raw(url) => {
            let dir = staging.join("raw");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            get_to(url, &dir.join("SKILL.md"), 1024 * 1024)
        }
    };
    if let Err(e) = fetched {
        cleanup(&staging);
        return Err(e);
    }
    let report = install_staged_into(&staging, hint.as_deref(), &dest_root);
    cleanup(&staging);
    let lines = report?;
    let mut out = format!("installed {} skill(s):\n", lines.len());
    out.push_str(&lines.join("\n"));
    if out.len() > MAX_OUT {
        let mut end = MAX_OUT;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    Ok(out)
}
