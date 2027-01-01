//! The real program, run the way Gray runs it, with the plugins that became
//! part of it.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

struct Gray {
    child: Child,
    stdin: ChildStdin,
    frames: mpsc::Receiver<Value>,
    next: u64,
}

fn program(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_gray-essentials"));
    c.env("GRAY_HOME", home.join(".gray"))
        .env("GRAY_USER_HOME", home.join(".gray"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .current_dir(home);
    c
}

impl Gray {
    fn start(home: &Path) -> Self {
        let mut child = program(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, frames) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                let _ = tx.send(serde_json::from_str(&line).expect("one JSON value a line"));
            }
        });
        Self {
            child,
            stdin,
            frames,
            next: 0,
        }
    }

    fn write(&mut self, frame: &Value) {
        writeln!(self.stdin, "{frame}").unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.write(&json!({"id": id, "method": method, "params": params}));
        loop {
            let frame = self
                .frames
                .recv_timeout(Duration::from_secs(30))
                .unwrap_or_else(|_| panic!("no answer to {method}"));
            if frame["id"] == id {
                return frame["result"].clone();
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn parts(&self) -> Vec<u32> {
        let me = self.child.id().to_string();
        std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|p| {
                let stat = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default();
                let cmd = std::fs::read_to_string(format!("/proc/{p}/cmdline")).unwrap_or_default();
                let parent = stat
                    .rsplit(')')
                    .next()
                    .and_then(|r| r.split_whitespace().nth(1));
                parent == Some(&me) && cmd.contains("gray-essentials\0m")
            })
            .collect()
    }
}

impl Drop for Gray {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn session(home: &Path) -> Value {
    json!({"id": "", "cwd": home.to_string_lossy()})
}

fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["name"].as_str().or(v.as_str()).map(str::to_string))
        .collect()
}

fn switch(home: &Path, parts: Value) {
    let dir = home.join(".gray/plugins");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("parts.json"),
        json!({"essentials": parts}).to_string(),
    )
    .unwrap();
}

fn save(gray: &mut Gray, home: &Path, key: &str, value: &str) -> Value {
    gray.ask(
        "tool/call",
        json!({"name": "memory", "session": session(home),
               "args": {"op": "add", "key": key, "text": value, "force": true}}),
    )
}

#[test]
fn what_it_prints_is_what_it_answers() {
    let home = tempfile::tempdir().unwrap();
    let out = program(home.path()).arg("manifest").output().unwrap();
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let answered = Gray::start(home.path()).ask("plugin/manifest", json!({}));
    assert_eq!(printed, answered);
    assert!(names(&printed["tools"]).contains(&"memory".to_string()));
    assert!(names(&printed["tools"]).contains(&"skill".to_string()));
    assert!(names(&printed["commands"]).contains(&"/memory".to_string()));
}

#[test]
fn memory_answers_from_the_chat_and_from_the_command_line() {
    let home = tempfile::tempdir().unwrap();
    let mut gray = Gray::start(home.path());
    let saved = save(&mut gray, home.path(), "tea", "Drinks tea without sugar.");
    assert_ne!(saved["is_error"], true, "{saved}");
    let said = gray.ask(
        "command/run",
        json!({"name": "/memory", "argv": ["list"], "session": session(home.path())}),
    );
    assert!(said["text"].as_str().unwrap().contains("tea"), "{said}");
    let context = gray.ask("prompt/context", json!({"session": session(home.path())}));
    let context = context["text"].as_str().unwrap().to_string();
    assert!(context.contains("tea"), "memory adds its notes");
    assert!(context.contains("Be ambitious"), "Essentials keeps its own");

    let out = program(home.path())
        .args(["memory", "list"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("tea"));
    let out = program(home.path())
        .args(["memory", "page"])
        .output()
        .unwrap();
    let page: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(page.to_string().contains(r#"["memory","page""#), "{page}");
}

#[test]
fn a_part_that_is_off_offers_nothing() {
    let home = tempfile::tempdir().unwrap();
    switch(home.path(), json!({"memory": false}));
    let mut gray = Gray::start(home.path());
    let m = gray.ask("plugin/manifest", json!({}));
    assert!(!names(&m["tools"]).contains(&"memory".to_string()));
    assert!(!names(&m["commands"]).contains(&"/memory".to_string()));
    assert!(names(&m["parts"]).contains(&"memory".to_string()));
    let refused = save(&mut gray, home.path(), "a", "b");
    assert_eq!(refused["is_error"], true);
}

#[test]
fn the_old_plugin_and_the_part_never_both_work() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".gray/plugins");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lock.json"),
        json!({"schema": 1, "plugins": {"memory": {"enabled": true}}}).to_string(),
    )
    .unwrap();
    let m = Gray::start(home.path()).ask("plugin/manifest", json!({}));
    assert!(!names(&m["tools"]).contains(&"memory".to_string()));
}

