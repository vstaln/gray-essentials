use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::handoff;
use crate::paths;

pub fn command(params: &Value) -> Value {
    let id = params["session"]["id"].as_str().unwrap_or("");
    if !handoff::has_turns(id) {
        return json!({"text": "nothing to fork yet"});
    }
    let title = params.get("raw").and_then(Value::as_str).unwrap_or("");
    match copy(id, None, title) {
        Ok(new) => json!({"slash": format!("/sessions {new}")}),
        Err(e) => json!({"text": format!("could not fork: {e}")}),
    }
}

pub fn copy(id: &str, cwd: Option<&Path>, title: &str) -> std::io::Result<String> {
    let root = paths::gray_home().join("sessions");
    let raw = std::fs::read(root.join(format!("{id}.jsonl")))?;
    let whole = raw
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(&raw[..], |end| &raw[..=end]);
    let split = whole
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| std::io::Error::other("the session file is empty"))?;
    let mut header: Value = serde_json::from_slice(&whole[..split])?;

    let (new, mut file) = create(&root, id)?;
    header["id"] = json!(new);
    header["timestamp"] = json!(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    );
    if let Some(cwd) = cwd {
        header["cwd"] = json!(cwd);
    }
    let written = (|| {
        copy_media(&root, id, &new)?;
        file.write_all(&serde_json::to_vec(&header)?)?;
        file.write_all(&whole[split..])?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(root.join(format!("{new}.jsonl")));
        let _ = std::fs::remove_dir_all(root.join(format!("{new}.media")));
        return Err(e);
    }
    if cwd.is_none() {
        for ext in ["prefix", "system.json"] {
            let _ = std::fs::copy(
                root.join(format!("{id}.{ext}")),
                root.join(format!("{new}.{ext}")),
            );
        }
    }
    let title = match title.trim() {
        "" => std::fs::read_to_string(root.join(format!("{id}.title")))
            .ok()
            .map(|t| format!("{} (fork)", t.trim().trim_end_matches(" (fork)"))),
        named => Some(named.to_string()),
    };
    if let Some(title) = title {
        let _ = paths::write_atomic(&root.join(format!("{new}.title")), &title);
    }
    Ok(new)
}

fn create(root: &Path, id: &str) -> std::io::Result<(String, std::fs::File)> {
    let base = match id.rsplit_once("-fork") {
        Some((base, n))
            if n.is_empty()
                || n.strip_prefix('-')
                    .is_some_and(|n| n.parse::<u32>().is_ok()) =>
        {
            base
        }
        _ => id,
    };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    for n in 1..1000 {
        let new = if n == 1 {
            format!("{base}-fork")
        } else {
            format!("{base}-fork-{n}")
        };
        match options.open(root.join(format!("{new}.jsonl"))) {
            Ok(file) => return Ok((new, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many forks of this chat"))
}

fn copy_media(root: &Path, id: &str, new: &str) -> std::io::Result<()> {
    let from: PathBuf = root.join(format!("{id}.media"));
    if !from.is_dir() {
        return Ok(());
    }
    let to = root.join(format!("{new}.media"));
    std::fs::create_dir_all(&to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o700))?;
    }
    for entry in std::fs::read_dir(&from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}
