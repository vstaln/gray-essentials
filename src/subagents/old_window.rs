use std::sync::Once;

use serde_json::json;

use super::procs::proc_argv;
use crate::host::Host;

const NOTICE: &str = "This version of the Gray app is too old to list subagents: it looks for a separate subagents plugin, and they are now part of essentials. They run as usual. Update Gray to see them in the window, or use /subagents in a terminal.";

fn in_old_window() -> bool {
    #[cfg(unix)]
    let host = proc_argv(u64::from(std::os::unix::process::parent_id()));
    #[cfg(not(unix))]
    let host: Option<Vec<String>> = None;
    std::env::var_os("GRAY_HOST_VERSION").is_none()
        && host.is_some_and(|argv| argv.iter().any(|arg| arg == "--stdio"))
}

pub fn warn(host: &Host) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if in_old_window() {
            host.write(&json!({"id": "subagent-old-window", "method": "host/say",
                "params": {"text": NOTICE}}));
        }
    });
}
