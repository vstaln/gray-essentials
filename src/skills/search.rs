use super::*;

struct Row {
    pub(super) name: String,
    pub(super) source: &'static str,
    pub(super) desc: String,
}

fn search_npm(query: &str) -> Result<Vec<Row>, String> {
    let text = if query.is_empty() {
        "keywords:agent-skills".to_string()
    } else {
        format!("keywords:agent-skills {query}")
    };
    let url = format!(
        "https://registry.npmjs.org/-/v1/search?text={}&size={PER_SOURCE}",
        url_encode(&text)
    );
    let body = get(&url)?;
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("npm: bad json: {e}"))?;
    let mut rows = Vec::new();
    for o in v["objects"].as_array().into_iter().flatten() {
        let p = &o["package"];
        let name = p["name"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let ver = p["version"].as_str().unwrap_or("");
        let desc = p["description"].as_str().unwrap_or("");
        rows.push(Row {
            name: format!("{name}@{ver}"),
            source: "npm",
            desc: clip(desc, 110),
        });
        if rows.len() >= PER_SOURCE {
            break;
        }
    }
    Ok(rows)
}

fn search_github(query: &str) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    let mut errs = Vec::new();
    let q = if query.is_empty() {
        "agent skills"
    } else {
        query
    };
    match run(
        NET_SECS,
        "gh",
        &[
            "search",
            "repos",
            &format!("{q} topic:agent-skills"),
            "--json",
            "fullName,description",
            "--limit",
            "6",
        ],
    )
    .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| format!("bad json: {e}")))
    {
        Ok(v) => {
            for r in v.as_array().into_iter().flatten() {
                let name = r["fullName"].as_str().unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                rows.push(Row {
                    name,
                    source: "github",
                    desc: clip(r["description"].as_str().unwrap_or(""), 110),
                });
            }
        }
        Err(e) => errs.push(format!("repos {e}")),
    }
    match run(
        NET_SECS,
        "gh",
        &[
            "search",
            "code",
            &format!("{q} path:SKILL.md"),
            "--json",
            "repository,path",
            "--limit",
            "6",
        ],
    )
    .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| format!("bad json: {e}")))
    {
        Ok(v) => {
            for r in v.as_array().into_iter().flatten() {
                let repo = r["repository"]["nameWithOwner"].as_str().unwrap_or("");
                let path = r["path"].as_str().unwrap_or("");
                if repo.is_empty() {
                    continue;
                }
                let dir = Path::new(path)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                let name = if dir.is_empty() || dir == "." {
                    repo.to_string()
                } else {
                    format!("{repo}/{dir}")
                };
                rows.push(Row {
                    name,
                    source: "github-code",
                    desc: format!("SKILL.md at {path}"),
                });
            }
        }
        Err(e) => errs.push(format!("code {e}")),
    }
    if rows.is_empty() && !errs.is_empty() {
        return Err(errs.join("; "));
    }
    Ok(rows)
}

fn search_cli(query: &str) -> Vec<Row> {
    let Ok(raw) = run(CLI_SECS, "npx", &["-y", "skills", "search", query]) else {
        return Vec::new();
    };
    let clean = strip_ansi(&raw);
    let mut rows: Vec<Row> = Vec::new();
    for line in clean.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('└') {
            if let Some(last) = rows.last_mut() {
                last.desc = clip(rest.trim(), 110);
            }
            continue;
        }
        let mut it = t.split_whitespace();
        let Some(name) = it.next() else { continue };
        if !(name.contains('/') && name.contains('@')) {
            continue;
        }
        rows.push(Row {
            name: name.to_string(),
            source: "cli",
            desc: clip(&it.collect::<Vec<_>>().join(" "), 110),
        });
        if rows.len() >= PER_SOURCE {
            break;
        }
    }
    rows
}

pub(super) fn tool_search(args: &Value) -> Result<String, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if query.is_empty() {
        return Err("missing required argument: query".into());
    }
    let source = args
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("all")
        .to_lowercase();
    if !matches!(source.as_str(), "all" | "npm" | "github" | "cli") {
        return Err(format!("unknown source: {source} — all|npm|github|cli"));
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    if matches!(source.as_str(), "all" | "npm") {
        match search_npm(&query) {
            Ok(r) => rows.extend(r),
            Err(e) => notes.push(format!("npm failed: {e}")),
        }
    }
    if matches!(source.as_str(), "all" | "github") {
        match search_github(&query) {
            Ok(r) => rows.extend(r),
            Err(e) => notes.push(format!("github failed: {e}")),
        }
    }
    if matches!(source.as_str(), "all" | "cli") {
        rows.extend(search_cli(&query));
    }
    let mut out = format!("skills search “{query}” — {} hit(s)\n", rows.len());
    for r in &rows {
        out.push_str(&format!("- {} [{}]", r.name, r.source));
        if !r.desc.is_empty() {
            out.push_str(&format!(" — {}", r.desc));
        }
        out.push('\n');
    }
    for n in &notes {
        out.push_str(&format!("(note: {n})\n"));
    }
    if !rows.is_empty() {
        out.push_str("install one: skills_install {source: \"<name from a row>\"}");
    } else if notes.is_empty() {
        out.push_str("no hits — try broader terms or source: \"npm\"|\"github\"|\"cli\"");
    }
    if out.len() > MAX_OUT {
        let mut end = MAX_OUT;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    Ok(out)
}
