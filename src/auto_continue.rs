use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::host::Host;
use crate::settings;
use crate::usage_warn;

const CONTINUE_AFTER_LIMIT: &str =
    "Your usage limit has reset. Continue the task where you left off.";
const CONTINUE_GRACE: u64 = 30;
const ACCOUNT_CHECK_EVERY: u64 = 15;
const EARLY_GAP: u64 = 10 * 60;

static TURN_GEN: AtomicU64 = AtomicU64::new(0);
static LAST_EARLY: AtomicU64 = AtomicU64::new(0);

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
    let provider = params["session"]["model"]["provider_id"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let sooner = match usage_warn::any_free(&provider) {
        Some(_) => ", or sooner if another account is free",
        None => "",
    };
    host.say_card(
        "usage limit reset",
        &format!("Continuing in {}{sooner}", span(wait)),
    );
    let session = params["session"]["id"].as_str().unwrap_or("").to_string();
    let host = Arc::clone(host);
    std::thread::spawn(move || {
        let mut were_out = false;
        while TURN_GEN.load(Ordering::Relaxed) == armed {
            let now = crate::paths::now();
            let left = due.saturating_sub(now);
            let free = match left {
                0 => None,
                _ => usage_warn::any_free(&provider),
            };
            were_out |= free == Some(false);
            let rested = now.saturating_sub(LAST_EARLY.load(Ordering::Relaxed)) >= EARLY_GAP;
            let early = free == Some(true) && (were_out || rested);
            if TURN_GEN.load(Ordering::Relaxed) != armed {
                return;
            }
            if early {
                LAST_EARLY.store(now, Ordering::Relaxed);
            }
            if left == 0 || early {
                let moved = crate::handoff::for_session(&session).is_some_and(|text| {
                    host.new_session(&session, &format!("{text}\n\n{CONTINUE_AFTER_LIMIT}"))
                });
                if !moved {
                    host.inject(CONTINUE_AFTER_LIMIT);
                }
                return;
            }
            std::thread::sleep(Duration::from_secs(left.min(ACCOUNT_CHECK_EVERY)));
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
