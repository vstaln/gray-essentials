use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

pub type ToolRes = Result<String, String>;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn clean_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

pub fn resolve_path(cwd: &Path, raw: &str) -> PathBuf {
    let expanded = if let Some(rest) = raw.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        PathBuf::from(home).join(rest)
    } else if raw == "~"
        && let Ok(home) = std::env::var("HOME")
    {
        PathBuf::from(home)
    } else {
        PathBuf::from(raw)
    };
    let joined = if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    };
    clean_path(&joined)
}

pub fn get_str_any<'a>(args: &'a Value, keys: &[&str]) -> Result<&'a str, String> {
    for k in keys {
        if let Some(s) = args.get(*k).and_then(Value::as_str) {
            return Ok(s);
        }
    }
    Err(format!("missing required string argument '{}'", keys[0]))
}

pub fn get_usize_any(args: &Value, keys: &[&str]) -> Option<usize> {
    for k in keys {
        if let Some(n) = args.get(*k).and_then(Value::as_u64) {
            return Some(n as usize);
        }
        if let Some(s) = args.get(*k).and_then(Value::as_str)
            && let Ok(n) = s.trim().parse::<usize>()
        {
            return Some(n);
        }
    }
    None
}

pub fn get_bool_any(args: &Value, keys: &[&str]) -> Option<bool> {
    for k in keys {
        if let Some(b) = args.get(*k).and_then(Value::as_bool) {
            return Some(b);
        }
        if let Some(s) = args.get(*k).and_then(Value::as_str) {
            match s.trim() {
                "true" => return Some(true),
                "false" => return Some(false),
                _ => {}
            }
        }
    }
    None
}

pub fn fold_char(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
        | '\u{2212}' => '-',
        '\u{00A0}' | '\u{2002}' | '\u{2003}' | '\u{2004}' | '\u{2005}' | '\u{2006}'
        | '\u{2007}' | '\u{2008}' | '\u{2009}' | '\u{200A}' | '\u{202F}' | '\u{205F}'
        | '\u{3000}' => ' ',
        other => other,
    }
}

