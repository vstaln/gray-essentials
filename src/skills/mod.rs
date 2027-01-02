//! Skills inside gray-essentials — discovery, the model-facing listing, the
//! `skill` tool, `/skills`, and the hub search/installer (`skills_search`,
//! `skills_install`).

pub mod catalog;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

mod install;
mod net;
mod panel;
mod search;

use install::tool_install;
#[cfg(test)]
use install::{Source, classify, find_skill_dirs, frontmatter, install_staged_into, safe_name};
use net::{get, get_to, run, strip_ansi, url_encode};
use panel::run_command;
#[cfg(test)]
use panel::{list_text, remove_skill, run_skill};
use search::tool_search;

pub const COMMAND: &str = "/skills";
pub const TOOLS: &[&str] = &["skill", "skills_search", "skills_install"];

const NET_SECS: &str = "20";
const CLI_SECS: &str = "15";
const MAX_TARBALL: usize = 50 * 1024 * 1024;
const MAX_OUT: usize = 7 * 1024;
const PER_SOURCE: usize = 10;
const UA: &str = "gray-essentials/0.4 (+https://github.com/vstaln/gray-essentials)";

const VERBS: [(&str, &str); 8] = [
    ("list", "list installed skills"),
    ("search", "search skill sources"),
    ("install", "install a skill pack"),
    ("remove", "remove an installed skill"),
    ("on", "enable skills for this session"),
    ("off", "disable skills for this session"),
    ("enable", "enable skills, or one named skill"),
    ("disable", "disable skills, or one named skill"),
];

pub fn tool_defs() -> Vec<Value> {
    vec![
        json!({
            "name": "skill",
            "direct": true,
            "body": false,
            "label": "Skill",
            "preview": "name",
            "description": "Load a skill the user asked for and follow its instructions.",
            "parameters": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Skill name, or a keyword to list the closest matches." },
                    "args": { "type": "string", "description": "Optional arguments for the skill." }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "skills_search",
            "label": "Skills search",
            "preview": "{query}",
            "description": "Search real skill sources for agent skills: npm packages tagged keywords:agent-skills, GitHub repos (topic:agent-skills) and SKILL.md files, and the skills.sh ecosystem CLI. Returns 'name [source] — description' rows; feed a row's name to skills_install.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "What to search for." },
                    "source": {
                        "type": "string",
                        "enum": ["all", "npm", "github", "cli"],
                        "description": "Which source to probe (default all)."
                    }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "skills_install",
            "direct": true,
            "label": "Installed skill",
            "preview": "{source}",
            "description": "Install a skill pack into ~/.gray/skills/<name>/. Source may be an npm package name (or npm:<name>), owner/repo or owner/repo/sub/dir for GitHub (also gh:…, https://github.com/…, owner/repo@skill), or a URL to a raw SKILL.md. Refuses packs with no SKILL.md frontmatter.",
            "parameters": {
                "type": "object",
                "properties": {
                    "source": { "type": "string", "description": "npm name, owner/repo[/path], owner/repo@skill, or raw SKILL.md URL." }
                },
                "required": ["source"]
            }
        }),
    ]
}

pub fn verb_completions() -> Vec<Value> {
    VERBS
        .iter()
        .map(|(arg, description)| json!({"arg": arg, "description": description}))
        .collect()
}

/// `/skills <name>` completions: gray reads `plugins/essentials-completion.json`
/// (`command_completions["/skills"]`) and refreshes its popup when the file
/// changes. Rewritten only on change.
fn completion_body(skills: &[catalog::Skill]) -> String {
    let mut entries: Vec<Value> = verb_completions();
    for skill in skills {
        let mut desc: String = skill
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if desc.chars().count() > 90 {
            desc = desc.chars().take(89).collect::<String>() + "…";
        }
        entries.push(json!({ "arg": skill.name, "description": desc }));
    }
    json!({ "command_completions": { "/skills": entries } }).to_string()
}

