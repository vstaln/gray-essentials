//! MCP as a part of Essentials: `gray-essentials mcp`.

use std::io::IsTerminal;
use std::time::Duration;

struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

fn start(args: Vec<String>) -> anyhow::Result<()> {
    static LOG: StderrLog = StderrLog;
    let _ = log::set_logger(&LOG);
    log::set_max_level(log::LevelFilter::Warn);
    if args.first().map(String::as_str) == Some("manifest") {
        println!("{}", serde_json::to_string(&crate::manifest())?);
        return Ok(());
    }
    let rt = tokio::runtime::Runtime::new()?;
    if crate::is_sidecar_invocation(&args, std::io::stdin().is_terminal()) {
        let res = rt.block_on(crate::sidecar::run());
        let code = match &res {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("gray-mcp sidecar: {e:#}");
                1
            }
        };
        rt.shutdown_timeout(Duration::from_millis(800));
        std::process::exit(code);
    }
    rt.block_on(crate::cli::run(args))
}

/// `gray-essentials mcp …`
pub fn run(args: Vec<String>) {
    if let Err(e) = start(args) {
        eprintln!("Error: {e:?}");
        std::process::exit(1);
    }
}

/// Nothing to start: no server is set up in this folder or for this person,
/// and no file is broken, which the part would have to say.
pub fn idle() -> bool {
    std::env::current_dir().is_ok_and(|cwd| {
        let config = crate::config::load(&cwd);
        config.servers.is_empty() && config.warnings.is_empty()
    })
}
