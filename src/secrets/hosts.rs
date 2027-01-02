use std::path::PathBuf;

use serde_json::{Map, Value, json};

use super::curl::{self, Rule};
use crate::{folded, parts};

const OLD_PLUGIN: &str = "latchkey";
const BEARER: &str = "Authorization: Bearer ";

pub const USAGE: &str =
    "  host                                       where curl gets a key by itself
  host HOST NAME [--header 'X-Api-Key: ']    send secret NAME to HOST with curl
  host HOST --env VAR [--header ...]         the same with a variable from your shell
  host HOST --off                            stop";

#[derive(Clone)]
pub enum Source {
    Secret(String),
    Env(String),
    Key(String),
}

#[derive(Clone)]
pub struct Entry {
    pub host: String,
    pub header: String,
    prefix: String,
    pub source: Source,
    at: usize,
}

impl Entry {
    fn read(at: usize, host: &str, spec: &Value) -> Option<Self> {
        let text = |key: &str| spec[key].as_str().map(str::to_string);
        let env = text("key_env").filter(|var| filled(var) || spec["key"].is_null());
        Some(Self {
            host: host.to_string(),
            header: text("header").unwrap_or_else(|| "Authorization".to_string()),
            prefix: text("prefix").unwrap_or_default(),
            source: text("secret")
                .map(Source::Secret)
                .or_else(|| env.map(Source::Env))
                .or_else(|| text("key").map(Source::Key))?,
            at,
        })
    }

    pub fn value(&self) -> Option<String> {
        match &self.source {
            Source::Secret(_) => None,
            Source::Env(var) => std::env::var(var).ok(),
            Source::Key(key) => Some(key.clone()),
        }
        .filter(|value| !value.is_empty())
    }

    #[cfg(unix)]
    pub fn variable(&self) -> String {
        match &self.source {
            Source::Secret(name) => name.clone(),
            _ => format!("GRAY_HOST_KEY_{}", self.at),
        }
    }

    fn usable(&self) -> bool {
        let token = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
        curl::is_valid_host(&self.host)
            && !self.header.is_empty()
            && self.header.chars().all(token)
            && !self.prefix.contains(['\n', '\r'])
    }
}

fn filled(var: &str) -> bool {
    std::env::var(var).is_ok_and(|value| !value.is_empty())
}

fn path() -> PathBuf {
    parts::gray_home().join("secrets").join("hosts.json")
}

fn read() -> Map<String, Value> {
    let old = parts::gray_home().join(OLD_PLUGIN).join("config.json");
    let text = std::fs::read_to_string(path()).or_else(|_| std::fs::read_to_string(old));
    let all: Value = serde_json::from_str(&text.unwrap_or_default()).unwrap_or_default();
    all["hosts"].as_object().cloned().unwrap_or_default()
}

pub fn all() -> Vec<Entry> {
    let lock = std::fs::read_to_string(parts::gray_home().join("plugins/lock.json"));
    let lock = serde_json::from_str(&lock.unwrap_or_default()).unwrap_or_default();
    if folded::still_installed(&lock, OLD_PLUGIN) {
        return Vec::new();
    }
    read()
        .iter()
        .enumerate()
        .filter_map(|(at, (host, spec))| Entry::read(at, host, spec))
        .collect()
}

pub fn values() -> Vec<(String, String)> {
    all()
        .into_iter()
        .filter_map(|entry| Some((entry.host.clone(), entry.value()?)))
        .collect()
}

pub fn add_keys(
    command: &str,
    written: impl Fn(&Entry) -> Option<String>,
) -> Option<(String, Vec<Entry>)> {
    if !command.contains("curl") {
        return None;
    }
    let (rules, entries): (Vec<Rule>, Vec<Entry>) = all()
        .into_iter()
        .filter(Entry::usable)
        .filter_map(|entry| {
            let rule = Rule {
                host: entry.host.clone(),
                header: entry.header.clone(),
                argument: written(&entry)?,
            };
            Some((rule, entry))
        })
        .unzip();
    let (command, used) = curl::inject(command, &rules)?;
    Some((
        command,
        used.into_iter().map(|at| entries[at].clone()).collect(),
    ))
}