fn publish_completion(skills: &[catalog::Skill]) {
    if cfg!(test) {
        return;
    }
    let body = completion_body(skills);
    let dir = crate::paths::gray_home().join("plugins");
    let path = dir.join("essentials-completion.json");
    if std::fs::read_to_string(&path).is_ok_and(|old| old == body) {
        return;
    }
    let tmp = dir.join(format!("essentials-completion.json.{}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&tmp, &body).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn publish_completion_cwd() {
    if let Ok(cwd) = std::env::current_dir() {
        publish_completion(&catalog::discover(&cwd));
    }
}

pub fn publish_completion_for_params(params: &Value) {
    publish_completion(&catalog::discover(&request_cwd(params)));
}

pub fn prompt_context(params: &Value) -> Option<String> {
    let skills = catalog::discover(&request_cwd(params));
    publish_completion(&skills);
    catalog::prompt_note(&skills, &catalog::State::load())
}

pub fn command(params: &Value) -> Value {
    let argv = crate::argv_of(params);
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    run_command(&words, &request_cwd(params))
}

pub fn tool_call(name: &str, params: &Value) -> Value {
    let args = params.get("args").cloned().unwrap_or(Value::Null);
    match call_tool(name, &args, &request_cwd(params)) {
        Ok(text) => json!({ "content": text }),
        Err(text) => json!({ "content": text, "is_error": true }),
    }
}

fn skills_dir() -> PathBuf {
    crate::paths::gray_home().join("skills")
}

pub(crate) fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n {
        let t: String = s.chars().take(n).collect();
        format!("{t}…")
    } else {
        s
    }
}

fn apply_substitutions(body: &str, dir: &Path, args: &str) -> String {
    body.replace("${SKILL_DIR}", &dir.display().to_string())
        .replace("${ARGUMENTS}", args)
        .replace("$ARGUMENTS", args)
}

fn tool_skill(args: &Value, cwd: &Path) -> Result<String, String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let skills = catalog::discover(cwd);
    let state = catalog::State::load();
    let Some(skill) = skills.iter().find(|s| s.name == name && state.offered(s)) else {
        let found = catalog::matches(&skills, &state, name, 8);
        return Err(if found.is_empty() {
            format!("no skill '{name}' available")
        } else {
            format!(
                "no skill '{name}' available; closest matches (call skill again with an exact name):\n{}",
                found.join("\n")
            )
        });
    };
    let text = std::fs::read_to_string(&skill.path)
        .map_err(|e| format!("failed to read {}: {e}", skill.path.display()))?;
    let arg_text = args.get("args").and_then(Value::as_str).unwrap_or("");
    let mut out = format!(
        "Base directory for this skill: {}\n\n{}",
        skill.dir().display(),
        apply_substitutions(catalog::body(&text), skill.dir(), arg_text)
    );
    if !arg_text.trim().is_empty() {
        out.push_str(&format!("\n\n**ARGUMENTS:** {arg_text}"));
    }
    Ok(out)
}

fn call_tool(name: &str, args: &Value, cwd: &Path) -> Result<String, String> {
    match name {
        "skill" => tool_skill(args, cwd),
        "skills_search" => tool_search(args),
        "skills_install" => tool_install(args),
        other => Err(format!("unknown tool: {other}")),
    }
}

