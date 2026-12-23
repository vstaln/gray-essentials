use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::host::Host;
use crate::settings;

const CONTINUE_AFTER_LIMIT: &str =
    "Your usage limit has reset. Continue the task where you left off.";
const CONTINUE_GRACE: u64 = 30;

static TURN_GEN: AtomicU64 = AtomicU64::new(0);

pub fn turn_end(host: &Arc<Host>, params: &Value) {
    let armed = TURN_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let error = params.get("error").cloned().unwrap_or(Value::Null);
    if error.get("kind").and_then(Value::as_str) != Some("usage_limit") {
        return;
    }
    if !settings::on("auto_continue") {
        return;
    }
    let Some(resets_at) = error.get("resets_at").and_then(Value::as_u64) else {
        return;
    };
    let due = resets_at.max(crate::paths::now()) + CONTINUE_GRACE;
    let wait = due.saturating_sub(crate::paths::now());
    host.say_card(
        "usage limit reset",
        &format!("Continuing in a new chat in {}", span(wait)),
    );
    let session = params["session"]["id"].as_str().unwrap_or("").to_string();
    let host = Arc::clone(host);
    std::thread::spawn(move || {
        while TURN_GEN.load(Ordering::Relaxed) == armed {
            let left = due.saturating_sub(crate::paths::now());
            if left == 0 {
                let moved = crate::handoff::for_session(&session).is_some_and(|text| {
                    host.new_session(&session, &format!("{text}\n\n{CONTINUE_AFTER_LIMIT}"))
                });
                if !moved {
                    host.inject(CONTINUE_AFTER_LIMIT);
                }
                return;
            }
            std::thread::sleep(Duration::from_secs(left.min(30)));
        }
    });
}

fn span(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h {:02}m", secs / 3600, secs % 3600 / 60)
    } else {
        format!("{}m", secs.div_ceil(60))
    }
}
