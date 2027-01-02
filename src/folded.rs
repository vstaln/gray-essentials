use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::parts;

pub struct Folded {
    pub name: &'static str,
    pub words: &'static [&'static str],
    pub default: bool,
    pub description: &'static str,
    pub leads: bool,
    pub manifest: fn() -> Value,
    pub main: fn(Vec<String>),
    pub idle: fn() -> bool,
}

pub const ALL: &[Folded] = &[
    Folded {
        name: "subagents",
        words: &["narrow"],
        default: true,
        description: "background agents that work in parallel and message each other",
        leads: true,
        manifest: gray_subagents::manifest,
        main: gray_subagents::run,
        idle: || false,
    },
    Folded {
        name: "search",
        words: &["browse", "searchapi", "web"],
        default: true,
        description: "look things up on the web",
        leads: true,
        manifest: gray_search::manifest_now,
        main: gray_search::run,
        idle: || false,
    },
    Folded {
        name: "tasks",
        words: &[
            "todo",
            "goal",
            "loop",
            "monitor",
            "gsd",
            "workflows",
            "plan",
            "plannotator",
            "orchestrate",
            "audit-run",
            "widget",
        ],
        default: false,
        description: "",
        leads: false,
        manifest: gray_tasks::manifest_now,
        main: gray_tasks::run,
        idle: || false,
    },
    Folded {
        name: "prompt",
        words: &["custom", "snippets", "snip"],
        default: false,
        description: "",
        leads: false,
        manifest: gray_prompt::manifest_now,
        main: gray_prompt::run,
        idle: || false,
    },
    Folded {
        name: "session",
        words: &["bookmark", "share"],
        default: false,
        description: "",
        leads: false,
        manifest: gray_session::manifest_now,
        main: gray_session::run,
        idle: || false,
    },
    Folded {
        name: "context",
        words: &[
            "cacheopt",
            "context-pin",
            "include",
            "dirty-guard",
            "gh-issues",
        ],
        default: false,
        description: "",
        leads: false,
        manifest: gray_context::manifest_now,
        main: gray_context::run,
        idle: || false,
    },
    Folded {
        name: "git",
        words: &[],
        default: false,
        description: "snapshots, commits, merges and reviews with git",
        leads: true,
        manifest: gray_git::manifest,
        main: gray_git::run,
        idle: || false,
    },
    Folded {
        name: "connect",
        words: &[],
        default: false,
        description: "several accounts for one provider, and what each has left",
        leads: true,
        manifest: gray_connect::manifest::manifest,
        main: gray_connect::app::run,
        idle: || false,
    },
    Folded {
        name: "recall",
        words: &[],
        default: false,
        description: "search what you did in past chats",
        leads: true,
        manifest: gray_recall::cli::manifest,
        main: gray_recall::app::run,
        idle: || false,
    },
    Folded {
        name: "comms",
        words: &[],
        default: false,
        description: "chats message each other, in rooms or directly",
        leads: true,
        manifest: gray_comms::app::manifest_now,
        main: gray_comms::app::run,
        idle: || false,
    },
    Folded {
        name: "mcp",
        words: &[],
        default: true,
        description: "tools from MCP servers",
        leads: true,
        manifest: gray_mcp::manifest,
        main: gray_mcp::app::run,
        idle: gray_mcp::app::idle,
    },
    Folded {
        name: "memory",
        words: &["learn", "harness"],
        default: true,
        description: "curated notes shared across sessions",
        leads: true,
        manifest: gray_memory::app::manifest_now,
        main: gray_memory::app::run,
        idle: || false,
    },
];

impl Folded {
    fn rows(&self, manifest: &Value) -> Vec<Value> {
        let own = manifest["parts"].as_array().cloned().unwrap_or_default();
        let listed = own.iter().any(|p| p["name"] == self.name);
        let lead = (self.leads && !listed).then(
            || json!({"name": self.name, "default": self.default, "description": self.description}),
        );
        lead.into_iter().chain(own).collect()
    }
}

pub struct Room {
    pub folded: &'static Folded,
    pub manifest: Value,
}

pub struct Folds {
    pub on: Vec<Room>,
    pub rows: Vec<Value>,
}

