//! The few OS differences in how a vendor CLI child is started, killed and probed: process
//! groups and signals on Unix, creation flags and `taskkill` on Windows.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Starts the child as the leader of its own group (Unix) or process group without a console
/// window (Windows), so [`kill_group`] reaches everything it spawned.
pub trait LeadGroup {
    fn lead_group(&mut self) -> &mut Self;
    /// Hides the console window on Windows (no-op on Unix); use for short background commands.
    fn no_window(&mut self) -> &mut Self;
}

impl LeadGroup for Command {
    fn lead_group(&mut self) -> &mut Self {
        #[cfg(unix)]
        {
            std::os::unix::process::CommandExt::process_group(self, 0);
        }
        #[cfg(windows)]
        {
            std::os::windows::process::CommandExt::creation_flags(self, win::NEW_GROUP_NO_WINDOW);
        }
        self
    }

    fn no_window(&mut self) -> &mut Self {
        #[cfg(windows)]
        {
            std::os::windows::process::CommandExt::creation_flags(self, win::CREATE_NO_WINDOW);
        }
        self
    }
}

impl LeadGroup for tokio::process::Command {
    fn lead_group(&mut self) -> &mut Self {
        self.as_std_mut().lead_group();
        self
    }

    fn no_window(&mut self) -> &mut Self {
        self.as_std_mut().no_window();
        self
    }
}

/// The user's home folder: `$HOME`, or `%USERPROFILE%` on Windows where `$HOME` is rarely set.
pub fn home_dir() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    var("HOME")
        .or_else(|| cfg!(windows).then(|| var("USERPROFILE")).flatten())
        .map(PathBuf::from)
}

/// The first file named `name` in `dirs`; on Windows prefers `.exe`, `.cmd`, `.bat` before an
/// extensionless file (npm and VS Code place a Unix shell script next to the `.cmd` shim).
pub fn find_program<I>(dirs: I, name: &str) -> Option<PathBuf>
where
    I: IntoIterator,
    I::Item: AsRef<Path>,
{
    let names: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    dirs.into_iter().find_map(|dir| {
        names
            .iter()
            .map(|ext| dir.as_ref().join(format!("{name}{ext}")))
            .find(|p| p.is_file())
    })
}

/// Runs `binary --version` with a short deadline and returns its version string (without a leading
/// `v`), or `None` when it fails, times out or prints no version number.
pub fn cli_version(binary: &Path) -> Option<String> {
    const TIMEOUT: Duration = Duration::from_secs(3);
    const MAX_STDOUT: u64 = 4096;
    let mut child = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .lead_group()
        .spawn()
        .ok()?;
    let pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = pipe {
            let _ = p.take(MAX_STDOUT).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(15)),
            Ok(None) | Err(_) => {
                kill_group(child.id(), true);
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout = reader.join().unwrap_or_default();
    status
        .filter(|st| st.success())
        .and_then(|_| parse_cli_version(&stdout))
}

/// Extracts a version number (`X.Y...`, without a leading `v`) from `--version` stdout.
pub fn parse_cli_version(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        for raw in line.split_whitespace() {
            let token = raw.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';'));
            let ver = token.strip_prefix(['v', 'V']).unwrap_or(token);
            let Some((major, rest)) = ver.split_once('.') else {
                continue;
            };
            if !major.is_empty()
                && major.bytes().all(|b| b.is_ascii_digit())
                && rest.as_bytes().first().is_some_and(u8::is_ascii_digit)
            {
                return Some(ver.to_owned());
            }
        }
    }
    None
}

/// Signals the child's whole group: `force` is SIGKILL (Unix) or `taskkill /F`; otherwise
/// SIGTERM, or a plain `taskkill`. An empty group is fine and ignored.
pub fn kill_group(pid: u32, force: bool) {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return;
        };
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        // SAFETY: plain syscall; the child leads its own group (`lead_group`).
        unsafe {
            libc::killpg(pid, signal);
        }
    }
    #[cfg(windows)]
    win::taskkill_tree(pid, force);
}

/// Whether a process with this id is still running.
pub fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        if pid <= 0 {
            return false;
        }
        // SAFETY: signal 0 only checks that the process exists.
        if unsafe { libc::kill(pid, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(windows)]
    {
        win::pid_alive(pid)
    }
}

/// A new FIFO at `path`, opened for reading and writing. A process started with it as stdin sees
/// end of input only once the returned file is closed, which also happens when this process dies.
#[cfg(unix)]
pub fn liveness_fifo(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `name` is a valid NUL-terminated path that outlives the call.
    if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
}

#[cfg(windows)]
mod win {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    pub const NEW_GROUP_NO_WINDOW: u32 = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;

    /// `taskkill /T` walks the child's descendants, the closest thing to `killpg`.
    pub fn taskkill_tree(pid: u32, force: bool) {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T"]);
        if force {
            cmd.arg("/F");
        }
        let run = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        // An exited child makes taskkill fail, which is fine.
        let _ = run;
    }

    pub fn pid_alive(pid: u32) -> bool {
        // SAFETY: the handle is checked, queried once and closed.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(handle, &mut code) != 0;
            CloseHandle(handle);
            ok && code == STILL_ACTIVE as u32
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_running_child_is_alive_and_a_group_kill_ends_it() {
        let mut cmd = Command::new("sleep");
        cmd.arg("30").lead_group();
        let mut child = cmd.spawn().expect("spawn sleep");
        assert!(pid_alive(child.id()));
        kill_group(child.id(), true);
        child.wait().expect("reap");
    }

    #[test]
    fn an_unused_pid_is_not_alive() {
        assert!(!pid_alive(u32::MAX));
    }

    #[test]
    fn parses_cli_version_formats() {
        assert_eq!(
            parse_cli_version("2.1.335 (Claude Code)\n"),
            Some("2.1.335".into())
        );
        assert_eq!(parse_cli_version("1.5.23\n"), Some("1.5.23".into()));
        assert_eq!(
            parse_cli_version("codex-cli 0.173.0\n"),
            Some("0.173.0".into())
        );
        assert_eq!(parse_cli_version("opencode v2.4.2\n"), Some("2.4.2".into()));
        assert_eq!(
            parse_cli_version("grok 2.0.9 (a43f92cc35ed, public 1.0.100) [unified]\n"),
            Some("2.0.9".into())
        );
        assert_eq!(
            parse_cli_version("tool V1.2.3-beta.1,\n"),
            Some("1.2.3-beta.1".into())
        );
        assert_eq!(parse_cli_version("a-low\tA (Low)\n"), None);
        assert_eq!(parse_cli_version(""), None);
    }
}