fn write_target(path: &Path) -> std::io::Result<PathBuf> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => match std::fs::canonicalize(path) {
            Ok(canon) => Ok(canon),
            Err(_) => {
                let link = std::fs::read_link(path)?;
                if link.is_absolute() {
                    Ok(link)
                } else {
                    Ok(path.parent().unwrap_or_else(|| Path::new(".")).join(link))
                }
            }
        },
        _ => Ok(path.to_path_buf()),
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = write_target(path)?;
    let existing_perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let pid = std::process::id();
    let mut tmp = PathBuf::new();
    let mut file = None;
    for _ in 0..32 {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let cand = target.with_file_name(format!(".{name}.gray-scaffold.{pid}.{seq}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(&cand) {
            Ok(f) => {
                tmp = cand;
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let mut f = file.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to allocate unique temp file",
        )
    })?;
    if let Some(perms) = existing_perms
        && let Err(e) = f.set_permissions(perms)
    {
        drop(f);
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = f.write_all(bytes) {
        drop(f);
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

pub fn read_lines(cwd: &Path, raw_path: &str, start_line: usize, max_lines: usize) -> ToolRes {
    const MAX_READ_BYTES: u64 = 10 * 1024 * 1024;
    const MAX_BYTES: usize = 44 * 1024;
    let path = resolve_path(cwd, raw_path);
    let file = std::fs::File::open(&path).map_err(|e| format!("{raw_path}: {e}"))?;
    let mut raw = Vec::new();
    file.take(MAX_READ_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("{raw_path}: {e}"))?;
    if raw.len() as u64 > MAX_READ_BYTES {
        return Err(format!("{raw_path} exceeds 10 MiB limit for read."));
    }
    let text = String::from_utf8(raw).map_err(|_| format!("Not a UTF-8 text file: {raw_path}"))?;
    let all: Vec<&str> = text.lines().collect();
    let total = all.len();
    if total == 0 {
        return Ok(format!("{raw_path} is empty (0 lines)."));
    }
    let start = start_line.max(1);
    if start > total {
        return Err(format!(
            "Start line {start} exceeds file length ({total} lines) in {raw_path}."
        ));
    }
    let capped_end = (start + max_lines - 1).min(total);
    let width = capped_end.to_string().len().max(4);
    let mut out = String::new();
    let mut bytes = 0usize;
    let mut shown_end = start - 1;
    for (idx, line) in all[start - 1..capped_end].iter().enumerate() {
        let lineno = start + idx;
        let row = format!("{lineno:>width$}: {line}\n");
        if bytes + row.len() > MAX_BYTES {
            if shown_end < start {
                let mut end = MAX_BYTES.min(row.len());
                while !row.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&row[..end]);
                out.push_str("\n[Line truncated at 44 KiB.]\n");
                shown_end = lineno;
            }
            break;
        }
        out.push_str(&row);
        bytes += row.len();
        shown_end = lineno;
    }
    if shown_end < total {
        out.push_str(&format!(
            "[Showing lines {start}-{shown_end} of {total}. Read more from line {}.]",
            shown_end + 1
        ));
    }
    Ok(out)
}

fn exact_hits(hay: &str, needle: &str) -> Vec<(usize, usize)> {
    let mut hits = Vec::new();
    if needle.is_empty() {
        return hits;
    }
    let mut from = 0;
    while let Some(i) = hay[from..].find(needle) {
        let start = from + i;
        let end = start + needle.len();
        hits.push((start, end));
        from = end;
    }
    hits
}

fn fold_with_map(s: &str) -> (String, Vec<(usize, usize)>) {
    let mut out = String::with_capacity(s.len());
    let mut map = Vec::with_capacity(s.len());
    for (i, ch) in s.char_indices() {
        let end = i + ch.len_utf8();
        let folded = fold_char(ch);
        let mut buf = [0u8; 4];
        let encoded = folded.encode_utf8(&mut buf);
        for _ in encoded.bytes() {
            map.push((i, end));
        }
        out.push(folded);
    }
    (out, map)
}

fn snippet_diff(path: &str, before: &str, after: &str) -> String {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let a_end = a.len() - suffix;
    let b_end = b.len() - suffix;
    let ctx_start = prefix.saturating_sub(2);
    let ctx_end_a = (a_end + 2).min(a.len());
    let mut out = format!(
        "Edited {path} (@@ -{},{} +{},{} @@):\n",
        ctx_start + 1,
        ctx_end_a - ctx_start,
        ctx_start + 1,
        ((b_end + 2).min(b.len())) - ctx_start
    );
    let mut emitted = 0usize;
    const LIMIT: usize = 60;
    for l in &a[ctx_start..prefix] {
        out.push_str(&format!(" {l}\n"));
        emitted += 1;
    }
    for l in &a[prefix..a_end] {
        if emitted >= LIMIT {
            out.push_str(" ... (diff truncated)\n");
            return out;
        }
        out.push_str(&format!("-{l}\n"));
        emitted += 1;
    }
    for l in &b[prefix..b_end] {
        if emitted >= LIMIT {
            out.push_str(" ... (diff truncated)\n");
            return out;
        }
        out.push_str(&format!("+{l}\n"));
        emitted += 1;
    }
    for l in &a[a_end..ctx_end_a] {
        if emitted >= LIMIT {
            break;
        }
        out.push_str(&format!(" {l}\n"));
        emitted += 1;
    }
    out
}

pub fn apply_edits(
    cwd: &Path,
    raw_path: &str,
    edits: &[(String, String)],
    replace_all: bool,
) -> ToolRes {
    let path = resolve_path(cwd, raw_path);
    let raw = std::fs::read(&path).map_err(|e| format!("{raw_path}: {e}"))?;
    let text = String::from_utf8(raw).map_err(|_| format!("Not a UTF-8 text file: {raw_path}"))?;
    let (bom, content) = match text.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", text.as_str()),
    };
    let crlf = content.contains("\r\n")
        && content.matches('\n').count() == content.matches("\r\n").count();
    let conv = |s: &str| {
        if crlf {
            s.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            s.to_string()
        }
    };

    let mut folded: Option<(String, Vec<(usize, usize)>)> = None;
    let mut replacements: Vec<((usize, usize), usize, String)> = Vec::new();
    for (idx, (old_raw, new_raw)) in edits.iter().enumerate() {
        let n = idx + 1;
        let old = conv(old_raw);
        let new = conv(new_raw);
        if old.is_empty() {
            return Err(format!("Target text for edit #{n} is empty in {raw_path}."));
        }
        let mut hits = exact_hits(content, &old);
        if hits.is_empty() {
            let (f_text, map) = folded.get_or_insert_with(|| fold_with_map(content));
            let (f_old, _) = fold_with_map(&old);
            hits = exact_hits(f_text, &f_old)
                .into_iter()
                .map(|(a, b)| (map[a].0, map[b - 1].1))
                .collect();
        }
        if hits.is_empty() {
            let mut msg = format!("Target text for edit #{n} not found in {raw_path}.");
            if !new.is_empty() && content.contains(&new) {
                msg.push_str(
                    " Replacement text is already in the file, so this edit may already be applied.",
                );
            }
            return Err(msg);
        }
        if hits.len() > 1 && !replace_all {
            return Err(format!(
                "Target text for edit #{n} matches {} places in {raw_path}; include surrounding lines to make it unique.",
                hits.len()
            ));
        }
        for span in hits {
            replacements.push((span, n, new.clone()));
        }
    }

    replacements.sort_by_key(|r| r.0.0);
    for w in replacements.windows(2) {
        if w[1].0.0 < w[0].0.1 {
            return Err(format!(
                "Edits #{} and #{} overlap in {raw_path}; merge them into one edit.",
                w[0].1.min(w[1].1),
                w[0].1.max(w[1].1)
            ));
        }
    }
    let mut out = String::with_capacity(content.len());
    let mut at = 0;
    for ((start, end), _, new) in &replacements {
        out.push_str(&content[at..*start]);
        out.push_str(new);
        at = *end;
    }
    out.push_str(&content[at..]);
    if out == content {
        return Err(format!(
            "No changes made to {raw_path}; replacement matches existing text."
        ));
    }
    let final_text = format!("{bom}{out}");
    write_atomic(&path, final_text.as_bytes()).map_err(|e| format!("{raw_path}: {e}"))?;
    Ok(snippet_diff(raw_path, content, &out))
}

pub fn write_text(cwd: &Path, raw_path: &str, content: &str) -> ToolRes {
    let path = resolve_path(cwd, raw_path);
    write_atomic(&path, content.as_bytes()).map_err(|e| format!("{raw_path}: {e}"))?;
    let lines = content.lines().count();
    Ok(format!(
        "Wrote {raw_path} ({lines} lines, {} bytes).",
        content.len()
    ))
}