impl Folds {
    pub fn load() -> Self {
        let home = parts::gray_home();
        let lock = std::fs::read_to_string(home.join("plugins/lock.json")).unwrap_or_default();
        Self::from(ALL, &parts::overrides("essentials"), &lock)
    }

    fn from(all: &'static [Folded], chosen: &BTreeMap<String, bool>, lock: &str) -> Self {
        let lock: Value = serde_json::from_str(lock).unwrap_or_default();
        let (mut on, mut rows) = (Vec::new(), Vec::new());
        for folded in all {
            let Ok(manifest) = std::panic::catch_unwind(folded.manifest) else {
                eprintln!(
                    "gray-essentials: the {} part could not describe itself",
                    folded.name
                );
                continue;
            };
            let mut any = false;
            let mut lead = true;
            for mut row in folded.rows(&manifest) {
                let name = row["name"].as_str().unwrap_or("").to_string();
                let enabled = chosen.get(&name).copied().unwrap_or(row["default"] == true);
                row["enabled"] = json!(enabled);
                any |= enabled;
                if folded.leads && name == folded.name {
                    lead = enabled;
                }
                rows.push(row);
            }
            if any && lead && !still_installed(&lock, folded.name) {
                on.push(Room { folded, manifest });
            }
        }
        Self { on, rows }
    }

    pub fn for_word(word: &str) -> Option<(&'static Folded, bool)> {
        ALL.iter().find_map(|f| {
            (f.name == word)
                .then_some((f, false))
                .or_else(|| f.words.contains(&word).then_some((f, true)))
        })
    }

    pub fn declare(&self, base: &mut Value) {
        for room in &self.on {
            add(base, room);
            if room.manifest["protocol"] == "1.3" {
                base["protocol"] = json!("1.3");
            }
        }
        if let Some(list) = base["parts"].as_array_mut() {
            list.extend(self.rows.iter().cloned());
        }
    }
}

pub fn still_installed(lock: &Value, name: &str) -> bool {
    let entry = &lock["plugins"][name];
    entry.is_object() && entry["enabled"] != false && entry["removed"] != true
}

fn list<'a>(base: &'a mut Value, key: &str) -> Option<&'a mut Vec<Value>> {
    let slot = &mut base[key];
    if slot.is_null() {
        *slot = json!([]);
    }
    slot.as_array_mut()
}

fn map<'a>(base: &'a mut Value, key: &str) -> Option<&'a mut Map<String, Value>> {
    let slot = &mut base[key];
    if slot.is_null() {
        *slot = json!({});
    }
    slot.as_object_mut()
}

fn add(base: &mut Value, room: &Room) {
    let (folded, more) = (room.folded, &room.manifest);
    for key in [
        "commands",
        "hooks",
        "required_hooks",
        "capabilities",
        "subcommands",
        "tools",
        "command_labels",
        "composite_rows",
    ] {
        let Some(items) = more[key].as_array().filter(|items| !items.is_empty()) else {
            continue;
        };
        if let Some(all) = list(base, key) {
            for item in items {
                if !all.contains(item) {
                    all.push(item.clone());
                }
            }
        }
    }
    if let Some(words) = list(base, "subcommands")
        && !words.iter().any(|w| w == folded.name)
    {
        words.push(json!(folded.name));
    }
    for key in ["command_descriptions", "turn_local", "command_completions"] {
        if let (Some(all), Some(items)) = (map(base, key), more[key].as_object()) {
            for (name, value) in items {
                all.entry(name.clone()).or_insert_with(|| value.clone());
            }
        }
    }
    if more["widget"] == true {
        base["widget"] = json!(true);
    }
    let words = match &more["completion"] {
        Value::Array(words) => words.clone(),
        _ => Vec::new(),
    };
    for command in more["commands"].as_array().into_iter().flatten() {
        if let (Some(command), Some(all)) = (command.as_str(), map(base, "command_completions")) {
            all.entry(format!("/{}", command.trim_start_matches('/')))
                .or_insert_with(|| json!(words));
        }
    }
    for key in ["pages", "composer_actions"] {
        let mut items = more[key].clone();
        gray_part::address(&mut items, folded.name);
        if let (Some(items), Some(all)) = (
            items.as_array().filter(|items| !items.is_empty()),
            list(base, key),
        ) {
            all.extend(items.iter().cloned());
        }
    }
}