fn request_cwd(params: &Value) -> PathBuf {
    params["cwd"]
        .as_str()
        .or_else(|| params["session"]["cwd"].as_str())
        .filter(|c| !c.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_lists_verbs_then_described_skills() {
        let skills = vec![catalog::Skill {
            name: "demo".into(),
            description: "word\n ".repeat(40),
            path: PathBuf::from("/x/demo/SKILL.md"),
            user_only: false,
            args: Vec::new(),
        }];
        let v: Value = serde_json::from_str(&completion_body(&skills)).unwrap();
        let c = v["command_completions"]["/skills"].as_array().unwrap();
        assert_eq!(c[0]["arg"], json!("list"));
        assert_eq!(c[8]["arg"], json!("demo"));
        let desc = c[8]["description"].as_str().unwrap();
        assert!(desc.ends_with('…') && desc.chars().count() == 90, "{desc}");
    }

    #[test]
    fn substitutions_expand_skill_dir_and_arguments() {
        let dir = Path::new("/skills/demo");
        let out = apply_substitutions(
            "run ${SKILL_DIR}/scripts/x.sh with $ARGUMENTS and ${ARGUMENTS}",
            dir,
            "the args",
        );
        assert_eq!(
            out,
            "run /skills/demo/scripts/x.sh with the args and the args"
        );
        assert_eq!(apply_substitutions("$ARGUMENTS", dir, ""), "");
    }

    #[test]
    fn frontmatter_parses_name_and_description() {
        let t = "---\nname: my-skill\ndescription: does a thing\n---\n# body\n";
        let (n, d) = frontmatter(t).unwrap();
        assert_eq!(n.as_deref(), Some("my-skill"));
        assert_eq!(d.as_deref(), Some("does a thing"));
        assert!(frontmatter("# no frontmatter").is_none());
        assert!(frontmatter("---\nname: open\n").is_none());
        let (n2, _) = frontmatter("---\ndescription: only desc\n---\n").unwrap();
        assert!(n2.is_none());
    }

    #[test]
    fn safe_name_sanitizes() {
        assert_eq!(safe_name("My Skill!"), "my-skill");
        assert_eq!(safe_name("..evil../x"), "evil-x");
        assert_eq!(safe_name("___"), "");
        assert_eq!(safe_name("code_review"), "code_review");
    }

    #[test]
    fn ansi_strips() {
        assert_eq!(strip_ansi("\x1b[1mhi\x1b[0m!"), "hi!");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn classify_routes_sources() {
        assert!(matches!(classify("leftpad").unwrap(), Source::Npm(_)));
        assert!(matches!(classify("@scope/pkg").unwrap(), Source::Npm(_)));
        assert!(matches!(classify("npm:pkg").unwrap(), Source::Npm(_)));
        match classify("owner/repo").unwrap() {
            Source::Git { url, subdir, hint } => {
                assert_eq!(url, "https://github.com/owner/repo.git");
                assert!(subdir.is_none() && hint.is_none());
            }
            _ => panic!("owner/repo should be git"),
        }
        match classify("owner/repo/skills/foo").unwrap() {
            Source::Git { subdir, .. } => assert_eq!(subdir.as_deref(), Some("skills/foo")),
            _ => panic!(),
        }
        match classify("owner/repo@code-review").unwrap() {
            Source::Git { hint, .. } => assert_eq!(hint.as_deref(), Some("code-review")),
            _ => panic!(),
        }
        match classify("https://github.com/o/r/tree/main/skills/x").unwrap() {
            Source::Git { url, subdir, .. } => {
                assert_eq!(url, "https://github.com/o/r.git");
                assert_eq!(subdir.as_deref(), Some("skills/x"));
            }
            _ => panic!(),
        }
        match classify("https://github.com/o/r/blob/main/SKILL.md").unwrap() {
            Source::Raw(u) => {
                assert_eq!(u, "https://raw.githubusercontent.com/o/r/main/SKILL.md")
            }
            _ => panic!(),
        }
        assert!(matches!(
            classify("https://example.com/x/SKILL.md").unwrap(),
            Source::Raw(_)
        ));
        assert!(classify("https://example.com/not-a-skill.txt").is_err());
        assert!(classify("").is_err());
    }

    static FIXTURE_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn fixture() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gray-essentials-skills-test-{}-{}",
            std::process::id(),
            FIXTURE_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn find_skill_dirs_needs_frontmatter() {
        let root = fixture();
        let good = root.join("pack/skills/good");
        let bad = root.join("pack/skills/bad");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(good.join("SKILL.md"), "---\nname: good\n---\n").unwrap();
        std::fs::write(bad.join("SKILL.md"), "no frontmatter here\n").unwrap();
        let found = find_skill_dirs(&root);
        assert_eq!(found, vec![good]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_staged_copies_named_skills() {
        let root = fixture();
        let staging = root.join("staging");
        let sk = staging.join("package");
        std::fs::create_dir_all(&sk).unwrap();
        std::fs::write(
            sk.join("SKILL.md"),
            "---\nname: Test Skill\ndescription: hi there\n---\n",
        )
        .unwrap();
        std::fs::write(sk.join("extra.txt"), "x").unwrap();
        let dest_root = root.join("grayhome/skills");
        let report = install_staged_into(&staging, None, &dest_root).unwrap();
        assert_eq!(report.len(), 1);
        let dest = dest_root.join("test-skill");
        assert!(dest.join("SKILL.md").exists());
        assert!(dest.join("extra.txt").exists());
        assert!(report[0].contains("test-skill"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_staged_refuses_no_frontmatter() {
        let root = fixture();
        let staging = root.join("staging");
        std::fs::create_dir_all(staging.join("pkg")).unwrap();
        std::fs::write(staging.join("pkg/SKILL.md"), "plain markdown").unwrap();
        let err = install_staged_into(&staging, None, &root.join("skills")).unwrap_err();
        assert!(err.contains("no SKILL.md"));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn catalog_skill(path: PathBuf) -> catalog::Skill {
        catalog::Skill {
            name: "alpha".into(),
            description: "first".into(),
            path,
            user_only: false,
            args: vec!["dry".into()],
        }
    }

    #[test]
    fn list_shows_rows_and_disabled_tag() {
        assert_eq!(
            list_text(&[], &catalog::State::default()),
            "no skills discovered"
        );
        let skills = [catalog_skill(PathBuf::from("/x/SKILL.md"))];
        let mut state = catalog::State::default();
        assert!(list_text(&skills, &state).contains("alpha — first"));
        state.disabled.insert("alpha".into());
        assert!(list_text(&skills, &state).contains("[disabled]"));
    }

    #[test]
    fn run_skill_rejects_bad_args_and_unknown_names() {
        let skills = [catalog_skill(PathBuf::from("/x/SKILL.md"))];
        let bad = run_skill(&skills, "alpha", "--wet");
        assert!(bad["text"].as_str().unwrap().contains("unknown argument"));
        let miss = run_skill(&skills, "alp", "");
        assert!(
            miss["text"]
                .as_str()
                .unwrap()
                .contains("closest matches: alpha")
        );
    }

    #[test]
    fn remove_refuses_skills_outside_the_gray_dir() {
        let root = fixture();
        let (ours, theirs) = (root.join("skills/alpha"), root.join("elsewhere/alpha"));
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::create_dir_all(&theirs).unwrap();
        let skills_root = root.join("skills");
        let out = remove_skill(
            &[catalog_skill(theirs.join("SKILL.md"))],
            "alpha",
            &skills_root,
        );
        assert!(out.contains("delete it manually") && theirs.exists());
        let flat = remove_skill(
            &[catalog_skill(skills_root.join("loose.md"))],
            "alpha",
            &skills_root,
        );
        assert!(flat.contains("delete it manually") && skills_root.exists());
        let out = remove_skill(
            &[catalog_skill(ours.join("SKILL.md"))],
            "alpha",
            &skills_root,
        );
        assert!(out.contains("removed") && !ours.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_errors_are_flagged() {
        let r = tool_call("skills_search", &json!({ "args": {} }));
        assert_eq!(r["is_error"], true);
        let r = tool_call(
            "skills_search",
            &json!({ "args": { "query": "x", "source": "nope" } }),
        );
        assert!(r["content"].as_str().unwrap().contains("unknown source"));
        let r = tool_call("nope", &json!({ "args": {} }));
        assert!(r["content"].as_str().unwrap().contains("unknown tool"));
    }
}
