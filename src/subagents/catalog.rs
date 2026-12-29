//! Model-id catalog and resolver: the Rust twin of `model_catalog()` and
//! `resolve_model()` in the supervisor (`mod`). Both read the same caches
//! under $GRAY_HOME and must agree. The table in this file's tests and the
//! one in tests/test_subagents.py pin the same answers on the same fixture.
//!
//! Sources: `models.json` (API catalog; keys are ids), `provider_models.json`
//! (live listings keyed by URL or `plugin:<plugin>:<provider>`) and
//! `plugins/provider-cache.json` (`models`/`rows` lists under provider
//! entries). `config.json`'s `provider_id` names the configured provider.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Result, bail, ensure};
use serde_json::Value;

/// Candidates named in an error, newest first.
const CANDIDATE_LIMIT: usize = 4;

/// Trailing id segments that mark an effort or speed variant of a model.
const EFFORT_SUFFIXES: [&str; 10] = [
    "off", "minimal", "low", "medium", "high", "xhigh", "max", "fast", "1m", "thinking",
];

/// Sort key, larger is newer: listed by a live provider (models.json is the
/// stale API catalog, so an id only it names ranks below one a provider lists
/// now), then version, non-dated, plain (no effort/speed
/// suffix and no `:` variant), configured provider, provider listings that
/// carry the id, then fewer `/`, `:` and `@` characters.
type Rank = (bool, Vec<u64>, bool, bool, bool, usize, isize);

#[derive(Default)]
struct Known {
    providers: BTreeSet<String>,
    lists: BTreeSet<String>,
}

#[derive(Default)]
struct Catalog {
    ids: BTreeMap<String, Known>,
    /// `provider/id` (lowercased) -> the spellings seen.
    qualified: BTreeMap<String, BTreeSet<String>>,
    configured: Option<String>,
}

impl Catalog {
    fn add(&mut self, mid: &str, provider: Option<&str>, source: Option<&str>) {
        let known = self.ids.entry(mid.to_string()).or_default();
        if let Some(source) = source.filter(|s| !s.is_empty()) {
            known.lists.insert(source.to_string());
        }
        if let Some(provider) = provider.filter(|p| !p.is_empty()) {
            known.providers.insert(provider.to_string());
            let spelled = format!("{provider}/{mid}");
            self.qualified
                .entry(spelled.to_lowercase())
                .or_default()
                .insert(spelled);
        }
    }
}

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Last `sep`-separated segment: `plugin:x:provider` -> `provider`.
fn last_segment(text: &str, sep: char) -> &str {
    text.rsplit(sep).next().unwrap_or("")
}

/// Id from one listing row: `{"id": ...}`, `[id, label]` or a bare string.
pub fn row_model_id(row: &Value) -> Option<&str> {
    let id = match row {
        Value::Object(map) => map.get("id"),
        Value::Array(items) => items.first(),
        other => Some(other),
    }?;
    id.as_str().filter(|s| !s.is_empty())
}

/// Everything the caches under `home` say. Re-read on every call so a
/// refreshed cache is seen without a restart.
fn load(home: &Path) -> Catalog {
    let mut cat = Catalog::default();
    if let Some(Value::Object(models)) = read_json(&home.join("models.json")) {
        for mid in models.keys().filter(|m| !m.is_empty()) {
            cat.add(mid, None, None);
        }
    }
    if let Some(Value::Object(listings)) = read_json(&home.join("provider_models.json")) {
        for (source, value) in &listings {
            let provider = source
                .starts_with("plugin:")
                .then(|| last_segment(source, ':'));
            let rows = match value {
                Value::Object(map) => map.get("rows"),
                other => Some(other),
            };
            if let Some(Value::Array(rows)) = rows {
                for mid in rows.iter().filter_map(row_model_id) {
                    cat.add(mid, provider, Some(source.as_str()));
                }
            }
        }
    }
    let cache = read_json(&home.join("plugins").join("provider-cache.json"));
    if let Some(Value::Object(plugins)) = cache.as_ref().and_then(|c| c.get("plugins")) {
        for (name, entry) in plugins {
            let Some(Value::Array(providers)) = entry.get("providers") else {
                continue;
            };
            for prov in providers {
                let Some(pid) = prov
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                else {
                    continue;
                };
                let source = format!("provider-cache:{name}:{pid}");
                for field in ["models", "rows"] {
                    if let Some(Value::Array(rows)) = prov.get(field) {
                        for mid in rows.iter().filter_map(row_model_id) {
                            cat.add(mid, Some(pid), Some(source.as_str()));
                        }
                    }
                }
            }
        }
    }
    cat.configured = read_json(&home.join("config.json"))
        .as_ref()
        .and_then(|c| c.get("provider_id"))
        .and_then(Value::as_str)
        .map(|p| last_segment(p, ':').to_string())
        .filter(|p| !p.is_empty());
    cat
}

