use std::sync::{Arc, Mutex};

pub struct HostLink {
    pub out: Arc<Mutex<std::io::Stdout>>,
}

#[cfg(target_os = "linux")]
pub fn process_birth(pid: u64) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(") ")?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "macos")]
pub fn process_birth(pid: u64) -> Option<u64> {
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let got = libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDTBSDINFO,
            0,
            &mut info as *mut libc::proc_bsdinfo as *mut core::ffi::c_void,
            size,
        );
        (got == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }
}

#[cfg(windows)]
pub fn process_birth(pid: u64) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32);
        if handle.is_null() {
            return None;
        }
        let zero = || FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero(), zero(), zero(), zero());
        let ok = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0;
        CloseHandle(handle);
        ok.then(|| ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn process_birth(_pid: u64) -> Option<u64> {
    None
}

pub fn kill_tree(pid: u64) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .status();
        let mut pids = vec![pid];
        let mut i = 0;
        while i < pids.len() && pids.len() < 128 {
            let cur = pids[i].to_string();
            if let Ok(out) = std::process::Command::new("pgrep")
                .args(["-P", &cur])
                .output()
            {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Ok(c) = line.trim().parse::<u64>()
                        && !pids.contains(&c)
                    {
                        pids.push(c);
                    }
                }
            }
            i += 1;
        }
        for p in pids.iter().skip(1) {
            let _ = std::process::Command::new("kill")
                .args(["-9", &p.to_string()])
                .status();
        }
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .status();
    #[cfg(not(any(unix, windows)))]
    let _ = pid;
}

pub fn sh_cmd(script: &str) -> std::process::Command {
    #[cfg(target_os = "linux")]
    {
        let mut c = std::process::Command::new("setsid");
        c.arg("sh").arg("-c").arg(script);
        c
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut c = std::process::Command::new("sh");
        c.arg("-c").arg(script);
        c
    }
}
