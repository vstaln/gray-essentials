use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::fs::{ToolRes, fold_char, get_str_any, resolve_path, write_atomic};

pub const DESCRIPTION: &str = "Apply a patch: *** Begin Patch / *** Add File: <path> (+lines) / *** Update File: <path> (optional *** Move to: <new>, @@ hunks with ' ', '-', '+' lines, optional *** End of File) / *** Delete File: <path> / *** End Patch.";

enum Hunk {
    Add(String, Vec<String>),
    Delete(String),
    Update(String, Option<String>, Vec<Chunk>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineOp {
    Ctx,
    Del,
    Add,
}

#[derive(Default)]
struct Chunk {
    ctx: Option<String>,
    ops: Vec<(LineOp, String)>,
    eof: bool,
}

impl Chunk {
    fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    fn old_lines(&self) -> Vec<String> {
        self.ops
            .iter()
            .filter(|(op, _)| matches!(op, LineOp::Ctx | LineOp::Del))
            .map(|(_, s)| s.clone())
            .collect()
    }

    fn added_lines(&self) -> Vec<String> {
        self.ops
            .iter()
            .filter(|(op, _)| *op == LineOp::Add)
            .map(|(_, s)| s.clone())
            .collect()
    }

    fn build_replacement(&self, matched: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        let mut idx = 0usize;
        for (op, text) in &self.ops {
            match op {
                LineOp::Ctx => {
                    if let Some(orig) = matched.get(idx) {
                        out.push(orig.clone());
                    } else {
                        out.push(text.clone());
                    }
                    idx += 1;
                }
                LineOp::Del => {
                    idx += 1;
                }
                LineOp::Add => {
                    out.push(text.clone());
                }
            }
        }
        out
    }

    fn without_trailing_empty(&self) -> Option<Chunk> {
        let last_old = self
            .ops
            .iter()
            .rposition(|(op, _)| matches!(op, LineOp::Ctx | LineOp::Del))?;
        if !self.ops[last_old].1.is_empty() {
            return None;
        }
        let mut ops = self.ops.clone();
        let removed_op = ops.remove(last_old).0;
        if removed_op == LineOp::Del
            && let Some(last_add) = ops.iter().rposition(|(op, _)| *op == LineOp::Add)
            && ops[last_add].1.is_empty()
        {
            ops.remove(last_add);
        }
        Some(Chunk {
            ctx: self.ctx.clone(),
            ops,
            eof: self.eof,
        })
    }
}

fn parse(input: &str) -> Result<Vec<Hunk>, String> {
    let all: Vec<&str> = input
        .trim()
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .collect();
    let mut lines = &all[..];
    if lines.len() >= 2 && lines[0].trim_start().starts_with("<<") {
        lines = &lines[1..lines.len() - 1];
    }
    if lines.first().map(|l| l.trim()) != Some("*** Begin Patch") {
        return Err("The first line of the patch must be '*** Begin Patch'.".into());
    }
    if lines.len() < 2 || lines.last().map(|l| l.trim()) != Some("*** End Patch") {
        return Err("The last line of the patch must be '*** End Patch'.".into());
    }
    let body = &lines[1..lines.len() - 1];
    let mut hunks = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let head = body[i].trim();
        i += 1;
        if head.is_empty() {
            continue;
        }
        if let Some(p) = head.strip_prefix("*** Add File: ") {
            let path = p.trim().to_string();
            if path.is_empty() {
                return Err("Add File header is missing a path.".into());
            }
            let mut out = Vec::new();
            while let Some(l) = body.get(i).and_then(|l| l.strip_prefix('+')) {
                out.push(l.to_string());
                i += 1;
            }
            hunks.push(Hunk::Add(path, out));
        } else if let Some(p) = head.strip_prefix("*** Delete File: ") {
            let path = p.trim().to_string();
            if path.is_empty() {
                return Err("Delete File header is missing a path.".into());
            }
            hunks.push(Hunk::Delete(path));
        } else if let Some(p) = head.strip_prefix("*** Update File: ") {
            let path = p.trim().to_string();
            if path.is_empty() {
                return Err("Update File header is missing a path.".into());
            }
            let to = body
                .get(i)
                .and_then(|l| l.trim().strip_prefix("*** Move to: "))
                .map(|t| t.trim().to_string());
            if let Some(ref dest) = to {
                if dest.is_empty() {
                    return Err(format!("Move to header for {path} is missing a path."));
                }
                i += 1;
            }
            let mut chunks = Vec::new();
            let mut cur = Chunk::default();
            while let Some(&l) = body.get(i) {
                if l.trim() == "*** End of File" {
                    cur.eof = true;
                    chunks.push(std::mem::take(&mut cur));
                    i += 1;
                    continue;
                }
                if l.trim_start().starts_with("*** ") {
                    break;
                }
                i += 1;
                if let Some(rest) = l.strip_prefix("@@") {
                    if !cur.is_empty() {
                        chunks.push(std::mem::take(&mut cur));
                    }
                    let rest = rest.trim();
                    cur.ctx = (!rest.is_empty()).then(|| rest.to_string());
                } else if l.is_empty() {
                    cur.ops.push((LineOp::Ctx, String::new()));
                } else if let Some(t) = l.strip_prefix(' ') {
                    cur.ops.push((LineOp::Ctx, t.to_string()));
                } else if let Some(t) = l.strip_prefix('-') {
                    cur.ops.push((LineOp::Del, t.to_string()));
                } else if let Some(t) = l.strip_prefix('+') {
                    cur.ops.push((LineOp::Add, t.to_string()));
                } else {
                    return Err(format!(
                        "Unexpected line in the update of {path}: '{l}'. Every line must start with ' ', '-', '+' or '@@'."
                    ));
                }
            }
            if !cur.is_empty() || cur.ctx.is_some() {
                chunks.push(cur);
            }
            if chunks.iter().all(Chunk::is_empty) && to.is_none() {
                return Err(format!("The update of {path} has no changes."));
            }
            hunks.push(Hunk::Update(path, to, chunks));
        } else {
            return Err(format!(
                "'{head}' is not a valid hunk header. Use '*** Add File: <path>', '*** Delete File: <path>' or '*** Update File: <path>'."
            ));
        }
    }
    if hunks.is_empty() {
        return Err("The patch changes no files.".into());
    }
    Ok(hunks)
}

pub fn patch_paths(input: &str) -> Result<Vec<String>, String> {
    let hunks = parse(input)?;
    let mut paths = Vec::new();
    for h in hunks {
        match h {
            Hunk::Add(p, _) | Hunk::Delete(p) => paths.push(p),
            Hunk::Update(p, to, _) => {
                paths.push(p);
                if let Some(dest) = to {
                    paths.push(dest);
                }
            }
        }
    }
    Ok(paths)
}

pub fn added_sections(input: &str) -> Result<Vec<(String, String)>, String> {
    let hunks = parse(input)?;
    let mut out = Vec::new();
    for h in hunks {
        match h {
            Hunk::Add(p, lines) => {
                if !lines.is_empty() {
                    out.push((p, lines.join("\n")));
                }
            }
            Hunk::Delete(_) => {}
            Hunk::Update(p, to, chunks) => {
                let target = to.unwrap_or(p);
                let added: Vec<String> = chunks.iter().flat_map(Chunk::added_lines).collect();
                if !added.is_empty() {
                    out.push((target, added.join("\n")));
                }
            }
        }
    }
    Ok(out)
}

fn seek(
    lines: &[String],
    pat: &[String],
    start: usize,
    eof: bool,
    shown: &str,
) -> Result<Option<usize>, String> {
    if pat.is_empty() {
        return Ok(Some(start.min(lines.len())));
    }
    if pat.len() > lines.len() {
        return Ok(None);
    }
    let last = lines.len() - pat.len();
    if start > last {
        return Ok(None);
    }
    let norms: [fn(&str) -> String; 4] = [
        |s| s.to_string(),
        |s| s.trim_end().to_string(),
        |s| s.trim().to_string(),
        |s| s.trim().chars().map(fold_char).collect(),
    ];
    let mut starts: Vec<usize> = Vec::new();
    if eof {
        starts.push(last);
    }
    for pos in start..=last {
        if !(eof && pos == last) {
            starts.push(pos);
        }
    }
    for (level, f) in norms.iter().enumerate() {
        let hits: Vec<usize> = starts
            .iter()
            .copied()
            .filter(|&i| pat.iter().zip(&lines[i..]).all(|(p, l)| f(p) == f(l)))
            .collect();
        if hits.is_empty() {
            continue;
        }
        if eof && hits.first().copied() == Some(last) {
            return Ok(Some(last));
        }
        if level > 0 && hits.len() > 1 {
            return Err(format!(
                "Ambiguous fuzzy match ({} places) in {shown}; include more surrounding lines.",
                hits.len()
            ));
        }
        return Ok(Some(hits[0]));
    }
    Ok(None)
}

fn update(text: &str, chunks: &[Chunk], shown: &str) -> Result<String, String> {
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", text),
    };
    let crlf = body.contains("\r\n") && body.matches('\n').count() == body.matches("\r\n").count();
    let norm = if crlf {
        body.replace("\r\n", "\n")
    } else {
        body.to_string()
    };
    let had_trailing_nl = norm.ends_with('\n');
    let mut lines: Vec<String> = norm.split('\n').map(String::from).collect();
    if had_trailing_nl {
        lines.pop();
    } else if norm.is_empty() {
        lines.clear();
    }
    let mut repl: Vec<(usize, usize, Vec<String>)> = Vec::new();
    let mut at = 0;
    for c in chunks {
        if let Some(ctx) = &c.ctx {
            match seek(&lines, std::slice::from_ref(ctx), at, false, shown)? {
                Some(i) => at = i + 1,
                None => return Err(format!("Failed to find context '{ctx}' in {shown}.")),
            }
        }
        let mut active = c;
        let trimmed_chunk;
        let mut old = active.old_lines();
        if old.is_empty() {
            let i = if c.ctx.is_some() { at } else { lines.len() };
            let new = active.build_replacement(&[]);
            repl.push((i, 0, new));
            at = i;
            continue;
        }
        let mut found = seek(&lines, &old, at, active.eof, shown)?;
        if found.is_none()
            && let Some(shorter) = active.without_trailing_empty()
        {
            trimmed_chunk = shorter;
            let short_old = trimmed_chunk.old_lines();
            if !short_old.is_empty() {
                found = seek(&lines, &short_old, at, trimmed_chunk.eof, shown)?;
                if found.is_some() {
                    active = &trimmed_chunk;
                    old = short_old;
                }
            }
        }
        let Some(i) = found else {
            return Err(format!(
                "Failed to find these lines in {shown}:\n{}",
                c.old_lines().join("\n")
            ));
        };
        let new = active.build_replacement(&lines[i..i + old.len()]);
        repl.push((i, old.len(), new));
        at = i + old.len();
    }
    repl.sort_by_key(|r| r.0);
    for w in repl.windows(2) {
        if w[1].0 < w[0].0 + w[0].1 {
            return Err(format!(
                "Overlapping hunks in {shown}; combine them into one hunk."
            ));
        }
    }
    for (i, n, new) in repl.into_iter().rev() {
        if i + n > lines.len() {
            return Err(format!("Hunk range out of bounds in {shown}."));
        }
        lines.splice(i..i + n, new);
    }
    let mut out = lines.join("\n");
    if (had_trailing_nl || norm.is_empty()) && !lines.is_empty() {
        out.push('\n');
    }
    let body_out = if crlf { out.replace('\n', "\r\n") } else { out };
    Ok(format!("{bom}{body_out}"))
}