/// Id split on the separators the Python twin splits on, empty pieces dropped.
fn tokens(mid: &str) -> impl Iterator<Item = &str> {
    mid.split(['-', '_', '.', '/', ':', '@', ' '])
        .filter(|t| !t.is_empty())
}

fn is_digits(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit())
}

/// Version numbers: standalone digit tokens, read up to the first 4+ digit
/// token so dates (20251001) and build codes (2603) never count.
/// `claude-haiku-4-5-20251001` is [4, 5]; `claude-haiku-5-5` is [5, 5].
fn version_of(mid: &str) -> Vec<u64> {
    let mut version = Vec::new();
    for digits in tokens(mid).filter_map(version_digits) {
        if digits.len() >= 4 {
            break;
        }
        version.push(digits.parse().unwrap_or(0));
    }
    version
}

/// Digits of one id token that can carry a version: a standalone number (`5`)
/// or letters then digits (`qwen3` -> `3`, `v4` -> `4`). Anything else is not.
fn version_digits(token: &str) -> Option<&str> {
    if is_digits(token) {
        return Some(token);
    }
    let at = token.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = token.split_at(at);
    let letters_only = !letters.is_empty() && letters.bytes().all(|b| b.is_ascii_alphabetic());
    (letters_only && is_digits(digits)).then_some(digits)
}

fn dated(mid: &str) -> bool {
    tokens(mid).any(|t| is_digits(t) && t.len() >= 4)
}

fn plain(mid: &str) -> bool {
    let lower = mid.to_lowercase();
    !mid.contains(':') && !EFFORT_SUFFIXES.contains(&last_segment(&lower, '-'))
}

fn rank(mid: &str, cat: &Catalog) -> Rank {
    let known = &cat.ids[mid];
    let configured = cat
        .configured
        .as_deref()
        .is_some_and(|c| known.providers.contains(c));
    let punctuation = mid.chars().filter(|c| matches!(c, '/' | ':' | '@')).count();
    (
        !known.lists.is_empty(),
        version_of(mid),
        !dated(mid),
        plain(mid),
        configured,
        known.lists.len(),
        -(punctuation as isize),
    )
}

/// Versioned ids that carry `spec` as a whole token: haiku -> claude-haiku-5-5.
fn family_members(cat: &Catalog, spec: &str) -> Vec<String> {
    let low = spec.to_lowercase();
    cat.ids
        .keys()
        .filter(|m| {
            let mid = m.as_str();
            !version_of(mid).is_empty() && tokens(mid).any(|t| t.to_lowercase() == low)
        })
        .cloned()
        .collect()
}

