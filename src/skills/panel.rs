use super::*;

pub(super) fn list_text(skills: &[catalog::Skill], state: &catalog::State) -> String {
    if skills.is_empty() {
        return "no skills discovered".to_string();
    }
    let mut rows = Vec::new();
    if state.off {
        rows.push("skills auto-load is off (/skills on to re-enable)".to_string());
    }
    for s in skills {
        let tag = if state.disabled.contains(&s.name) {
            " [disabled]"
        } else {
            ""
        };
        rows.push(format!("{} — {}{tag}", s.name, clip(&s.description, 110)));
    }
    rows.join("\n")
}

fn picker(skills: &[catalog::Skill], at: Option<&str>) -> Value {
    if skills.is_empty() {
        return json!({ "text": "no skills discovered" });
    }
    let state = catalog::State::load();
    let mut items = vec![json!({
        "id": "all",
        "label": "All skills",
        "description": if state.off { "off" } else { "\u{2713} on" },
    })];
    for (i, s) in skills.iter().enumerate() {
        let status = if state.disabled.contains(&s.name) {
            "off \u{b7} "
        } else if s.user_only {
            "manual \u{b7} "
        } else {
            ""
        };
        let mut item = json!({
            "id": format!("skill.{}", s.name),
            "label": s.name,
            "description": format!("{status}{}", clip(&s.description, 70)),
        });
        if i == 0 {
            item["gap_before"] = json!(true);
        }
        items.push(item);
    }
    let mut spec = json!({
        "title": "Skills",
        "items": items,
        "enter": "use",
        "keys": [{ "key": " ", "label": "on/off" }],
    });
    if let Some(id) = at {
        spec["selected_id"] = json!(id);
        spec["cursor_only"] = json!(true);
    }
    json!({ "picker": spec })
}

fn on_pick(skills: &[catalog::Skill], pick: &str) -> Value {
    let (id, key) = match pick.rsplit_once(':') {
        Some((id, k)) if k.chars().count() == 1 => (id, k),
        _ => (pick, ""),
    };
    let toggled = |msg: String, id: &str| {
        if msg.starts_with('\u{2713}') {
            picker(skills, Some(id))
        } else {
            json!({ "text": msg })
        }
    };
    match (id, key) {
        ("all", _) => toggled(set_off(!catalog::State::load().off), id),
        (id, " ") => match id.strip_prefix("skill.") {
            Some(name) => {
                let off = catalog::State::load().disabled.contains(name);
                toggled(set_disabled(skills, name, !off), id)
            }
            None => json!({ "text": "nothing to toggle there" }),
        },
        (id, _) => match id.strip_prefix("skill.") {
            Some(name) => run_skill(skills, name, ""),
            None => json!({ "text": "nothing picked" }),
        },
    }
}

fn set_off(off: bool) -> String {
    let mut state = catalog::State::load();
    state.off = off;
    if !off {
        state.disabled.clear();
    }
    match state.save() {
        Ok(()) if off => "✓ skills off — hidden from the model, /skills <name> still runs".into(),
        Ok(()) => "✓ skills on — all skills back in context".into(),
        Err(e) => e,
    }
}

fn set_disabled(skills: &[catalog::Skill], name: &str, disabled: bool) -> String {
    if !skills.iter().any(|s| s.name == name) {
        return format!("no skill '{name}'");
    }
    let mut state = catalog::State::load();
    if disabled {
        state.disabled.insert(name.to_string());
    } else {
        state.disabled.remove(name);
    }
    match state.save() {
        Ok(()) if disabled => {
            format!("✓ skill '{name}' disabled — hidden from the model, /skills {name} still runs")
        }
        Ok(()) => format!("✓ skill '{name}' enabled"),
        Err(e) => e,
    }
}

pub(super) fn remove_skill(skills: &[catalog::Skill], name: &str, root: &Path) -> String {
    let Some(skill) = skills.iter().find(|s| s.name == name) else {
        return format!("no skill '{name}'");
    };
    let dir = std::fs::canonicalize(skill.dir()).unwrap_or_else(|_| skill.dir().to_path_buf());
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if dir == root || !dir.starts_with(&root) {
        return format!(
            "'{name}' lives outside {} ({}) — delete it manually",
            root.display(),
            skill.path.display()
        );
    }
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => format!("✓ removed skill '{name}'"),
        Err(e) => format!("failed to remove {}: {e}", dir.display()),
    }
}

pub(super) fn run_skill(skills: &[catalog::Skill], name: &str, args: &str) -> Value {
    let Some(skill) = skills.iter().find(|s| s.name == name) else {
        let needle = name.to_lowercase();
        let close: Vec<&str> = skills
            .iter()
            .map(|s| s.name.as_str())
            .filter(|n| n.to_lowercase().contains(&needle))
            .take(5)
            .collect();
        let hint = if close.is_empty() {
            "/skills lists what's available".to_string()
        } else {
            format!("closest matches: {}", close.join(", "))
        };
        return json!({ "text": format!("no skill '{name}' — {hint}") });
    };
    if let Err(text) = catalog::validate_args(skill, args) {
        return json!({ "text": text });
    }
    let text = match std::fs::read_to_string(&skill.path) {
        Ok(text) => text,
        Err(e) => {
            return json!({ "text": format!("failed to read {}: {e}", skill.path.display()) });
        }
    };
    let mut prompt = format!(
        "The user explicitly invoked the \"{name}\" skill. Its instructions are binding for the current task: follow them now, starting from the first step, even if you were mid-task — abandon any plan that conflicts with them.\n\nBase directory for this skill: {}\n\n{}",
        skill.dir().display(),
        apply_substitutions(catalog::body(&text), skill.dir(), args)
    );
    if !args.is_empty() {
        prompt.push_str(&format!("\n\n**ARGUMENTS:** {args}"));
    }
    json!({ "prompt": prompt })
}

pub(super) fn run_command(argv: &[&str], cwd: &Path) -> Value {
    let skills = catalog::discover(cwd);
    publish_completion(&skills);
    let text = |t: String| json!({ "text": t });
    let shadowed = argv.len() == 1 && skills.iter().any(|s| s.name == argv[0]);
    match argv {
        [] => picker(&skills, None),
        ["--pick", .., id] => on_pick(&skills, id),
        ["list" | "ls"] if !shadowed => text(list_text(&skills, &catalog::State::load())),
        ["on" | "enable"] if !shadowed => text(set_off(false)),
        ["off" | "disable"] if !shadowed => text(set_off(true)),
        ["enable", name] => text(set_disabled(&skills, name, false)),
        ["disable", name] => text(set_disabled(&skills, name, true)),
        ["remove", name] => text(remove_skill(&skills, name, &skills_dir())),
        ["search", query @ ..] if !query.is_empty() => {
            match tool_search(&json!({ "query": query.join(" ") })) {
                Ok(t) | Err(t) => text(t),
            }
        }
        ["install", source] => match tool_install(&json!({ "source": source })) {
            Ok(t) | Err(t) => text(t),
        },
        [name, args @ ..] => run_skill(&skills, name, &args.join(" ")),
    }
}
