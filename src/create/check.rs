use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const ANSWER: Duration = Duration::from_secs(10);
const LEAVE: Duration = Duration::from_secs(5);

fn start(dir: &Path) -> Command {
    let script = dir.join("plugin.sh");
    if !cfg!(windows) {
        return Command::new(script);
    }
    let mut command = Command::new("sh");
    command.arg(script);
    command
}

pub fn run(name: &str, dir: &Path) -> Result<String, String> {
    let out = start(dir)
        .arg("manifest")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not start {}/plugin.sh: {e}", dir.display()))?;
    let printed: Value = serde_json::from_slice(&out.stdout).map_err(|_| {
        format!(
            "`plugin.sh manifest` has to print the manifest as JSON and nothing else. It printed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    if printed["name"] != name {
        return Err(format!("the manifest's name has to be {name}"));
    }
    if !printed["version"].is_string() || !printed["protocol"].is_string() {
        return Err("the manifest needs a version and a protocol".to_string());
    }

    let log = tempfile()?;
    let err = log.1.try_clone().map_err(|e| e.to_string())?;
    let mut child = start(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(err)
        .spawn()
        .map_err(|e| e.to_string())?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("no pipe to it".to_string());
    };
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut say = |v: Value| writeln!(stdin, "{v}").and_then(|()| stdin.flush());
    let answer = |id: u64, to: &str| -> Result<Value, String> {
        let line = lines
            .recv_timeout(ANSWER)
            .map_err(|_| format!("no answer to {to}"))?;
        let reply: Value = serde_json::from_str(&line)
            .map_err(|_| format!("stdout is only for replies, but it printed: {line}"))?;
        match reply["id"] == id {
            true => Ok(reply),
            false => Err(format!("the answer to {to} has the wrong id: {line}")),
        }
    };
    let mut talk = || -> Result<(), String> {
        let _ = say(json!({"id": 1, "method": "plugin/manifest", "params": {}}));
        if answer(1, "plugin/manifest")?["result"] != printed {
            return Err("plugin/manifest has to answer what `manifest` prints".to_string());
        }
        let _ = say(json!({"method": "event/notify", "params": {"type": "turn_end"}}));
        let _ = say(json!({"id": 2, "method": "no/such", "params": {}}));
        if answer(2, "a method it doesn't know")?["error"].is_null() {
            return Err("a method it doesn't know has to be answered with an error".to_string());
        }
        let _ = say(json!({"method": "plugin/shutdown", "params": {"reason": "check"}}));
        Ok(())
    };
    let said = talk();
    let until = Instant::now() + LEAVE;
    let left = said.is_ok()
        && loop {
            match child.try_wait() {
                Ok(None) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                done => break matches!(done, Ok(Some(_))),
            }
        };
    if !left {
        let _ = child.kill();
        let _ = child.wait();
    }
    let wrote = std::fs::read_to_string(&log.0).unwrap_or_default();
    let _ = std::fs::remove_file(&log.0);
    said.map_err(|e| format!("{e}\n{wrote}"))?;
    if !left {
        return Err("it has to stop on plugin/shutdown".to_string());
    }
    let names = |key: &str| {
        let all = printed[key].as_array().into_iter().flatten();
        let all: Vec<&str> = all
            .filter_map(|v| v.as_str().or_else(|| v["name"].as_str()))
            .collect();
        match all.is_empty() {
            true => "none".to_string(),
            false => all.join(", "),
        }
    };
    Ok(format!(
        "It works as a plugin. Tools: {}. Commands: {}. What they do isn't checked here.\nNext: gray plugin install {}/plugin.sh",
        names("tools"),
        names("commands"),
        dir.display()
    ))
}

fn tempfile() -> Result<(std::path::PathBuf, std::fs::File), String> {
    let path = std::env::temp_dir().join(format!(
        "gray-create-{}-{}.log",
        std::process::id(),
        crate::paths::now()
    ));
    let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    Ok((path, file))
}
