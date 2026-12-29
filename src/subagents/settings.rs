use anyhow::Result;
use serde_json::{Value, json};
use std::io;

use super::catalog;
use crate::paths;

const EFFORTS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

pub fn settings(
    model: Option<String>,
    cap: Option<u32>,
    effort: Option<String>,
    context: Option<String>,
) -> Result<Value> {
    let path = paths::gray_home().join("subagents/settings.json");
    let mut value: Value = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({"max_running":128,"model":null}),
        Err(e) => return Err(e.into()),
    };
    anyhow::ensure!(value.is_object(), "settings must be an object");
    let changed = model.is_some() || cap.is_some() || effort.is_some() || context.is_some();
    // "none"/"inherit"/"default" clear a field back to unset (inherit).
    let clears = |v: &str| {
        matches!(
            v.trim().to_lowercase().as_str(),
            "" | "none" | "null" | "inherit" | "default"
        )
    };
    if let Some(model) = model {
        value["model"] = if clears(&model) {
            Value::Null
        } else {
            json!(resolve_model(&model)?)
        };
    }
    if let Some(effort) = effort {
        value["effort"] = if clears(&effort) {
            Value::Null
        } else {
            json!(check_effort(&effort)?)
        };
    }
    if let Some(context) = context {
        value["context"] = if clears(&context) {
            Value::Null
        } else {
            json!(check_context(&context)?)
        };
    }
    if let Some(cap) = cap {
        anyhow::ensure!((1..=1024).contains(&cap), "max-running must be 1–1024");
        value["max_running"] = json!(cap);
    }
    if changed {
        let bytes = format!("{}\n", serde_json::to_string_pretty(&value)?);
        paths::write_private(&path, bytes.as_bytes())?;
    }
    Ok(value)
}

/// A context ceiling as GRAY_COMPACT_AT takes it: "auto", or a token count
/// like "90k" / "300k" / "1.5m" / "90000" — normalized to lowercase. The
/// supervisor twin is `clean_context` in mod; both must agree.
pub fn check_context(value: &str) -> Result<String> {
    let v = value.trim().to_lowercase();
    if v == "auto" {
        return Ok(v);
    }
    let digits = v.strip_suffix(['k', 'm']).unwrap_or(&v);
    let mut parts = digits.split('.');
    let number = matches!(parts.next(), Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && parts
            .next()
            .is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && parts.next().is_none();
    let positive = digits.parse::<f64>().is_ok_and(|n| n > 0.0);
    anyhow::ensure!(
        number && positive,
        "context must be 'auto' or a token count like 90k, 300k, 1m"
    );
    Ok(v)
}

pub fn check_effort(effort: &str) -> Result<String> {
    let value = effort.trim().to_lowercase();
    anyhow::ensure!(
        EFFORTS.contains(&value.as_str()),
        "effort must be one of: {}",
        EFFORTS.join(", ")
    );
    Ok(value)
}

/// Resolve a `--model` value against the caches under $GRAY_HOME; the rules
/// live in `catalog::resolve_model` (shared with the `mod` supervisor).
pub fn resolve_model(spec: &str) -> Result<String> {
    catalog::resolve_model(spec, &paths::gray_home())
}

fn default_is_remote() -> bool {
    let places = || -> Option<Value> {
        serde_json::from_slice(&std::fs::read(paths::gray_home().join("places.json")).ok()?).ok()
    };
    places().is_some_and(|p| {
        p["default"]
            .as_str()
            .is_some_and(|d| !matches!(d, "" | "local"))
    })
}

pub fn model_for(spec: &str, host: Option<&str>) -> Result<String> {
    match host {
        Some(host) if host != "local" => Ok(spec.to_string()),
        None if default_is_remote() => Ok(spec.to_string()),
        _ => resolve_model(spec),
    }
}

#[cfg(test)]
mod tests {
    use super::check_context;

    #[test]
    fn context_parses_like_the_python_twin() {
        for ok in [
            "auto", "AUTO", "90k", "90K", "300k", "1m", "1.5m", "90000", "0.5m",
        ] {
            assert!(check_context(ok).is_ok(), "{ok:?}");
        }
        assert_eq!(check_context(" 90K ").unwrap(), "90k");
        for bad in [
            "", " ", "ctx", "90kk", "1.5x", "0", "-5", "1e5", ".5k", "1.2.3m",
        ] {
            assert!(check_context(bad).is_err(), "{bad:?}");
        }
    }
}