#[cfg(unix)]
pub fn from_variable(entry: &Entry) -> String {
    let mut before = String::new();
    for c in format!("{}: {}", entry.header, entry.prefix).chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            before.push('\\');
        }
        before.push(c);
    }
    format!("\"{before}${{{}}}\"", entry.variable())
}

#[cfg(not(unix))]
pub fn as_text(entry: &Entry) -> Option<String> {
    let line = format!("{}: {}{}", entry.header, entry.prefix, entry.value()?);
    Some(format!("'{}'", line.replace('\'', r"'\''")))
}

pub fn prompt() -> Option<String> {
    let hosts: Vec<String> = all()
        .into_iter()
        .filter(Entry::usable)
        .map(|entry| entry.host)
        .collect();
    (!hosts.is_empty()).then(|| {
        format!(
            "curl gets its key by itself for {}; write those calls without one.",
            hosts.join(", ")
        )
    })
}

pub fn table(set: impl Fn(&str) -> bool) -> Option<String> {
    let rows: Vec<String> = all()
        .iter()
        .map(|entry| {
            let (from, set) = match &entry.source {
                Source::Secret(name) => (name.clone(), set(name)),
                Source::Env(var) => (format!("${var}"), entry.value().is_some()),
                Source::Key(_) => ("a key in the file".to_string(), entry.value().is_some()),
            };
            let note = match (entry.usable(), set) {
                (false, _) => "  never used: write just the host name, like api.example.com",
                (_, false) => "  not set",
                _ => "",
            };
            format!("{}  {}  {from}{note}", entry.host, entry.header)
        })
        .collect();
    (!rows.is_empty()).then(|| format!("Sent with curl:\n{}", rows.join("\n")))
}

fn save(hosts: Map<String, Value>) -> Result<(), String> {
    let path = path();
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let body = serde_json::to_vec_pretty(&json!({"hosts": hosts})).unwrap_or_default();
    let write = || -> std::io::Result<()> {
        #[cfg(unix)]
        {
            super::util::ensure_private_dir(&super::util::state_dir())?;
            super::util::write_private(&tmp, &body)?;
        }
        #[cfg(not(unix))]
        {
            std::fs::create_dir_all(parts::gray_home().join("secrets"))?;
            std::fs::write(&tmp, &body)?;
        }
        std::fs::rename(&tmp, &path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not save {}: {e}", path.display())
    })
}

fn source(words: &[&str]) -> Option<(&'static str, String)> {
    match words {
        ["--env", var] => Some(("key_env", (*var).to_string())),
        [name] if !name.starts_with('-') && cfg!(unix) => Some(("secret", (*name).to_string())),
        _ => None,
    }
}

pub fn cli(args: &[String], set: impl Fn(&str) -> bool) -> i32 {
    let mut words: Vec<&str> = args.iter().map(String::as_str).collect();
    let header = match words.iter().position(|w| *w == "--header") {
        Some(at) if at + 1 < words.len() => {
            let header = words[at + 1];
            words.drain(at..at + 2);
            header
        }
        _ => BEARER,
    };
    let Some((host, rest)) = words.split_first() else {
        let none = "curl gets no keys by itself yet".to_string();
        println!("{}", table(set).unwrap_or(none));
        return 0;
    };
    let mut hosts = read();
    if rest == ["--off"] {
        if hosts.remove(*host).is_none() {
            eprintln!("{host} isn't listed");
            return 1;
        }
    } else {
        let (Some((key, from)), Some((name, prefix))) = (source(rest), header.split_once(':'))
        else {
            eprintln!("usage: gray secrets\n{USAGE}");
            return 2;
        };
        let mut spec = json!({"header": name.trim(), "prefix": prefix.trim_start()});
        spec[key] = json!(from);
        if !Entry::read(0, host, &spec).is_some_and(|entry| entry.usable()) {
            eprintln!(
                "write just the host name, like api.example.com, and a header like 'X-Api-Key: '"
            );
            return 2;
        }
        if key == "secret" && !set(&from) {
            eprintln!("{from} isn't saved yet: gray secrets set {from}");
        }
        hosts.insert((*host).to_string(), spec);
    }
    match save(hosts) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
