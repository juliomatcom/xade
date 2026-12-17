//! The shell process: which one, its environment, and the threads that read, write and reap it.

use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};

use super::{Exit, Shared};

/// Shells that take `-l` to start as a login shell.
const LOGIN_SHELLS: [&str; 8] = ["sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "yash"];

/// How long a shell may take to leave after a hangup before it is killed.
const HANGUP_GRACE: Duration = Duration::from_millis(500);

/// Answers the queries `vt100` leaves to its host; fish and PSReadLine wait for them.
#[derive(Default)]
pub struct Replies {
    pub pending: Vec<u8>,
}

impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if i1.is_some() {
            return;
        }
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (c, first) {
            // Cursor position report.
            ('n', 6) => {
                let (row, col) = screen.cursor_position();
                let col = col.min(screen.size().1.get() - 1);
                let reply = format!("\x1b[{};{}R", row + 1, col + 1);
                self.pending.extend_from_slice(reply.as_bytes());
            }
            // Primary device attributes: a VT100 with advanced video.
            ('c', 0) => self.pending.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }
}

/// `-l` for the shells known to accept it.
pub fn login_arg(shell: &Path) -> Option<&'static str> {
    let name = shell.file_name()?.to_str()?;
    LOGIN_SHELLS.contains(&name).then_some("-l")
}

/// The command for `shell` (`terminal_shell`), or for the system's default shell.
pub fn command(shell: Option<&Path>) -> CommandBuilder {
    match shell {
        Some(path) => {
            let mut cmd = CommandBuilder::new(path);
            if let Some(arg) = cfg!(unix).then(|| login_arg(path)).flatten() {
                cmd.arg(arg);
            }
            cmd
        }
        None => default_command(),
    }
}

#[cfg(unix)]
fn default_command() -> CommandBuilder {
    match std::env::var_os("SHELL").filter(|s| !s.is_empty()) {
        Some(path) => command(Some(&PathBuf::from(path))),
        // The passwd shell, started as a login shell; it takes no arguments.
        None => CommandBuilder::new_default_prog(),
    }
}

#[cfg(windows)]
fn default_command() -> CommandBuilder {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let found = ["pwsh", "powershell"]
        .iter()
        .find_map(|name| xade_core::proc::find_program(&dirs, name));
    match found {
        Some(path) => {
            let mut cmd = CommandBuilder::new(path);
            cmd.arg("-NoLogo");
            cmd
        }
        // `%COMSPEC%`.
        None => CommandBuilder::new_default_prog(),
    }
}

/// The program `shell` (`terminal_shell`, or `None` for the system's) starts, as a path or the
/// name the shell is looked up by: what the Settings window shows as the shell in use.
pub fn resolved_shell(shell: Option<&Path>) -> String {
    let cmd = command(shell);
    match cmd.get_argv().first() {
        Some(program) => PathBuf::from(program),
        None => PathBuf::from(cmd.get_shell()),
    }
    .to_string_lossy()
    .into_owned()
}

/// The name of the shell `cmd` starts, for the window title.
fn shell_name(cmd: &CommandBuilder) -> String {
    let program = match cmd.get_argv().first() {
        Some(program) => PathBuf::from(program),
        None => PathBuf::from(cmd.get_shell()),
    };
    program
        .file_stem()
        .map_or_else(|| "shell".into(), |s| s.to_string_lossy().into_owned())
}

fn set_env(cmd: &mut CommandBuilder) {
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "xade");
    cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    if cmd.get_env("LANG").is_none_or(|v| v.is_empty()) {
        cmd.env("LANG", "en_US.UTF-8");
    }
}

fn pty_size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// A running shell. Dropping it ends the shell, off the calling thread.
pub struct Pty {
    pub pid: Option<u32>,
    /// The shell's name.
    pub shell: String,
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Sender<Vec<u8>>>,
    killer: Option<Box<dyn ChildKiller + Send + Sync>>,
    shared: Arc<Shared>,
}

