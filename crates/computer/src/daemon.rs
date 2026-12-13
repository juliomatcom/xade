//! The private daemon's life: started on first use with a socket of its own, stopped on exit,
//! and gone by itself if Xade Code dies.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::time::{Duration, Instant};

use crate::install::{verify_signature, Driver};
use crate::spawn::{self, Invocation, Platform};
use crate::ComputerError;

const START_TIMEOUT: Duration = Duration::from_secs(15);
const QUICK_TIMEOUT: Duration = Duration::from_secs(3);
/// Unix socket paths are cut at about 104 bytes.
const SOCKET_MAX: usize = 100;

pub(crate) struct Daemon {
    pub socket: String,
    driver: Driver,
    /// The daemon itself, or nothing where it was launched through the app.
    child: Option<Child>,
    /// Closing either of these ends the daemon.
    pipe: Option<ChildStdin>,
    fifo: Option<(PathBuf, File)>,
}

fn socket_path(platform: Platform, tmp: &Path) -> String {
    let token = uuid::Uuid::new_v4().simple().to_string();
    let name = format!("xade-cua-{}", &token[..12]);
    if platform == Platform::Windows {
        return format!(r"\\.\pipe\{name}");
    }
    let path = tmp.join(format!("{name}.sock"));
    // `.live` is added for the FIFO beside it.
    if path.as_os_str().len() + 5 <= SOCKET_MAX {
        path.to_string_lossy().into_owned()
    } else {
        format!("/tmp/{name}.sock")
    }
}

/// Waits for a short command, killing it at `timeout`. True when it succeeded.
pub(crate) fn run_bounded(invocation: &Invocation, timeout: Duration) -> bool {
    let Ok(mut child) = invocation.command().spawn() else {
        return false;
    };
    wait_bounded(&mut child, timeout).is_some_and(|status| status.success())
}

fn wait_bounded(child: &mut Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) | Err(_) => {
                xade_core::proc::kill_group(child.id(), true);
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

impl Daemon {
    pub fn start(platform: Platform, driver: &Driver) -> Result<Self, ComputerError> {
        if let Some(app) = &driver.app {
            verify_signature(app)?;
        }
        let socket = socket_path(platform, &std::env::temp_dir());
        let fifo = match &driver.app {
            Some(_) => Some(open_fifo(&socket)?),
            None => None,
        };
        let launch = spawn::serve(
            platform,
            driver,
            &socket,
            fifo.as_ref().map(|(path, _)| path.as_path()),
        );
        let mut cmd = launch.command();
        if fifo.is_none() {
            cmd.stdin(std::process::Stdio::piped());
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| ComputerError::io("starting the driver", e))?;
        let mut daemon = Daemon {
            socket,
            driver: driver.clone(),
            pipe: child.stdin.take(),
            child: None,
            fifo,
        };
        // `open` exits once the app has the request; only a failure means anything there.
        let launched_by_open = daemon.fifo.is_some();
        if launched_by_open {
            if !wait_bounded(&mut child, START_TIMEOUT).is_some_and(|s| s.success()) {
                return Err(ComputerError::Driver(
                    "could not open the driver app".into(),
                ));
            }
        } else {
            daemon.child = Some(child);
        }
        let deadline = Instant::now() + START_TIMEOUT;
        let status = spawn::status(driver, &daemon.socket);
        while !run_bounded(&status, QUICK_TIMEOUT) {
            let died = daemon
                .child
                .as_mut()
                .is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
            if died || Instant::now() >= deadline {
                return Err(ComputerError::Driver("the driver did not start".into()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(daemon)
    }
}

#[cfg(unix)]
fn open_fifo(socket: &str) -> Result<(PathBuf, File), ComputerError> {
    let path = PathBuf::from(format!("{socket}.live"));
    let file = xade_core::proc::liveness_fifo(&path)
        .map_err(|e| ComputerError::io("creating the driver's liveness pipe", e))?;
    Ok((path, file))
}

#[cfg(not(unix))]
fn open_fifo(_socket: &str) -> Result<(PathBuf, File), ComputerError> {
    Err(ComputerError::UnsupportedPlatform("app bundles".into()))
}

impl Drop for Daemon {
    fn drop(&mut self) {
        run_bounded(&spawn::stop(&self.driver, &self.socket), QUICK_TIMEOUT);
        self.pipe.take();
        if let Some(mut child) = self.child.take() {
            wait_bounded(&mut child, QUICK_TIMEOUT);
        }
        if let Some((path, file)) = self.fifo.take() {
            drop(file);
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deep_temp_folder_falls_back_to_a_short_socket_path() {
        let short = socket_path(Platform::Linux, Path::new("/tmp"));
        assert!(short.starts_with("/tmp/xade-cua-") && short.ends_with(".sock"));
        let deep = format!("/{}", "d".repeat(120));
        let path = socket_path(Platform::MacOs, Path::new(&deep));
        assert!(
            path.starts_with("/tmp/") && path.len() < SOCKET_MAX,
            "{path}"
        );
        let pipe = socket_path(Platform::Windows, Path::new("/tmp"));
        assert!(pipe.starts_with(r"\\.\pipe\xade-cua-"), "{pipe}");
    }
}
