use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Result, bail, ensure};
use serde_json::Value;

use super::catalog::{read_json, resolve_model, row_model_id};

/// One enabled plugin provider from `plugins/lock.json` + `<key>-manifest.json`.
struct PluginProvider {
    key: String,
    id: String,
    name: String,
    auth: Vec<String>,
}

/// Provider handles compare case-insensitively, spaces/underscores as '-'.
fn norm_tag(value: &str) -> String {
    value
        .split(|c: char| c.is_whitespace() || c == '_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

/// Enabled plugin providers under `home`: lock.json `plugins` entries marked
/// enabled, crossed with each `<key>-manifest.json`'s `providers[]`.
fn plugin_providers(home: &Path) -> Vec<PluginProvider> {
    let mut out = Vec::new();
    let Some(lock) = read_json(&home.join("plugins").join("lock.json")) else {
        return out;
    };
    let Some(plugins) = lock.get("plugins").and_then(Value::as_object) else {
        return out;
    };
    for (key, entry) in plugins {
        if !entry
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        if !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            continue;
        }
        let Some(manifest) = read_json(&home.join("plugins").join(format!("{key}-manifest.json")))
        else {
            continue;
        };
        let Some(providers) = manifest.get("providers").and_then(Value::as_array) else {
            continue;
        };
        for prov in providers {
            let Some(id) = prov
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let auth = prov
                .get("auth_methods")
                .and_then(Value::as_array)
                .map(|ms| {
                    ms.iter()
                        .filter_map(|a| a.get("id").and_then(Value::as_str))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let name = prov
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(id)
                .to_string();
            out.push(PluginProvider {
                key: key.clone(),
                id: id.to_string(),
                name,
                auth,
            });
        }
    }
    out
}

fn provider_idents(p: &PluginProvider) -> [String; 3] {
    [norm_tag(&p.key), norm_tag(&p.id), norm_tag(&p.name)]
}

/// The provider head of a `provider/model` spec → (providers index, auth).
/// `key:id[:auth]` addresses exactly; a single segment matches a lock key,
/// provider id or display name, exactly or as a unique prefix (`devin`);
/// `name:auth` picks a non-default auth method. `Ok(None)` → no enabled
/// plugin provider matches; the spec is a plain model reference.
fn find_provider(
    provs: &[PluginProvider],
    head: &str,
    home: &Path,
    tail: Option<&str>,
) -> Result<Option<(usize, Option<String>)>> {
    let segs: Vec<&str> = head.split(':').collect();
    let mut found: Option<usize> = None;
    let mut auth: Option<String> = None;
    if segs.len() >= 2 {
        for (i, p) in provs.iter().enumerate() {
            if norm_tag(segs[0]) == norm_tag(&p.key) && norm_tag(segs[1]) == norm_tag(&p.id) {
                found = Some(i);
                if segs.len() > 2 {
                    auth = Some(segs[2..].join(":"));
                }
                break;
            }
        }
    }
    if found.is_none() && segs.len() <= 2 {
        let want = norm_tag(segs[0]);
        if want.is_empty() {
            return Ok(None);
        }
        let mut cand: Vec<usize> = provs
            .iter()
            .enumerate()
            .filter(|(_, p)| provider_idents(p).contains(&want))
            .map(|(i, _)| i)
            .collect();
        if cand.is_empty() {
            cand = provs
                .iter()
                .enumerate()
                .filter(|(_, p)| provider_idents(p).iter().any(|i| i.starts_with(&want)))
                .map(|(i, _)| i)
                .collect();
        }
        if cand.len() > 1 {
            let catalogs = tail.map(|_| provider_catalog_ids(home));
            let tail_low = tail.map(|t| t.trim().to_lowercase());
            let narrowed: Vec<usize> = cand
                .iter()
                .copied()
                .filter(|&i| {
                    let p = &provs[i];
                    let lists = match (&catalogs, &tail_low) {
                        (Some(c), Some(t)) => c
                            .get(&format!("plugin:{}:{}", p.key, p.id))
                            .is_some_and(|m| {
                                m.contains_key(t) || tier_base(t).is_some_and(|b| m.contains_key(b))
                            }),
                        _ => true,
                    };
                    lists && plugin_has_auth(home, p)
                })
                .collect();
            if narrowed.len() == 1 {
                cand = narrowed;
            }
        }
        if cand.len() > 1 {
            let names: Vec<String> = cand
                .iter()
                .map(|&i| format!("{}:{}", provs[i].key, provs[i].id))
                .collect();
            bail!(
                "provider '{}' is ambiguous — matches {}",
                segs[0],
                names.join(", ")
            );
        }
        if let Some(&i) = cand.first() {
            found = Some(i);
            if segs.len() == 2 {
                auth = Some(segs[1].to_string());
            }
        }
    }
    let Some(i) = found else {
        return Ok(None);
    };
    let prov = &provs[i];
    if let Some(a) = auth.as_deref().filter(|a| !a.is_empty()) {
        ensure!(
            prov.auth.is_empty() || prov.auth.iter().any(|m| m == a),
            "unknown auth method '{a}' for {} — declared: {}",
            prov.name,
            prov.auth.join(", ")
        );
        auth = Some(a.to_string());
    } else {
        auth = None;
    }
    Ok(Some((i, auth)))
}

/// provider_models.json → listing source key → {lowercased id: spelled id}.
fn provider_catalog_ids(home: &Path) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let Some(listings) = read_json(&home.join("provider_models.json")) else {
        return out;
    };
    let Some(map) = listings.as_object() else {
        return out;
    };
    for (source, value) in map {
        let table = out.entry(source.clone()).or_default();
        let rows = match value {
            Value::Object(m) => m.get("rows").and_then(Value::as_array),
            other => other.as_array(),
        };
        for mid in rows.into_iter().flatten().filter_map(row_model_id) {
            table.insert(mid.to_lowercase(), mid.to_string());
        }
    }
    out
}

/// The provider_models.json source key for the parent's own provider:
/// `plugin:<lock>:<id>` when config.provider_id is `lock:id`, else base_url.
fn configured_listing_key(home: &Path) -> Option<String> {
    let config = read_json(&home.join("config.json"))?;
    if let Some(pid) = config.get("provider_id").and_then(Value::as_str)
        && pid.contains(':')
    {
        return Some(format!("plugin:{pid}"));
    }
    config
        .get("base_url")
        .and_then(Value::as_str)
        .map(|b| b.trim_end_matches('/'))
        .filter(|b| !b.is_empty())
        .map(str::to_string)
}

/// `swe-2-max` -> `swe-2`: the base id under a trailing thinking-tier
/// suffix, which effort-tiered catalogs never list on their own.
fn tier_base(id: &str) -> Option<&str> {
    const TIERS: [&str; 8] = [
        "-none",
        "-minimal",
        "-low",
        "-medium",
        "-high",
        "-xhigh",
        "-max",
        "-thinking",
    ];
    TIERS
        .iter()
        .find_map(|t| id.strip_suffix(t))
        .filter(|b| !b.is_empty())
}

pub fn provider_identity_env(provider_id: &str, home: &Path) -> Vec<(String, String)> {
    let provs = plugin_providers(home);
    match find_provider(&provs, provider_id, home, None) {
        Ok(Some((i, auth))) => {
            let prov = &provs[i];
            let auth = auth.unwrap_or_else(|| prov.auth.first().cloned().unwrap_or_default());
            provider_env(prov, &auth)
        }
        _ => vec![
            ("GRAY_PROVIDER_ID".to_string(), provider_id.to_string()),
            ("GRAY_CREDENTIAL_SOURCE".to_string(), "plugin".to_string()),
        ],
    }
}

/// A spawn routed onto a plugin provider: the bare model id for the child's
/// GRAY_MODEL plus the provider-identity env its connection needs. An empty
/// `env` means the child keeps the parent's provider.
#[derive(Debug)]
pub struct Route {
    pub model: String,
    pub env: Vec<(String, String)>,
    pub label: String,
    /// `gray --provider` id for a connected provider that is not a plugin.
    pub provider: Option<String>,
}

struct Connected {
    id: String,
    name: String,
    models: BTreeMap<String, String>,
}

impl Connected {
    fn route(&self, model: &str) -> Route {
        Route {
            model: model.to_string(),
            env: Vec::new(),
            label: format!("{} · {model}", self.name),
            provider: Some(self.id.clone()),
        }
    }
}

/// Twin of the supervisor's `connected_providers()`.
fn connected_providers(home: &Path) -> Vec<Connected> {
    let Ok(out) = std::process::Command::new(super::narrow::gray_binary())
        .arg("--dump-models")
        .env("GRAY_HOME", home)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let dump: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    dump["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["connected"] == true && p["kind"] != "plugin")
        .filter_map(|p| {
            let id = p["id"].as_str()?;
            Some(Connected {
                id: id.to_string(),
                name: p["name"].as_str().unwrap_or(id).to_string(),
                models: p["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m["id"].as_str())
                    .map(|m| (m.to_lowercase(), m.to_string()))
                    .collect(),
            })
        })
        .collect()
}

fn named_provider<'a>(spec: &'a str, others: &'a [Connected]) -> Option<(&'a Connected, &'a str)> {
    others
        .iter()
        .flat_map(|p| [p.id.clone(), p.name.clone(), norm_tag(&p.name)].map(|tag| (p, tag)))
        .filter(|(_, tag)| {
            spec.get(..tag.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(tag))
                && spec[tag.len()..].starts_with('/')
        })
        .max_by_key(|(_, tag)| tag.len())
        .map(|(p, tag)| (p, spec[tag.len() + 1..].trim()))
}

fn listing_provider(spec: &str, want: &str, others: &[Connected]) -> Result<Option<Route>> {
    let hits: Vec<(&Connected, &String)> = others
        .iter()
        .filter_map(|p| p.models.get(want).map(|m| (p, m)))
        .collect();
    if hits.len() > 1 {
        let choices: Vec<String> = hits.iter().map(|(p, m)| format!("{}/{m}", p.id)).collect();
        bail!(
            "model '{spec}' is ambiguous across providers — give provider/model: {}",
            choices.join(", ")
        );
    }
    Ok(hits.first().map(|(p, m)| p.route(m)))
}

fn provider_env(prov: &PluginProvider, auth: &str) -> Vec<(String, String)> {
    vec![
        (
            "GRAY_PROVIDER_ID".to_string(),
            format!("{}:{}", prov.key, prov.id),
        ),
        (
            "GRAY_AUTH_REF".to_string(),
            format!("plugin:{}:{}:{}", prov.key, prov.id, auth),
        ),
        ("GRAY_CREDENTIAL_SOURCE".to_string(), "plugin".to_string()),
    ]
}

/// The routing twin of the supervisor's `resolve_route()`: a `provider/model`
/// spec whose head names an enabled plugin provider yields the bare id plus
/// the provider env; a bare spec resolved to an id found in exactly one
/// plugin provider's catalog (and not the parent's own) routes the same way,
/// and several provider hits are an error listing provider/model choices.
fn plugin_has_auth(home: &Path, prov: &PluginProvider) -> bool {
    let Some(keys) = read_json(&home.join("auth.json")) else {
        return true;
    };
    let Some(map) = keys.as_object() else {
        return true;
    };
    if prov.auth.is_empty() || prov.auth.iter().any(|a| a == "local") {
        return true;
    }
    let prefix = format!("plugin:{}:{}:", prov.key, prov.id);
    map.iter().any(|(k, v)| {
        k.starts_with(&prefix)
            && !matches!(v, Value::Null)
            && v.as_str().is_none_or(|s| !s.is_empty())
    })
}

pub fn resolve_route(value: &str, home: &Path) -> Result<Route> {
    let spec = value.trim();
    ensure!(
        !spec.is_empty() && spec.chars().count() <= 256 && !spec.contains('\0'),
        "model must be a 1-256 character string"
    );
    if let Some((head, tail)) = spec.split_once('/') {
        let provs = plugin_providers(home);
        if let Some((i, auth)) = find_provider(&provs, head, home, Some(tail))? {
            let prov = &provs[i];
            let skip_unauthed_or_own = if !head.contains(':') {
                let catalogs = provider_catalog_ids(home);
                let own = configured_listing_key(home);
                let prov_key = format!("plugin:{}:{}", prov.key, prov.id);
                let tail_low = tail.trim().to_lowercase();
                let tail_in_prov = catalogs.get(&prov_key).is_some_and(|t| {
                    t.contains_key(&tail_low)
                        || tier_base(&tail_low).is_some_and(|b| t.contains_key(b))
                });
                let in_own_not_plugin = own.as_deref().is_some_and(|o| {
                    catalogs
                        .get(o)
                        .is_some_and(|t| t.contains_key(&spec.to_lowercase()))
                        && !tail_in_prov
                });
                !plugin_has_auth(home, prov) || in_own_not_plugin
            } else {
                false
            };
            if !skip_unauthed_or_own {
                let tail = tail.trim();
                ensure!(
                    !tail.is_empty(),
                    "model spec '{spec}' names provider '{head}' but no model id"
                );
                let auth = auth.unwrap_or_else(|| prov.auth.first().cloned().unwrap_or_default());
                return Ok(Route {
                    model: tail.to_string(),
                    env: provider_env(prov, &auth),
                    label: format!("{} · {tail}", prov.name),
                    provider: None,
                });
            }
        }
        let catalogs = provider_catalog_ids(home);
        let own_ids = configured_listing_key(home)
            .and_then(|own| catalogs.get(&own).cloned())
            .unwrap_or_default();
        let others = if own_ids.contains_key(&spec.to_lowercase()) {
            Vec::new()
        } else {
            connected_providers(home)
        };
        if let Some((p, model)) = named_provider(spec, &others) {
            ensure!(
                !model.is_empty(),
                "model spec '{spec}' names provider '{}' but no model id",
                p.name
            );
            return Ok(p.route(model));
        }
        let resolved = resolve_model(spec, home)?;
        let want = resolved.to_lowercase();
        let in_own = own_ids.contains_key(&want);
        if !in_own {
            let hits: Vec<(&PluginProvider, String)> = provs
                .iter()
                .filter(|p| plugin_has_auth(home, p))
                .filter_map(|p| {
                    catalogs
                        .get(&format!("plugin:{}:{}", p.key, p.id))
                        .and_then(|t| t.get(&want))
                        .map(|spelled| (p, spelled.clone()))
                })
                .collect();
            if hits.len() == 1 {
                let (prov, spelled) = &hits[0];
                let auth = prov.auth.first().cloned().unwrap_or_default();
                return Ok(Route {
                    model: spelled.clone(),
                    env: provider_env(prov, &auth),
                    label: format!("{} · {spelled}", prov.name),
                    provider: None,
                });
            }
            if hits.len() > 1 {
                let choices = hits
                    .iter()
                    .map(|(p, s)| format!("{}/{s}", p.id))
                    .collect::<Vec<_>>()
                    .join(", ");
                bail!(
                    "model '{spec}' is ambiguous across providers — give provider/model: {choices}"
                );
            }
            if let Some(route) = listing_provider(spec, &want, &others)? {
                return Ok(route);
            }
            if !others.is_empty() && !own_ids.is_empty() {
                let known: Vec<&str> = provs
                    .iter()
                    .filter(|p| plugin_has_auth(home, p))
                    .map(|p| p.key.as_str())
                    .chain(others.iter().map(|p| p.id.as_str()))
                    .collect();
                bail!(
                    "no connected provider matches '{spec}' — connected: {}",
                    known.join(", ")
                );
            }
        }
        return Ok(Route {
            model: resolved,
            env: Vec::new(),
            label: String::new(),
            provider: None,
        });
    }
    let catalogs = provider_catalog_ids(home);
    let resolved = resolve_model(spec, home).or_else(|err| {
        // An unlisted tier id whose base some provider lists is real.
        let low = spec.to_lowercase();
        tier_base(&low)
            .filter(|b| catalogs.values().any(|t| t.contains_key(*b)))
            .map(|_| spec.to_string())
            .ok_or(err)
    })?;
    let want = resolved.to_lowercase();
    if let Some(own) = configured_listing_key(home)
        && catalogs.get(&own).is_some_and(|t| t.contains_key(&want))
    {
        return Ok(Route {
            model: resolved,
            env: Vec::new(),
            label: String::new(),
            provider: None,
        });
    }
    let provs = plugin_providers(home);
    let lookup = |id: &str| -> Vec<(&PluginProvider, String)> {
        let all_hits: Vec<(&PluginProvider, String)> = provs
            .iter()
            .filter_map(|p| {
                catalogs
                    .get(&format!("plugin:{}:{}", p.key, p.id))
                    .and_then(|t| t.get(id))
                    .map(|spelled| (p, spelled.clone()))
            })
            .collect();
        let authed: Vec<(&PluginProvider, String)> = all_hits
            .iter()
            .filter(|(p, _)| plugin_has_auth(home, p))
            .cloned()
            .collect();
        if authed.is_empty() { all_hits } else { authed }
    };
    let mut hits = lookup(&want);
    // Tier ids (`swe-2-max`) are not listed: providers like Devin list the
    // base model once and pick the tier from effort. Route a tier id by
    // its base, but send the full id as typed.
    if hits.is_empty()
        && let Some(base) = tier_base(&want)
        && !configured_listing_key(home)
            .is_some_and(|own| catalogs.get(&own).is_some_and(|t| t.contains_key(base)))
    {
        hits = lookup(base)
            .into_iter()
            .map(|(p, _)| (p, resolved.clone()))
            .collect();
    }
    if hits.is_empty()
        && !configured_listing_key(home).is_some_and(|own| {
            tier_base(&want)
                .is_some_and(|base| catalogs.get(&own).is_some_and(|t| t.contains_key(base)))
        })
        && let Some(route) = listing_provider(spec, &want, &connected_providers(home))?
    {
        return Ok(route);
    }
    match hits.len() {
        0 => Ok(Route {
            model: resolved,
            env: Vec::new(),
            label: String::new(),
            provider: None,
        }),
        1 => {
            let (prov, spelled) = hits.into_iter().next().unwrap();
            let auth = prov.auth.first().cloned().unwrap_or_default();
            Ok(Route {
                label: format!("{} · {spelled}", prov.name),
                provider: None,
                env: provider_env(prov, &auth),
                model: spelled,
            })
        }
        _ => {
            let choices: Vec<String> = hits.iter().map(|(p, s)| format!("{}/{s}", p.id)).collect();
            bail!(
                "model '{spec}' is ambiguous across providers — give provider/model: {}",
                choices.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Plugin-provider fixture for resolve_route: lock.json + manifests +
    /// listings + a claude parent; devin-subscription owns the swe-2 family.
    /// Same scenario as tests/test_subagents.py's write_provider_home.
    fn provider_home() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let plugins = home.join("plugins");
        fs::create_dir_all(&plugins).unwrap();
        fs::write(
            plugins.join("lock.json"),
            r#"{"schema": 1, "plugins": {
                "devin-sub": {"enabled": true},
                "claude": {"enabled": true},
                "other-sub": {"enabled": true},
                "dead-sub": {"enabled": false}}}"#,
        )
        .unwrap();
        for (key, pid, name, auth) in [
            (
                "devin-sub",
                "devin-subscription",
                "Devin subscription",
                "devin-login",
            ),
            (
                "claude",
                "claude-subscription",
                "Claude subscription",
                "claude-login",
            ),
            (
                "other-sub",
                "other-subscription",
                "Other subscription",
                "other-login",
            ),
            (
                "dead-sub",
                "dead-subscription",
                "Dead subscription",
                "dead-login",
            ),
        ] {
            fs::write(
                plugins.join(format!("{key}-manifest.json")),
                format!(
                    r#"{{"providers": [{{"id": "{pid}", "name": "{name}",
                        "auth_methods": [{{"id": "{auth}"}}]}}]}}"#
                ),
            )
            .unwrap();
        }
        fs::write(
            home.join("provider_models.json"),
            r#"{
                "plugin:devin-sub:devin-subscription": {"rows": [{"id": "swe-2"}, {"id": "swe-2-max"}, {"id": "duo-1"}]},
                "plugin:claude:claude-subscription": {"rows": [{"id": "claude-haiku-5-5"}]},
                "plugin:other-sub:other-subscription": {"rows": [{"id": "duo-1"}]},
                "plugin:dead-sub:dead-subscription": {"rows": [{"id": "ghost-1"}]}
            }"#,
        )
        .unwrap();
        fs::write(
            home.join("config.json"),
            r#"{"provider_id": "claude:claude-subscription",
                "auth_ref": "plugin:claude:claude-subscription:claude-login",
                "base_url": "https://127.0.0.1:1/"}"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn qualified_plugin_provider_routes_to_child_env() {
        let dir = provider_home();
        let route = resolve_route("devin-subscription/swe-2", dir.path()).unwrap();
        assert_eq!(route.model, "swe-2");
        assert_eq!(route.label, "Devin subscription · swe-2");
        assert_eq!(
            route.env,
            vec![
                (
                    "GRAY_PROVIDER_ID".to_string(),
                    "devin-sub:devin-subscription".to_string()
                ),
                (
                    "GRAY_AUTH_REF".to_string(),
                    "plugin:devin-sub:devin-subscription:devin-login".to_string()
                ),
                ("GRAY_CREDENTIAL_SOURCE".to_string(), "plugin".to_string()),
            ]
        );
    }

    #[test]
    fn provider_alias_and_named_auth_route() {
        let dir = provider_home();
        let route = resolve_route("devin/swe-2-max", dir.path()).unwrap();
        assert_eq!(route.model, "swe-2-max");
        assert_eq!(route.env[0].1, "devin-sub:devin-subscription");
        let route =
            resolve_route("devin-sub:devin-subscription:devin-login/swe-2", dir.path()).unwrap();
        assert_eq!(route.model, "swe-2");
        assert_eq!(
            route.env[1].1,
            "plugin:devin-sub:devin-subscription:devin-login"
        );
    }

    #[test]
    fn bare_id_unique_to_one_plugin_provider_routes() {
        let dir = provider_home();
        let route = resolve_route("swe-2", dir.path()).unwrap();
        assert_eq!(route.model, "swe-2");
        assert_eq!(route.env[0].1, "devin-sub:devin-subscription");
    }

    #[test]
    fn same_provider_and_unroutable_specs_get_no_env() {
        let dir = provider_home();
        let route = resolve_route("claude-haiku-5-5", dir.path()).unwrap();
        assert_eq!(route.model, "claude-haiku-5-5");
        assert!(route.env.is_empty());
        // Disabled plugins are not routes: ghost-1 resolves, no env.
        let route = resolve_route("ghost-1", dir.path()).unwrap();
        assert!(route.env.is_empty());
        // A provider/id naming no plugin provider passes through as a model id.
        let route = resolve_route("mystery/model", dir.path()).unwrap();
        assert_eq!(route.model, "mystery/model");
        assert!(route.env.is_empty());
    }

    #[test]
    fn unlisted_tier_id_routes_by_its_base() {
        let dir = provider_home();
        let route = resolve_route("swe-2-high", dir.path()).unwrap();
        assert_eq!(route.model, "swe-2-high");
        assert_eq!(route.env[0].1, "devin-sub:devin-subscription");
        // A tier of a model nobody lists stays an unknown model.
        assert!(resolve_route("nope-9-max", dir.path()).is_err());
    }

    #[test]
    fn bare_id_ambiguous_across_providers_errors() {
        let dir = provider_home();
        let err = resolve_route("duo-1", dir.path()).unwrap_err().to_string();
        assert!(err.contains("ambiguous across providers"), "{err}");
        assert!(err.contains("devin-subscription/duo-1"), "{err}");
        assert!(err.contains("other-subscription/duo-1"), "{err}");
        let err = resolve_route("devin-subscription:bogus/swe-2", dir.path())
            .unwrap_err()
            .to_string();
        assert!(err.contains("unknown auth method 'bogus'"), "{err}");
    }

    #[test]
    fn unauthenticated_plugin_does_not_hijack_gateway_model_id() {
        let dir = provider_home();
        let home = dir.path();
        fs::write(
            home.join("plugins/other-sub-manifest.json"),
            r#"{"providers": [{"id": "deepseek", "name": "DeepSeek",
                "auth_methods": [{"id": "deepseek-api-key"}]}]}"#,
        )
        .unwrap();
        fs::write(
            home.join("auth.json"),
            r#"{"commandcode": "k", "plugin:claude:claude-subscription:claude-login": "c"}"#,
        )
        .unwrap();
        fs::write(
            home.join("config.json"),
            r#"{"base_url": "https://api.commandcode.ai/provider/v1"}"#,
        )
        .unwrap();
        fs::write(
            home.join("provider_models.json"),
            r#"{
                "https://api.commandcode.ai/provider/v1": {"rows": ["deepseek/deepseek-v4.1-flash"]},
                "plugin:other-sub:deepseek": {"rows": ["deepseek-chat"]},
                "plugin:claude:claude-subscription": {"rows": ["claude-haiku-5-5"]}
            }"#,
        )
        .unwrap();
        let route = resolve_route("deepseek/deepseek-v4.1-flash", home).unwrap();
        assert_eq!(route.model, "deepseek/deepseek-v4.1-flash");
        assert!(route.env.is_empty());
        let unlisted = resolve_route("deepseek/new-model", home).unwrap();
        assert_eq!(unlisted.model, "deepseek/new-model");
        assert!(unlisted.env.is_empty());
        let authed = resolve_route("claude/claude-haiku-5-5", home).unwrap();
        assert_eq!(authed.model, "claude-haiku-5-5");
        assert_eq!(authed.env[0].1, "claude:claude-subscription");
    }
}
