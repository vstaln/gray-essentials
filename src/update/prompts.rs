use super::*;

/// Where an update flow gets its prompts: the live sidecar (ask/restart)
/// or a plain terminal (`gray qol update`, `gray update --everything`).
pub(super) trait Up {
    fn sessions(&self) -> Option<usize>;
    fn ask(&self, questions: &[Value], plan: &[String]) -> Result<Value, String>;
    fn say(&self, text: &str);
    /// `Some` when the host can restart gray itself; `None` leaves the
    /// "restart gray" hint to the caller.
    fn restart(&self, resume: bool) -> Option<Result<(), String>>;
}

pub(super) struct Sidecar<'a> {
    pub(super) host: &'a Host,
    pub(super) session: &'a str,
}

impl Up for Sidecar<'_> {
    fn sessions(&self) -> Option<usize> {
        running_sessions(self.session)
    }
    fn ask(&self, questions: &[Value], _plan: &[String]) -> Result<Value, String> {
        self.host.ask(Value::Array(questions.to_vec()))
    }
    fn say(&self, text: &str) {
        self.host.say(text);
    }
    fn restart(&self, resume: bool) -> Option<Result<(), String>> {
        Some(
            self.host
                .call("host/restart", json!({"resume": resume}), host::HOST_TTL)
                .map(|_| ()),
        )
    }
}

pub(super) struct Tty;

impl Up for Tty {
    fn sessions(&self) -> Option<usize> {
        None
    }
    fn ask(&self, questions: &[Value], plan: &[String]) -> Result<Value, String> {
        use std::io::Write as _;
        if let Some(q) = questions.first() {
            println!("{}", q["question"].as_str().unwrap_or("Update everything?"));
        } else {
            println!("{}", plan.join("\n"));
        }
        print!("apply these updates? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut buf = String::new();
        if std::io::stdin().read_line(&mut buf).unwrap_or(0) == 0 {
            return Err("no stdin".into());
        }
        if matches!(buf.trim(), "y" | "Y" | "yes" | "YES") {
            Ok(json!({"answers": {"confirm": {"selected": ["Update"]}}}))
        } else {
            Ok(json!({"answers": {"confirm": {"selected": ["Cancel"]}}}))
        }
    }
    fn say(&self, text: &str) {
        println!("{text}");
    }
    fn restart(&self, _resume: bool) -> Option<Result<(), String>> {
        None
    }
}