#[cfg(target_os = "linux")]
#[test]
fn a_crash_stays_inside_its_part() {
    let home = tempfile::tempdir().unwrap();
    let mut gray = Gray::start(home.path());
    gray.ask("plugin/manifest", json!({}));
    assert!(gray.parts().is_empty(), "nothing starts before it is used");
    save(&mut gray, home.path(), "one", "First.");
    let running = gray.parts();
    assert_eq!(running.len(), 1);
    Command::new("kill")
        .args(["-9", &running[0].to_string()])
        .status()
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let skills = gray.ask(
        "command/run",
        json!({"name": "/hotkeys", "argv": [], "session": session(home.path())}),
    );
    assert!(skills["text"].is_string(), "the rest goes on");
    let saved = save(&mut gray, home.path(), "two", "Second.");
    assert_ne!(saved["is_error"], true, "it starts again: {saved}");
}

#[cfg(target_os = "linux")]
#[test]
fn leaving_ends_every_part() {
    let home = tempfile::tempdir().unwrap();
    let mut gray = Gray::start(home.path());
    save(&mut gray, home.path(), "one", "First.");
    let running = gray.parts();
    gray.write(&json!({"method": "plugin/shutdown", "params": {"reason": "session_end"}}));
    gray.child.wait().unwrap();
    for id in running {
        assert!(!Path::new(&format!("/proc/{id}")).exists());
    }
}

#[test]
fn comms_is_off_until_it_is_switched_on() {
    let home = tempfile::tempdir().unwrap();
    let off = Gray::start(home.path()).ask("plugin/manifest", json!({}));
    assert!(!names(&off["tools"]).contains(&"comms_send".to_string()));
    switch(home.path(), json!({"comms": true}));
    let mut gray = Gray::start(home.path());
    let on = gray.ask("plugin/manifest", json!({}));
    assert!(names(&on["tools"]).contains(&"comms_send".to_string()));
    let said = gray.ask(
        "command/run",
        json!({"name": "/comms", "argv": ["setup"], "session": session(home.path())}),
    );
    assert_eq!(said["terminal"], json!(["comms", "setup"]), "{said}");
}

#[cfg(unix)]
#[test]
fn the_crew_link_still_opens_comms() {
    let home = tempfile::tempdir().unwrap();
    let crew = home.path().join("crew");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_gray-essentials"), &crew).unwrap();
    let out = Command::new(&crew)
        .arg("manifest")
        .env("HOME", home.path())
        .output()
        .unwrap();
    let manifest: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(manifest["name"], "comms");
}

/// A server of one tool, in the one language every machine that tests has.
#[cfg(unix)]
const SERVER: &str = r#"while read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}}' ;;
    *'"tools/list"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"tools":[{"name":"hello","inputSchema":{"type":"object"}}]}}' ;;
    *'"tools/call"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"content":[{"type":"text","text":"hi there"}]}}' ;;
  esac
done"#;

#[cfg(unix)]
#[test]
fn the_tools_of_an_mcp_server_arrive_while_gray_runs() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".gray");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mcp.json"),
        json!({"mcpServers": {"t": {"command": "sh", "args": ["-c", SERVER]}}}).to_string(),
    )
    .unwrap();
    let mut gray = Gray::start(home.path());
    assert_eq!(gray.ask("plugin/manifest", json!({}))["protocol"], "1.3");
    let tool = "mcp__t__hello".to_string();
    let found = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(200));
        let tools = names(&gray.ask("plugin/tools", json!({}))["tools"]);
        assert!(tools.contains(&"memory".to_string()), "the others stay");
        tools.contains(&tool)
    });
    assert!(found, "the server's tool never came");
    let said = gray.ask(
        "tool/call",
        json!({"name": tool, "args": {}, "session": session(home.path())}),
    );
    assert!(said.to_string().contains("hi there"), "{said}");
}

#[cfg(target_os = "linux")]
#[test]
fn without_a_server_mcp_does_not_run() {
    let home = tempfile::tempdir().unwrap();
    let mut gray = Gray::start(home.path());
    gray.ask("plugin/manifest", json!({}));
    gray.ask("plugin/tools", json!({}));
    assert!(gray.parts().is_empty());
    let said = gray.ask(
        "command/run",
        json!({"name": "/mcp", "argv": [], "session": session(home.path())}),
    );
    assert!(
        said["text"].as_str().unwrap().contains("no MCP servers"),
        "{said}"
    );
}