impl Pty {
    /// Queues input; the writer thread does the blocking write.
    pub fn send(&self, bytes: Vec<u8>) {
        if let Some(writer) = &self.writer {
            // Fails only once the shell is gone, and its exit is reported by then.
            let _ = writer.send(bytes);
        }
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<(), String> {
        match &self.master {
            Some(master) => master
                .resize(pty_size(rows, cols))
                .map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let (master, writer, killer) = (self.master.take(), self.writer.take(), self.killer.take());
        let (shared, pid) = (self.shared.clone(), self.pid);
        // `ClosePseudoConsole` can block until the output is drained.
        let closer = thread::Builder::new()
            .name("xade-term-close".into())
            .spawn(move || {
                let running = shared.exit().is_none();
                if let Some(mut killer) = killer.filter(|_| running) {
                    if let Err(e) = killer.kill() {
                        tracing::debug!("terminal hangup failed: {e}");
                    }
                }
                drop(writer);
                drop(master);
                if running && !shared.wait_exit_for(HANGUP_GRACE) {
                    if let Some(pid) = pid {
                        // The shell leads its own session, so this is its process group.
                        xade_core::proc::kill_group(pid, true);
                    }
                }
            });
        if let Err(e) = closer {
            tracing::warn!("terminal close thread failed: {e}");
        }
    }
}

/// Starts the shell on a new PTY in `cwd`. Blocking: call off the UI thread.
pub fn spawn(
    shell: Option<&Path>,
    cwd: &Path,
    shared: Arc<Shared>,
    ctx: egui::Context,
) -> Result<Pty, String> {
    let (rows, cols) = {
        let parser = shared.parser();
        let (rows, cols) = parser.screen().size();
        (rows.get(), cols.get())
    };
    let pair = native_pty_system()
        .openpty(pty_size(rows, cols))
        .map_err(|e| e.to_string())?;
    // Both ends are taken before the shell starts, so a failure here leaves no child behind.
    let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let mut cmd = command(shell);
    set_env(&mut cmd);
    cmd.cwd(cwd);
    let name = shell_name(&cmd);
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    // Kept open, the reader would never see the end of the output on Unix.
    drop(pair.slave);

    let (tx, rx) = channel::<Vec<u8>>();
    let pty = Pty {
        pid: child.process_id(),
        shell: name,
        master: Some(pair.master),
        writer: Some(tx.clone()),
        killer: Some(child.clone_killer()),
        shared: shared.clone(),
    };
    start_waiter(child, shared.clone(), ctx.clone())?;
    start_writer(writer, rx, shared.clone())?;
    start_reader(reader, tx, shared, ctx)?;
    Ok(pty)
}

fn start_waiter(
    mut child: Box<dyn Child + Send + Sync>,
    shared: Arc<Shared>,
    ctx: egui::Context,
) -> Result<(), String> {
    let mut killer = child.clone_killer();
    thread::Builder::new()
        .name("xade-term-wait".into())
        .spawn(move || {
            let exit = match child.wait() {
                Ok(status) => match status.signal() {
                    Some(signal) => Exit::Killed(signal.to_string()),
                    None => Exit::Code(status.exit_code()),
                },
                Err(e) => Exit::Failed(e.to_string()),
            };
            shared.set_exit(exit);
            ctx.request_repaint();
        })
        .map(drop)
        .map_err(|e| {
            let _ = killer.kill();
            e.to_string()
        })
}

fn start_writer(
    mut writer: Box<dyn Write + Send>,
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    shared: Arc<Shared>,
) -> Result<(), String> {
    thread::Builder::new()
        .name("xade-term-write".into())
        .spawn(move || {
            for bytes in rx {
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
            // Dropping a Unix PTY writer sends a newline and end-of-file, which would run a
            // half-typed command; wait until the shell is gone.
            shared.wait_exit();
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

fn start_reader(
    mut reader: Box<dyn Read + Send>,
    replies: Sender<Vec<u8>>,
    shared: Arc<Shared>,
    ctx: egui::Context,
) -> Result<(), String> {
    thread::Builder::new()
        .name("xade-term-read".into())
        .spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    // Linux reports the end of a PTY as an I/O error.
                    Err(_) => break,
                };
                let pending = shared.feed(&buf[..n]);
                if !pending.is_empty() {
                    let _ = replies.send(pending);
                }
                ctx.request_repaint();
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}
