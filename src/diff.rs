use std::path::Path;

use serde_json::{Value, json};

use crate::git;

const MAX_LINES: usize = 2000;
const MAX_FILES: usize = 100;
const WIDTH: usize = 84;
const TABS_WIDTH: usize = 78;
const MAX_UNTRACKED: usize = 200;
const SAFE: &[&str] = &["--no-ext-diff", "--no-textconv", "--no-color"];
const EMPTY_FILE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

pub fn command(cwd: &Path, argv: &[String]) -> Value {
    let Some(top) = git::top_level(cwd) else {
        return json!({"text": "not a git repository"});
    };
    match collect(cwd, &top, argv) {
        Ok(None) => json!({"text": "no changes"}),
        Ok(Some(body)) => panel(&body),
        Err(e) => json!({"text": format!("could not read the diff: {e}")}),
    }
}

fn panel(body: &str) -> Value {
    let mut files: Vec<File> = Vec::new();
    for line in body.lines() {
        if line.starts_with("diff --git ") {
            files.push(File::default());
        }
        if let Some(file) = files.last_mut() {
            file.push(line);
        }
    }
    let (added, removed) = files
        .iter()
        .fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
    let noun = if files.len() == 1 { "file" } else { "files" };
    let title = format!("{} {noun} changed +{added} -{removed}", files.len());
    let hidden = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    let tabs_width: usize = files.iter().map(|f| f.name().chars().count() + 4).sum();
    let mut pages: Vec<Value> = if hidden == 0 && tabs_width <= TABS_WIDTH {
        files
            .iter()
            .map(|f| json!({"tab": f.name(), "title": "", "lines": f.rows()}))
            .collect()
    } else {
        let mut lines: Vec<Value> = Vec::new();
        for file in &files {
            lines.extend(file.rows());
            lines.push(json!([]));
        }
        if hidden > 0 {
            lines.push(row(
                &format!("{hidden} more files, narrow it with /diff <path>"),
                json!({"dim": true}),
            ));
        }
        vec![json!({"tab": title, "title": "", "lines": lines})]
    };
    for page in &mut pages {
        if let Some(lines) = page["lines"].as_array_mut() {
            lines.push(json!([]));
        }
    }
    json!({
        "panel": {"title": title, "pages": pages},
        "text": body
    })
}

#[derive(Default)]
struct File<'a> {
    path: &'a str,
    added: usize,
    removed: usize,
    in_hunk: bool,
    lines: Vec<Value>,
    cut: usize,
}

impl<'a> File<'a> {
    fn push(&mut self, line: &'a str) {
        let style = if line.starts_with("diff --git ") {
            self.path = line.rsplit_once(" b/").map_or(line, |(_, path)| path);
            return;
        } else if line.starts_with("@@") {
            self.in_hunk = true;
            json!({"fg": "info"})
        } else if !self.in_hunk {
            if line.starts_with("index ") || line.starts_with("--- ") || line.starts_with("+++ ") {
                return;
            }
            json!({"dim": true})
        } else if line.starts_with('+') {
            self.added += 1;
            json!({"fg": "diff_add_fg"})
        } else if line.starts_with('-') {
            self.removed += 1;
            json!({"fg": "diff_del_fg"})
        } else {
            Value::Null
        };
        if self.lines.len() >= MAX_LINES {
            self.cut += 1;
            return;
        }
        let text = line.replace('\t', "    ");
        let chars: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        for piece in chars.chunks(WIDTH) {
            let piece: String = piece.iter().collect();
            self.lines.push(row(&piece, style.clone()));
        }
    }

    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(self.path)
    }

    fn rows(&self) -> Vec<Value> {
        let mut rows = vec![
            json!([
                {"text": self.path, "style": {"fg": "text_bright", "bold": true}},
                {"text": format!("  +{}", self.added), "style": {"fg": "diff_add_fg"}},
                {"text": format!(" -{}", self.removed), "style": {"fg": "diff_del_fg"}}
            ]),
            json!([]),
        ];
        rows.extend(self.lines.iter().cloned());
        if self.cut > 0 {
            rows.push(row(
                &format!("{} more lines", self.cut),
                json!({"dim": true}),
            ));
        }
        rows
    }
}

fn row(text: &str, style: Value) -> Value {
    json!([{"text": text, "style": style}])
}

fn collect(cwd: &Path, top: &Path, paths: &[String]) -> Result<Option<String>, String> {
    let scope: Vec<&str> = std::iter::once("--")
        .chain(paths.iter().map(String::as_str))
        .collect();
    let base = if git::text(cwd, ["rev-parse", "--verify", "-q", "HEAD"]).is_ok() {
        "HEAD"
    } else {
        "--cached"
    };
    let dir = if paths.is_empty() { top } else { cwd };
    let tracked = git::text(
        dir,
        ["diff"].iter().chain(SAFE).chain(&[base]).chain(&scope),
    )?;
    let listed = git::text(
        dir,
        ["ls-files", "--others", "--exclude-standard", "-z"]
            .iter()
            .chain(&scope),
    )?;
    let untracked: Vec<&str> = listed.split('\0').filter(|p| !p.is_empty()).collect();
    let mut body = tracked;
    for path in untracked.iter().take(MAX_UNTRACKED) {
        let files = ["--", EMPTY_FILE, path];
        let args = ["diff", "--no-index"].iter().chain(SAFE).chain(&files);
        if let Some(out) = git::output(dir, args) {
            body.push_str(&String::from_utf8_lossy(&out.stdout));
        }
    }
    Ok((!body.trim().is_empty()).then_some(body))
}