enum Backup {
    Missing,
    File(Vec<u8>, Option<std::fs::Permissions>),
}

fn rollback(written: &[(PathBuf, Backup)]) {
    for (p, state) in written.iter().rev() {
        match state {
            Backup::Missing => {
                let _ = std::fs::remove_file(p);
            }
            Backup::File(bytes, perms) => {
                let _ = write_atomic(p, bytes);
                if let Some(pm) = perms {
                    let _ = std::fs::set_permissions(p, pm.clone());
                }
            }
        }
    }
}

pub fn run(cwd: &Path, args: &Value) -> ToolRes {
    let input = get_str_any(args, &["input", "patch"])?;
    let hunks = parse(input)?;
    let mut staged: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut order: Vec<PathBuf> = Vec::new();
    let mut summary: Vec<String> = Vec::new();
    let stage = |staged: &mut HashMap<PathBuf, Option<String>>,
                 order: &mut Vec<PathBuf>,
                 p: PathBuf,
                 val: Option<String>| {
        if !staged.contains_key(&p) {
            order.push(p.clone());
        }
        staged.insert(p, val);
    };
    let exists_in_state = |staged: &HashMap<PathBuf, Option<String>>, p: &Path| -> bool {
        match staged.get(p) {
            Some(Some(_)) => true,
            Some(None) => false,
            None => p.exists() || p.symlink_metadata().is_ok(),
        }
    };
    let load = |staged: &HashMap<PathBuf, Option<String>>, p: &Path, shown: &str| -> ToolRes {
        if let Some(entry) = staged.get(p) {
            return entry
                .clone()
                .ok_or_else(|| format!("{shown} was already deleted in this patch."));
        }
        std::fs::read_to_string(p).map_err(|e| format!("{shown}: {e}"))
    };

    for h in hunks {
        match h {
            Hunk::Add(shown, lines) => {
                let p = resolve_path(cwd, &shown);
                if exists_in_state(&staged, &p) {
                    return Err(format!("Cannot add {shown}: file already exists."));
                }
                let mut body = lines.join("\n");
                if !lines.is_empty() {
                    body.push('\n');
                }
                stage(&mut staged, &mut order, p, Some(body));
                summary.push(format!("A {shown}"));
            }
            Hunk::Delete(shown) => {
                let p = resolve_path(cwd, &shown);
                let _ = load(&staged, &p, &shown)?;
                stage(&mut staged, &mut order, p, None);
                summary.push(format!("D {shown}"));
            }
            Hunk::Update(shown, to, chunks) => {
                let src = resolve_path(cwd, &shown);
                let cur = load(&staged, &src, &shown)?;
                let next = if chunks.is_empty() {
                    cur
                } else {
                    update(&cur, &chunks, &shown)?
                };
                if let Some(dest_shown) = to {
                    let dest = resolve_path(cwd, &dest_shown);
                    if dest != src && exists_in_state(&staged, &dest) {
                        return Err(format!(
                            "Cannot move {shown} to {dest_shown}: destination already exists."
                        ));
                    }
                    stage(&mut staged, &mut order, src, None);
                    stage(&mut staged, &mut order, dest, Some(next));
                    summary.push(format!("M {dest_shown}"));
                } else {
                    stage(&mut staged, &mut order, src, Some(next));
                    summary.push(format!("M {shown}"));
                }
            }
        }
    }

    let mut applied: Vec<(PathBuf, Backup)> = Vec::new();
    for p in order {
        let backup = match std::fs::read(&p) {
            Ok(bytes) => Backup::File(bytes, std::fs::metadata(&p).ok().map(|m| m.permissions())),
            Err(_) => Backup::Missing,
        };
        let res = match staged.get(&p).and_then(|v| v.as_ref()) {
            Some(content) => write_atomic(&p, content.as_bytes()),
            None => match std::fs::remove_file(&p) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            },
        };
        if let Err(e) = res {
            rollback(&applied);
            return Err(format!("{}: {e}", p.display()));
        }
        applied.push((p, backup));
    }
    Ok(format!(
        "Success. Updated the following files:\n{}",
        summary.join("\n")
    ))
}
