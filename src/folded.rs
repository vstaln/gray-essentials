//! Plugins that became part of Essentials.
//!
//! Each one keeps its own code under `parts/`, its settings, its saved data,
//! its tool names and its commands. What it declares to Gray is added to what
//! Essentials declares here; running it is the work of `hub.rs`.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::parts;

pub struct Folded {
    /// The plugin's old name: also its part and the word after `gray`.
    pub name: &'static str,
    /// Other first words it answers to, passed on as typed: its own parts, and
    /// what Gray runs it with.
    pub words: &'static [&'static str],
    /// For a plugin without parts of its own. With them, its manifest lists them.
    pub default: bool,
    pub description: &'static str,
    /// Its own parts need `name` to be on as well.
    pub leads: bool,
    pub manifest: fn() -> Value,
    pub main: fn(Vec<String>),
    /// Whether there is anything to run in this folder before it is called.
    pub idle: fn() -> bool,
}

pub const ALL: &[Folded] = &[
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

/// Fields of a part's manifest that are either added below or only say who it
/// is. A test fails when a part declares something else, so that nothing it
/// offers gets lost here.
#[cfg(test)]
const KNOWN: &[&str] = &[
    "name",
    "version",
    "protocol",
    "description",
    "parts",
    "sidecar_args",
    "tools",
    "commands",
    "command_descriptions",
    "turn_local",
    "command_completions",
    "completion",
    "hooks",
    "required_hooks",
    "capabilities",
    "pages",
    "composer_actions",
    "command_labels",
    "composite_rows",
    "subcommands",
    "widget",
];

impl Folded {
    /// The rows this plugin has in the list of parts.
    fn rows(&self, manifest: &Value) -> Vec<Value> {
        let own = manifest["parts"].as_array().cloned().unwrap_or_default();
        let listed = own.iter().any(|p| p["name"] == self.name);
        let lead = (self.leads && !listed).then(
            || json!({"name": self.name, "default": self.default, "description": self.description}),
        );
        lead.into_iter().chain(own).collect()
    }
}

/// One plugin that is switched on, with what it declares.
pub struct Room {
    pub folded: &'static Folded,
    pub manifest: Value,
}

pub struct Folds {
    pub on: Vec<Room>,
    /// Every part, switched on or not, for the list people choose from.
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

    /// Who answers `gray <word>`: the plugin, and whether it expects the word.
    pub fn for_word(word: &str) -> Option<(&'static Folded, bool)> {
        ALL.iter().find_map(|f| {
            (f.name == word)
                .then_some((f, false))
                .or_else(|| f.words.contains(&word).then_some((f, true)))
        })
    }

    /// Add what the plugins declare to what Essentials declares.
    pub fn declare(&self, base: &mut Value) {
        for room in &self.on {
            add(base, room);
            // Gray asks for the tools again and again only in this version.
            if room.manifest["protocol"] == "1.3" {
                base["protocol"] = json!("1.3");
            }
        }
        if let Some(list) = base["parts"].as_array_mut() {
            list.extend(self.rows.iter().cloned());
        }
    }
}

/// The plugin from before is still there and on, so it does the work and the
/// part waits. Otherwise every tool, command and note would come twice.
fn still_installed(lock: &Value, name: &str) -> bool {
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
    // Gray offers `completion` for every command without a list of its own.
    // Here each command needs one, or it would be offered Essentials' words.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn load(chosen: &[(&str, bool)], lock: Value) -> Folds {
        let chosen = chosen.iter().map(|(n, on)| (n.to_string(), *on)).collect();
        Folds::from(ALL, &chosen, &lock.to_string())
    }

    fn names(folds: &Folds) -> Vec<&str> {
        folds.on.iter().map(|r| r.folded.name).collect()
    }

    #[test]
    fn nothing_a_part_declares_is_lost() {
        for folded in ALL {
            let manifest = (folded.manifest)();
            for key in manifest.as_object().unwrap().keys() {
                assert!(
                    KNOWN.contains(&key.as_str()),
                    "{}: `{key}` is not carried into Essentials",
                    folded.name
                );
            }
        }
    }

    #[test]
    fn every_word_a_part_claims_reaches_it() {
        for folded in ALL {
            let manifest = (folded.manifest)();
            let rows = folded.rows(&manifest);
            let own = rows.iter().filter_map(|row| row["name"].as_str());
            let claimed = manifest["subcommands"].as_array().into_iter().flatten();
            for word in own.chain(claimed.filter_map(Value::as_str)) {
                let owner = Folds::for_word(word).map(|(owner, _)| owner.name);
                assert_eq!(owner, Some(folded.name), "gray essentials {word}");
            }
        }
    }

    #[test]
    fn no_two_parts_share_a_name() {
        let mut seen = std::collections::BTreeSet::new();
        let own = crate::PARTS.iter().map(|p| p.name.to_string());
        let folded = load(&[], json!({})).rows;
        let folded = folded
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string());
        for name in own.chain(folded) {
            assert!(seen.insert(name.clone()), "two parts are called {name}");
        }
    }

    #[test]
    fn a_part_waits_while_its_old_plugin_is_installed() {
        assert!(names(&load(&[], json!({}))).contains(&"memory"));
        let lock = |entry: Value| json!({"schema": 1, "plugins": {"memory": entry}});
        let waits = load(&[], lock(json!({"enabled": true})));
        assert!(!names(&waits).contains(&"memory"));
        assert!(waits.rows.iter().any(|r| r["name"] == "memory"));
        for gone in [
            json!({"enabled": false}),
            json!({"enabled": true, "removed": true}),
        ] {
            assert!(names(&load(&[], lock(gone))).contains(&"memory"));
        }
    }

    #[test]
    fn switching_a_plugin_off_takes_everything_it_offers_away() {
        let mut with = json!({"parts": [], "tools": [], "commands": []});
        load(&[], json!({})).declare(&mut with);
        assert!(
            with["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "memory")
        );
        assert!(
            with["subcommands"]
                .as_array()
                .unwrap()
                .contains(&json!("memory"))
        );
        assert_eq!(with["pages"][0]["argv"], json!(["memory", "page"]));

        let mut without = json!({"parts": [], "tools": [], "commands": []});
        load(&[("memory", false), ("learn", true)], json!({})).declare(&mut without);
        assert!(
            without["tools"]
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["name"] != "memory")
        );
        assert!(
            without["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "memory")
        );
    }
}