/// The newest of several matches. An unversioned best match, or a tie that
/// no tie-break separates, is an error that lists the newest candidates first.
fn pick_newest(spec: &str, candidates: Vec<String>, cat: &Catalog) -> Result<String> {
    let mut ranked: Vec<(Rank, String)> =
        candidates.into_iter().map(|m| (rank(&m, cat), m)).collect();
    ranked.sort_by(|a, b| b.cmp(a));
    let shown = ranked
        .iter()
        .take(CANDIDATE_LIMIT)
        .map(|(_, m)| m.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let Some((top_rank, top)) = ranked.first() else {
        bail!("unknown model '{spec}' (no catalog match)");
    };
    if version_of(top).is_empty() {
        bail!(
            "unknown model '{spec}' — {} matches and none has a version to pick the newest; did you mean: {shown}",
            ranked.len()
        );
    }
    if ranked.iter().filter(|(r, _)| r == top_rank).count() > 1 {
        bail!("model '{spec}' is ambiguous — newest tied: {shown}; give provider/id");
    }
    Ok(top.clone())
}

/// Exact matches that differ only by letter case: a spelled-out match wins.
fn pick_spelling(spec: &str, options: Vec<String>) -> Result<String> {
    if options.len() == 1 {
        return Ok(options[0].clone());
    }
    let same: Vec<&String> = options.iter().filter(|m| m.as_str() == spec).collect();
    if same.len() == 1 {
        return Ok(same[0].clone());
    }
    let shown: Vec<&str> = options
        .iter()
        .take(CANDIDATE_LIMIT)
        .map(String::as_str)
        .collect();
    bail!(
        "model '{spec}' is ambiguous — spellings: {}",
        shown.join(", ")
    );
}

/// Resolve a requested model against the caches under `home`. A family word
/// (letters only, e.g. `haiku`) picks the newest versioned id carrying it,
/// ahead of any literal row of that name. Otherwise: exact id
/// (case-insensitive), exact `provider/id`, unique prefix, unique substring;
/// several prefix or substring matches pick the newest. An unknown
/// provider-qualified spec and an empty catalog pass through for the child
/// to validate.
pub fn resolve_model(value: &str, home: &Path) -> Result<String> {
    let spec = value.trim();
    ensure!(
        !spec.is_empty() && spec.chars().count() <= 256 && !spec.contains('\0'),
        "model must be a 1-256 character string"
    );
    let cat = load(home);
    if cat.ids.is_empty() {
        return Ok(spec.to_string());
    }
    let low = spec.to_lowercase();
    if spec.bytes().all(|b| b.is_ascii_alphabetic()) {
        let family = family_members(&cat, spec);
        if !family.is_empty() {
            return pick_newest(spec, family, &cat);
        }
    }
    let exact: Vec<String> = cat
        .ids
        .keys()
        .filter(|m| m.to_lowercase() == low)
        .cloned()
        .collect();
    if !exact.is_empty() {
        return pick_spelling(spec, exact);
    }
    if let Some(spellings) = cat.qualified.get(&low) {
        return pick_spelling(spec, spellings.iter().cloned().collect());
    }
    let prefixed: Vec<String> = cat
        .ids
        .keys()
        .filter(|m| m.to_lowercase().starts_with(&low))
        .cloned()
        .collect();
    if prefixed.len() == 1 {
        return Ok(prefixed[0].clone());
    }
    if !prefixed.is_empty() {
        return pick_newest(spec, prefixed, &cat);
    }
    let hits: Vec<String> = cat
        .ids
        .keys()
        .filter(|m| m.to_lowercase().contains(&low))
        .cloned()
        .collect();
    if hits.len() == 1 {
        return Ok(hits[0].clone());
    }
    if !hits.is_empty() {
        return pick_newest(spec, hits, &cat);
    }
    if spec.contains('/') {
        // Provider-qualified spec (plugin providers, e.g. devin-subscription/swe-2)
        // absent from every cache: pass through; the child validates the provider.
        return Ok(spec.to_string());
    }
    bail!("unknown model '{spec}' (no catalog match)");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Mirrored in tests/test_subagents.py: both twins resolve these files
    /// and specs to the same answers.
    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fs::write(
            home.join("models.json"),
            r#"{"claude-haiku-4-5-20251001": {}, "claude-sonnet-9-9": {}, "gpt-4o": {}}"#,
        )
        .unwrap();
        fs::write(
            home.join("provider_models.json"),
            r#"{
                "plugin:claude:claude-subscription": {"fetched_at": 1, "rows": [
                    {"id": "claude-haiku-4-5"}, {"id": "claude-haiku-5-5"},
                    "claude-sonnet-4-6", "claude-opus-4-6-thinking", "claude-opus-4-6-fast"]},
                "https://api.example.test/v1": {"rows": [["claude-sonnet-5-5", "label"]]}
            }"#,
        )
        .unwrap();
        fs::create_dir_all(home.join("plugins")).unwrap();
        fs::write(
            home.join("plugins").join("provider-cache.json"),
            r#"{"plugins": {"opencode-sub": {"providers": [
                {"id": "opencode-zen", "models": ["zen-x-1"]}]}}}"#,
        )
        .unwrap();
        fs::write(
            home.join("config.json"),
            r#"{"provider_id": "claude:claude-subscription"}"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn version_and_dates_parse_like_the_python_twin() {
        assert_eq!(version_of("claude-haiku-4-5-20251001"), vec![4, 5]);
        assert_eq!(version_of("claude-haiku-5-5"), vec![5, 5]);
        assert_eq!(version_of("step-3.5-flash-2603"), vec![3, 5]);
        assert_eq!(version_of("qwen3.8-flash"), vec![3, 8]);
        assert!(version_of("gpt-4o").is_empty());
    }

    #[test]
    fn resolves_the_shared_table() {
        let dir = fixture();
        let home = dir.path();
        let ok = |spec: &str, want: &str| {
            assert_eq!(resolve_model(spec, home).unwrap(), want, "spec {spec:?}");
        };
        ok("haiku", "claude-haiku-5-5");
        ok("Claude-Haiku-5-5", "claude-haiku-5-5");
        ok(
            "claude-subscription/claude-haiku-5-5",
            "claude-subscription/claude-haiku-5-5",
        );
        // claude-sonnet-9-9 is only in models.json (the stale catalog): not picked.
        ok("sonnet", "claude-sonnet-5-5");
        ok("claude-s", "claude-sonnet-5-5");
        ok("zen", "zen-x-1");
        ok("gpt", "gpt-4o");
        ok("haiku-5", "claude-haiku-5-5");
        ok("5-5", "claude-haiku-5-5");
        ok("mystery/model", "mystery/model");
        let err = |spec: &str| resolve_model(spec, home).unwrap_err().to_string();
        let opus = err("opus");
        assert!(opus.contains("ambiguous"), "{opus}");
        assert!(
            opus.contains("claude-opus-4-6-thinking, claude-opus-4-6-fast"),
            "{opus}"
        );
        assert_eq!(err("nope"), "unknown model 'nope' (no catalog match)");
    }

    #[test]
    fn empty_catalog_passes_through_and_validation_still_runs() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(resolve_model("haiku", dir.path()).unwrap(), "haiku");
        assert!(resolve_model("  ", dir.path()).is_err());
        assert!(resolve_model("a\0b", dir.path()).is_err());
    }
}
