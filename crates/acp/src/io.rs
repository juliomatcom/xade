//! Child-process plumbing shared by the ACP providers: the stdout and stderr readers and the
//! graceful shutdown of the child.

use std::collections::VecDeque;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::timeout;
use tracing::debug;

pub const STDERR_LINES: usize = 50;
pub const STDIN_CLOSE_WAIT: Duration = Duration::from_secs(3);
pub const SIGTERM_WAIT: Duration = Duration::from_secs(2);

/// The last stderr lines of the child, kept for the exit message.
pub type StderrTail = Arc<Mutex<VecDeque<String>>>;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Forwards each stdout line. No length cap (tool outputs can be large); a line that is not UTF-8
/// is skipped. `name` is the CLI's name, for logs.
pub async fn read_stdout(stdout: ChildStdout, lines: UnboundedSender<String>, name: &'static str) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) => break,
            Ok(_) => match std::str::from_utf8(&buf) {
                Ok(line) if !line.trim().is_empty() => {
                    if lines.send(line.to_string()).is_err() {
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => debug!("skipping a non-UTF-8 stdout line"),
            },
            Err(e) => {
                tracing::warn!(error = %e, "reading {name} stdout failed");
                break;
            }
        }
    }
}

/// Keeps the last [`STDERR_LINES`] stderr lines in `tail`. `name` is the CLI's name, for logs.
pub async fn read_stderr(stderr: ChildStderr, tail: StderrTail, name: &'static str) {
    let mut lines = BufReader::new(stderr).lines();
    loop {
        let line = match lines.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(e) => {
                tracing::warn!(error = %e, "reading {name} stderr failed");
                break;
            }
        };
        let mut t = lock(&tail);
        if t.len() == STDERR_LINES {
            t.pop_front();
        }
        t.push_back(line);
    }
}

/// Close stdin, wait 3 s, SIGTERM the group, wait 2 s, SIGKILL. No `session/close`: it is not
/// needed and a dead pipe would make it fail.
pub async fn shutdown(
    child: &mut Child,
    stdin: &mut Option<ChildStdin>,
    pid: Option<u32>,
) -> Option<ExitStatus> {
    shutdown_with(child, stdin, pid, STDIN_CLOSE_WAIT, SIGTERM_WAIT).await
}

/// [`shutdown`] with its own waits.
pub async fn shutdown_with(
    child: &mut Child,
    stdin: &mut Option<ChildStdin>,
    pid: Option<u32>,
    close_wait: Duration,
    term_wait: Duration,
) -> Option<ExitStatus> {
    stdin.take();
    if let Ok(st) = timeout(close_wait, child.wait()).await {
        return st.ok();
    }
    killpg(pid, false);
    if let Ok(st) = timeout(term_wait, child.wait()).await {
        return st.ok();
    }
    killpg(pid, true);
    child.wait().await.ok()
}

/// Signals the child's process group; an empty group is fine and ignored.
pub fn killpg(pid: Option<u32>, force: bool) {
    if let Some(pid) = pid {
        xade_core::proc::kill_group(pid, force);
    }
}
