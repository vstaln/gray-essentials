use serde_json::Value;

use crate::paths;

pub const SPLIT_VERSION: &str = "0.8.0";
pub const GATE_PLUGIN: &str = "essentials-gate";
pub const ESSENTIALS_PLUGIN: &str = "essentials";

fn version(s: &str) -> Option<(u64, u64, u64)> {
    let mut out = [0u64; 3];
    for (i, part) in s.trim().split('.').take(3).enumerate() {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        out[i] = digits.parse().ok()?;
    }
    Some((out[0], out[1], out[2]))
}

fn listed() -> Option<Vec<(String, String)>> {
    let raw = std::env::var("GRAY_PLUGINS").ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    Some(
        raw.split(',')
            .filter_map(|entry| {
                let (name, version) = entry.trim().split_once('@')?;
                (!name.is_empty()).then(|| (name.to_string(), version.to_string()))
            })
            .collect(),
    )
}

fn listed_version<'a>(list: &'a [(String, String)], name: &str) -> Option<&'a str> {
    list.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

pub fn gate_owns() -> bool {
    let Some(list) = listed() else {
        return false;
    };
    if listed_version(&list, GATE_PLUGIN).is_none() {
        return false;
    }
    let Some(ess) = listed_version(&list, ESSENTIALS_PLUGIN) else {
        return true;
    };
    let Some(split) = version(SPLIT_VERSION) else {
        return false;
    };
    version(ess).is_some_and(|v| v >= split)
}

pub fn part_on(part: &str) -> bool {
    let raw = std::fs::read_to_string(paths::gray_home().join("plugins").join("parts.json"));
    raw.ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get(ESSENTIALS_PLUGIN).cloned())
        .and_then(|v| v.get(part).and_then(Value::as_bool))
        .unwrap_or(true)
}

pub fn gate_active(part: &str) -> bool {
    gate_owns() && part_on(part)
}
