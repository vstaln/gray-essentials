use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::paths;

pub struct Part {
    pub name: &'static str,
    pub default: bool,
    pub description: &'static str,
}

pub struct Parts {
    on: BTreeMap<&'static str, bool>,
}

fn overrides(bundle: &str) -> BTreeMap<String, bool> {
    std::fs::read_to_string(paths::gray_home().join("plugins").join("parts.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get(bundle).cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

fn standalone(plugin: &str) -> Option<bool> {
    let raw = std::fs::read(paths::gray_home().join("plugins").join("lock.json")).ok()?;
    let lock: Value = serde_json::from_slice(&raw).ok()?;
    let entry = lock["plugins"].get(plugin)?;
    Some(entry["removed"] != true && entry["enabled"] != false)
}

impl Parts {
    pub fn load(bundle: &str, all: &[Part], replaced: &[&str]) -> Self {
        let o = overrides(bundle);
        let on = |p: &Part| {
            let chosen = o.get(p.name).copied();
            let old = replaced
                .contains(&p.name)
                .then(|| standalone(p.name))
                .flatten();
            match old {
                Some(true) => false,
                Some(false) => chosen.unwrap_or(false),
                None => chosen.unwrap_or(p.default),
            }
        };
        Self {
            on: all.iter().map(|p| (p.name, on(p))).collect(),
        }
    }

    pub fn on(&self, name: &str) -> bool {
        self.on.get(name).copied().unwrap_or(false)
    }

    pub fn manifest(&self, all: &[Part]) -> Value {
        Value::Array(
            all.iter()
                .map(|p| {
                    json!({
                        "name": p.name,
                        "default": p.default,
                        "enabled": self.on(p.name),
                        "description": p.description,
                    })
                })
                .collect(),
        )
    }
}
