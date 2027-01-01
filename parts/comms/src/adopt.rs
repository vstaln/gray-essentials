//! Moves what the separate Comms plugin left behind over to this program.
//!
//! Its daemon service, its hooks in Claude Code, Codex and OpenCode, and the
//! `crew` link all name the program they start. That program goes away when
//! the plugin becomes a part of Essentials, so each of them that names a
//! program that is gone is pointed here. One that still works is left alone.

use std::path::{Path, PathBuf};

use crate::foreign::Harness;
use crate::harness;
use crate::service::{self, Supervisor};

pub fn run(_config: &Path) {
    let exe = harness::exe();
    let hooks = [
        (Harness::Claude, ".claude/settings.json"),
        (Harness::Codex, ".codex/hooks.json"),
        (Harness::Opencode, ".config/opencode/plugins/gray-comms.js"),
    ];
    for (h, file) in hooks {
        let path = harness::user_home().join(file);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        if hook_program(&old).is_some_and(|program| !program.exists()) {
            let _ = match h {
                Harness::Opencode => harness::opencode_plugin(true),
                _ => harness::merge_settings(&path, h, true),
            };
        }
    }
    let link = harness::alias_path();
    if std::fs::read_link(&link).is_ok() && !link.exists() {
        let _ = harness::alias(true);
    }
    let (file, style) = match service::detect() {
        Supervisor::Runit { dir } => (dir.join(service::SVC).join("run"), Style::Sh),
        Supervisor::SystemdUser { unit_dir } => (unit_dir.join(service::NAME), Style::Systemd),
        Supervisor::None => return,
    };
    let Some(new) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|old| repoint(&old, &exe, &style))
    else {
        return;
    };
    if std::fs::write(&file, new).is_err() {
        return;
    }
    let _ = match style {
        Style::Sh => service::sv_run(file.parent().unwrap_or(&file), &["restart"]),
        Style::Systemd => service::systemd_run(&["daemon-reload"])
            .and_then(|_| service::systemd_run(&["restart", service::NAME])),
    };
}

/// The program a hook starts: what stands before `hook --harness`, which is
/// the plugin itself, or this program with the part's name after it.
fn hook_program(text: &str) -> Option<PathBuf> {
    let before = text[..text.find(harness::MARK)?].trim_end();
    let before = before.strip_suffix(" comms").unwrap_or(before);
    let start = before.rfind(['"', '`', '\n']).map_or(0, |i| i + 1);
    Some(PathBuf::from(&before[start..])).filter(|p| p.is_absolute())
}

enum Style {
    Sh,
    Systemd,
}

/// The service file with this program in it, when the one it names is gone.
/// Everything else in it stays, so a config file of one's own does too.
fn repoint(text: &str, exe: &str, style: &Style) -> Option<String> {
    let (key, mark) = match style {
        Style::Sh => ("exec ", '\''),
        Style::Systemd => ("ExecStart=", '"'),
    };
    let start = text.find(key)? + key.len();
    let rest = text[start..].strip_prefix(mark)?;
    let end = rest.find(mark)?;
    if Path::new(&rest[..end]).exists() {
        return None;
    }
    let after = rest[end + 1..].trim_start();
    let quoted = |word: &str| match style {
        Style::Sh => Some(service::sh_quote(word)),
        Style::Systemd => service::quote(word).ok(),
    };
    let part = quoted("comms")?;
    let after = after
        .strip_prefix(&part)
        .map(str::trim_start)
        .unwrap_or(after);
    Some(format!("{}{} {part} {after}", &text[..start], quoted(exe)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_of_the_old_plugin_starts_this_program() {
        let unit = "[Service]\nExecStart=\"/gone/gray-comms\" \"run\" \"--config\" \"/c d.json\"\nRestart=on-failure\n";
        assert_eq!(
            repoint(unit, "/new/gray-essentials", &Style::Systemd).unwrap(),
            "[Service]\nExecStart=\"/new/gray-essentials\" \"comms\" \"run\" \"--config\" \"/c d.json\"\nRestart=on-failure\n"
        );
        let run = "#!/bin/sh\nexec '/gone/gray-comms' 'run' '--config' '/c.json'\n";
        let new = repoint(run, "/new/e", &Style::Sh).unwrap();
        assert_eq!(
            new,
            "#!/bin/sh\nexec '/new/e' 'comms' 'run' '--config' '/c.json'\n"
        );
        // A later move of this program does not name the part twice.
        assert_eq!(
            repoint(&new, "/newer/e", &Style::Sh).unwrap(),
            "#!/bin/sh\nexec '/newer/e' 'comms' 'run' '--config' '/c.json'\n"
        );
    }

    #[test]
    fn a_service_that_still_works_is_left_alone() {
        let here = std::env::current_exe().unwrap();
        let unit = format!("ExecStart=\"{}\" \"run\"\n", here.display());
        assert!(repoint(&unit, "/new/e", &Style::Systemd).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_hook_names_its_program() {
        for (text, program) in [
            (
                r#"{"command": "/a b/gray-comms hook --harness claude"}"#,
                "/a b/gray-comms",
            ),
            (r#"{"command": "/e comms hook --harness codex"}"#, "/e"),
            (
                "await $`/a/gray-comms hook --harness opencode`.quiet();",
                "/a/gray-comms",
            ),
        ] {
            assert_eq!(hook_program(text).unwrap(), PathBuf::from(program));
        }
        assert!(hook_program(r#"{"command": "gray-comms hook --harness claude"}"#).is_none());
        assert!(hook_program("{}").is_none());
    }
}
