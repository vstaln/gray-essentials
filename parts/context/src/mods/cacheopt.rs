//! gray-cacheopt — prompt-cache stats. `turn_end` usage is accumulated into
//! `~/.gray/cacheopt/state.json` for `/cachestats`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

pub const PLUGIN_NAME: &str = "cacheopt";
pub const PROTOCOL: &str = "2.0"; // claims the mutating context/build hook
const RECENT_KEEP: usize = 24;

/// `~/.gray` honoring `$GRAY_HOME`.
pub fn gray_home() -> PathBuf {
    if let Some(p) = std::env::var_os("GRAY_HOME") {
        return PathBuf::from(p);
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".gray")
}

pub fn state_path() -> PathBuf {
    gray_home().join("cacheopt").join("state.json")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TurnRec {
    pub ts: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    pub turns: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    #[serde(default)]
    pub recent: Vec<TurnRec>,
}

pub fn load_stats() -> Stats {
    std::fs::read_to_string(state_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_stats(s: &Stats) {
    let p = state_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, serde_json::to_string(s).unwrap_or_default());
}

/// Fold one `turn_end` usage object into the stats.
pub fn record_turn(s: &mut Stats, u: &Value) {
    let g = |k: &str| u.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let rec = TurnRec {
        ts: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        input: g("input_tokens"),
        output: g("output_tokens"),
        cache_read: g("cache_read_input_tokens"),
        cache_write: g("cache_write_input_tokens"),
    };
    s.turns += 1;
    s.input += rec.input;
    s.output += rec.output;
    s.cache_read += rec.cache_read;
    s.cache_write += rec.cache_write;
    s.recent.push(rec);
    if s.recent.len() > RECENT_KEEP {
        s.recent.drain(..s.recent.len() - RECENT_KEEP);
    }
}

pub fn manifest_cacheopt() -> Value {
    json!({
        "name": PLUGIN_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": PROTOCOL,
        "sidecar_args": ["sidecar"],
        "tools": [],
        "commands": ["/cachestats"],
        "completion": ["reset"],
        "hooks": [],
    })
}

/// `/cachestats` table: totals, hit-rate, and the last few turns.
pub fn format_stats(s: &Stats) -> String {
    if s.turns == 0 {
        return "cacheopt: no turns recorded yet".to_string();
    }
    let hit = if s.input > 0 {
        s.cache_read as f64 / s.input as f64 * 100.0
    } else {
        0.0
    };
    let mut out = format!(
        "cacheopt — {} turns\n  hit-rate {:>5.1}%  ({} / {} input tokens served from cache)\n  totals  in={} out={} cache_read={} cache_write={}\n",
        s.turns, hit, s.cache_read, s.input, s.input, s.output, s.cache_read, s.cache_write
    );
    out.push_str("  recent   input   cached    hit%  output\n");
    for r in s.recent.iter().rev().take(12) {
        let h = if r.input > 0 {
            r.cache_read as f64 / r.input as f64 * 100.0
        } else {
            0.0
        };
        out.push_str(&format!(
            "        {:>7} {:>8} {:>6.0}% {:>7}\n",
            r.input, r.cache_read, h, r.output
        ));
    }
    out
}

// --- from src/main.rs ---
// `gray-cacheopt` sidecar: JSON-lines on stdio. No args (or `sidecar`)
// runs the wire loop; `stats`/`reset` are the standalone CLI.

// (merged into one module: `g::` now names this file itself)
use crate::cacheopt as g;
use std::io::{BufRead, Write};

fn run_command(req: &Value) -> Result<Value, String> {
    let argv: Vec<&str> = req["params"]["argv"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    match argv.first().copied() {
        Some("reset") => {
            g::save_stats(&g::Stats::default());
            Ok(json!({"text": "cacheopt: stats cleared"}))
        }
        _ => Ok(json!({"text": g::format_stats(&g::load_stats())})),
    }
}

fn on_notify(req: &Value) {
    if req["method"] != "event/notify" || req["params"]["type"] != "turn_end" {
        return;
    }
    let mut s = g::load_stats();
    g::record_turn(&mut s, &req["params"]["usage"]);
    g::save_stats(&s);
}

/// One request → `Some(reply)`; notifications (`event/notify`) are folded
/// into stats and get `None`. Extracted verbatim from the sidecar loop below.
pub fn handle_cacheopt(req: &Value) -> (Option<Value>, bool) {
    if req["method"] == "plugin/shutdown" {
        return (None, true);
    }
    if req.get("id").is_none() {
        on_notify(req); // event/notify: fire-and-forget
        return (None, false);
    }
    let id = req["id"].clone();
    let result = match req["method"].as_str().unwrap_or("") {
        "plugin/manifest" => Ok(g::manifest_cacheopt()),
        "command/run" => run_command(req),
        _ => Err(format!("unsupported method {}", req["method"])),
    };
    let reply = match result {
        Ok(r) => json!({"id": id, "result": r}),
        Err(e) => json!({"id": id, "error": {"code": -32601, "message": e}}),
    };
    (Some(reply), false)
}

fn sidecar() -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let (reply, exit) = handle_cacheopt(&req);
        if exit {
            break;
        }
        if let Some(reply) = reply {
            let mut o = stdout.lock();
            let _ = writeln!(o, "{reply}");
            let _ = o.flush();
        }
    }
    Ok(())
}

fn main_cacheopt() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "manifest" => println!("{}", g::manifest_cacheopt()),
        "stats" | "cachestats" => print!("{}", g::format_stats(&g::load_stats())),
        "reset" => {
            g::save_stats(&g::Stats::default());
            println!("cacheopt: stats cleared");
        }
        _ => {
            if let Err(e) = sidecar() {
                eprintln!("gray-cacheopt: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_accumulate_and_cap() {
        let mut s = Stats::default();
        for _ in 0..30 {
            record_turn(
                &mut s,
                &json!({"input_tokens": 100, "output_tokens": 10,
                "cache_read_input_tokens": 80, "cache_write_input_tokens": 5}),
            );
        }
        assert_eq!(s.turns, 30);
        assert_eq!(s.cache_read, 2400);
        assert_eq!(s.recent.len(), RECENT_KEEP);
        assert!(format_stats(&s).contains("hit-rate  80.0%"));
    }
}
