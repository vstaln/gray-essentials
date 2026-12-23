use std::collections::HashSet;
use std::sync::Mutex;

struct Awake {
    turns: HashSet<String>,
    lock: Option<imp::Lock>,
}

static AWAKE: Mutex<Option<Awake>> = Mutex::new(None);

pub fn turn(session: &str, running: bool) {
    let mut guard = AWAKE.lock().unwrap_or_else(|e| e.into_inner());
    let awake = guard.get_or_insert_with(|| Awake {
        turns: HashSet::new(),
        lock: None,
    });
    if running {
        awake.turns.insert(session.to_string());
    } else {
        awake.turns.remove(session);
    }
    if awake.turns.is_empty() || !crate::settings::on("keep_awake") {
        awake.lock = None;
    } else if !awake.lock.as_mut().is_some_and(imp::Lock::held) {
        awake.lock = imp::Lock::take();
    }
}

pub fn release() {
    *AWAKE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(unix)]
mod imp {
    use std::process::{Child, Command, Stdio};

    #[cfg(target_os = "macos")]
    const HELPERS: &[(&str, &[&str])] = &[("caffeinate", &["-i", "cat"])];
    #[cfg(not(target_os = "macos"))]
    const HELPERS: &[(&str, &[&str])] = &[
        ("systemd-inhibit", LOGIND),
        ("elogind-inhibit", LOGIND),
        (
            "gnome-session-inhibit",
            &["--inhibit", "idle", "--reason", "Gray is working", "cat"],
        ),
    ];
    #[cfg(not(target_os = "macos"))]
    const LOGIND: &[&str] = &[
        "--what=idle",
        "--mode=block",
        "--who=gray",
        "--why=Gray is working",
        "cat",
    ];

    pub struct Lock(Child);

    impl Lock {
        pub fn take() -> Option<Self> {
            HELPERS.iter().find_map(|(bin, args)| {
                let mut lock = Command::new(crate::paths::which(bin)?)
                    .args(*args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()
                    .map(Lock)?;
                std::thread::sleep(std::time::Duration::from_millis(20));
                lock.held().then_some(lock)
            })
        }

        pub fn held(&mut self) -> bool {
            matches!(self.0.try_wait(), Ok(None))
        }
    }

    impl Drop for Lock {
        fn drop(&mut self) {
            drop(self.0.stdin.take());
            let _ = self.0.wait();
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::mpsc;

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }

    pub struct Lock {
        _release: mpsc::Sender<()>,
    }

    impl Lock {
        pub fn take() -> Option<Self> {
            let (release, released) = mpsc::channel::<()>();
            std::thread::spawn(move || {
                unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
                let _ = released.recv();
                unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            });
            Some(Self { _release: release })
        }

        pub fn held(&mut self) -> bool {
            true
        }
    }
}
