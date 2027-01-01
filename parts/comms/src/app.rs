//! Comms as a part of Essentials: `gray-essentials comms`.

/// What the part declares to Gray.
pub fn manifest_now() -> serde_json::Value {
    crate::cli::manifest()
}

/// `gray-essentials comms …`
pub fn run(args: Vec<String>) {
    use clap::Parser;
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    // Essentials starts the part bare; with no subcommand on a pipe, this
    // process IS the sidecar. On a terminal a
    // bare run prints help instead of sitting silent.
    let subcommand_given = args.iter().any(|a| !a.starts_with('-'));
    if !subcommand_given {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() {
            let config = arg_after(&args, "--config")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(crate::config::default_path);
            let config = std::path::absolute(&config).unwrap_or(config);
            let moved = config.clone();
            std::thread::spawn(move || crate::adopt::run(&moved));
            crate::sidecar::serve(&config);
        }
        let mut cmd = <crate::cli::Cli as clap::CommandFactory>::command();
        let _ = cmd.print_help();
        println!();
        std::process::exit(2);
    }
    let cli = crate::cli::Cli::parse_from(std::iter::once("gray comms".to_string()).chain(args));
    // Absolute, so the service, the lock argv and the saved workdir agree
    // no matter where setup was run from.
    let path = cli.config_path();
    let path = std::path::absolute(&path).unwrap_or(path);
    match crate::cli::run(&cli.command, &path) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

fn arg_after(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .or_else(|| {
            args.iter()
                .find_map(|a| a.strip_prefix(&format!("{flag}=")))
                .map(str::to_string)
        })
}
