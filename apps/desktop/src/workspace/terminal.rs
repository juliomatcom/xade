//! Terminal windows: a shell on a PTY and the screen it draws. Never persisted.

pub mod input;
pub mod pty;
#[cfg(test)]
mod tests;
pub mod view;

use std::collections::HashMap;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use egui::Rect;

use self::pty::{Pty, Replies};
use crate::workspace::find::find_chars;

/// Lines of history each terminal keeps.
const SCROLLBACK: usize = 10_000;
/// `(rows, cols)` until the window is first drawn.
pub const DEFAULT_SIZE: (u16, u16) = (24, 80);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TerminalId(pub u64);

/// A cell of the visible grid; ordered as text reads.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Cell {
    pub row: u16,
    pub col: u16,
}

/// How the shell ended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Exit {
    Code(u32),
    /// Ended by a signal, named by the OS.
    Killed(String),
    /// It never started, or could not be waited for.
    Failed(String),
}

/// What the PTY threads share with the UI.
pub struct Shared {
    parser: Mutex<vt100::Parser<Replies>>,
    exit: Mutex<Option<Exit>>,
    exited: Condvar,
    /// Counts changes to the screen, so a search knows when to run again.
    revision: AtomicU64,
}

impl Shared {
    pub fn new(rows: u16, cols: u16) -> Arc<Shared> {
        let (rows, cols) = grid(rows, cols);
        Arc::new(Shared {
            parser: Mutex::new(vt100::Parser::new_with_callbacks(
                rows,
                cols,
                SCROLLBACK,
                Replies::default(),
            )),
            exit: Mutex::new(None),
            exited: Condvar::new(),
            revision: AtomicU64::new(0),
        })
    }

    pub fn parser(&self) -> MutexGuard<'_, vt100::Parser<Replies>> {
        self.parser.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    fn changed(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// Draws output on the screen and returns the replies it asks for.
    pub fn feed(&self, bytes: &[u8]) -> Vec<u8> {
        let mut parser = self.parser();
        parser.process(bytes);
        self.changed();
        std::mem::take(&mut parser.callbacks_mut().pending)
    }

    pub fn exit(&self) -> Option<Exit> {
        self.exit.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_exit(&self, exit: Exit) {
        *self.exit.lock().unwrap_or_else(|e| e.into_inner()) = Some(exit);
        self.exited.notify_all();
    }

    /// Blocks until the shell has been reaped.
    fn wait_exit(&self) {
        let guard = self.exit.lock().unwrap_or_else(|e| e.into_inner());
        drop(
            self.exited
                .wait_while(guard, |exit| exit.is_none())
                .unwrap_or_else(|e| e.into_inner()),
        );
    }

    /// Like `wait_exit`, but gives up after `timeout`; whether the shell has been reaped.
    fn wait_exit_for(&self, timeout: Duration) -> bool {
        let guard = self.exit.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .exited
            .wait_timeout_while(guard, timeout, |exit| exit.is_none())
            .unwrap_or_else(|e| e.into_inner());
        guard.is_some()
    }
}

/// The parser rejects empty grids, and wide characters need two columns.
fn grid(rows: u16, cols: u16) -> (NonZeroU16, NonZeroU16) {
    (
        NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN),
        NonZeroU16::new(cols.max(2)).unwrap_or(NonZeroU16::MIN),
    )
}

pub struct TerminalVm {
    pub title: String,
    pub cwd: PathBuf,
    pub shared: Arc<Shared>,
    /// `None` until the shell is spawned, and again once it has ended.
    pub pty: Option<Pty>,
    pub pid: Option<u32>,
    /// `(rows, cols)` last applied to the parser and the PTY.
    pub size: (u16, u16),
    /// Anchor and head, in visible-grid coordinates.
    pub selection: Option<(Cell, Cell)>,
    /// Wheel movement short of a whole row.
    wheel: f32,
    /// Whether this was the focused window when last drawn.
    was_focused: bool,
    /// Where the scroll bar's thumb is held, from its top, while it is dragged.
    grab: Option<f32>,
    pub collapsed: bool,
    pub window_rect: Option<Rect>,
    pub apply_rect: Option<Rect>,
}

impl TerminalVm {
    pub fn new(shell: Option<&Path>, cwd: PathBuf) -> TerminalVm {
        let folder = cwd
            .file_name()
            .map_or_else(|| cwd.to_string_lossy(), |n| n.to_string_lossy());
        // Which shell the default is takes a disk search: the spawn thread names it.
        let name = shell.and_then(Path::file_stem).map_or_else(
            || crate::i18n::t().workspace.term_title.into(),
            |s| s.to_string_lossy(),
        );
        TerminalVm {
            title: format!("{name} — {folder}"),
            cwd,
            shared: Shared::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1),
            pty: None,
            pid: None,
            size: DEFAULT_SIZE,
            selection: None,
            wheel: 0.0,
            was_focused: false,
            grab: None,
            collapsed: false,
            window_rect: None,
            apply_rect: None,
        }
    }

    /// Resizes the screen and the PTY; a repeated size does nothing.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (r, c) = grid(rows, cols);
        let size = (r.get(), c.get());
        if size == self.size {
            return;
        }
        self.size = size;
        self.selection = None;
        self.shared.parser().set_size(r, c);
        self.shared.changed();
        self.resize_pty();
    }

    /// Takes the spawned shell, or records why there is none.
    pub fn attach(&mut self, result: Result<Pty, String>) {
        match result {
            Ok(pty) => {
                if let Some((_, folder)) = self.title.split_once(" — ") {
                    self.title = format!("{} — {folder}", pty.shell);
                }
                self.pid = pty.pid;
                self.pty = Some(pty);
                // The window may have been sized while the shell was starting.
                self.resize_pty();
            }
            Err(e) => self.shared.set_exit(Exit::Failed(e)),
        }
    }

    fn resize_pty(&self) {
        if let Some(pty) = &self.pty {
            if let Err(e) = pty.resize(self.size.0, self.size.1) {
                tracing::warn!("terminal resize failed: {e}");
            }
        }
    }

    /// Sends input to the shell and returns the view to the bottom.
    pub fn send(&mut self, bytes: Vec<u8>) {
        let Some(pty) = &self.pty else {
            return;
        };
        self.selection = None;
        self.shared.parser().screen_mut().set_scrollback(0);
        pty.send(bytes);
    }

    /// Moves the view `rows` back into history (negative: towards the bottom). Full-screen
    /// programs keep no history, so they get arrow keys instead.
    pub fn scroll(&mut self, rows: i32) {
        let arrows = {
            let mut parser = self.shared.parser();
            let screen = parser.screen_mut();
            if screen.alternate_screen() {
                let arrow = match (rows > 0, screen.application_cursor()) {
                    (true, false) => "\x1b[A",
                    (false, false) => "\x1b[B",
                    (true, true) => "\x1bOA",
                    (false, true) => "\x1bOB",
                };
                Some(arrow.repeat(rows.unsigned_abs() as usize))
            } else {
                let offset = screen.scrollback().saturating_add_signed(rows as isize);
                screen.set_scrollback(offset);
                None
            }
        };
        match arrows {
            Some(arrows) => self.send(arrows.into_bytes()),
            None => self.selection = None,
        }
    }

    /// Clears the screen here, without telling the shell.
    pub fn clear(&mut self) {
        self.selection = None;
        self.shared.feed(b"\x1b[H\x1b[2J");
        self.shared.parser().screen_mut().set_scrollback(0);
    }

    /// Shows the history `rows` above the end; the selection, which is in screen cells, is gone.
    pub fn scroll_to(&mut self, rows: usize) {
        let mut parser = self.shared.parser();
        if parser.screen().scrollback() != rows {
            self.selection = None;
            parser.screen_mut().set_scrollback(rows);
        }
    }

    /// The row of every match of `query` in the history and the screen, in order, counting from
    /// the oldest line. The view stays where it was.
    pub fn find_rows(&self, query: &str) -> Vec<usize> {
        let mut found = Vec::new();
        if query.is_empty() {
            return found;
        }
        let mut parser = self.shared.parser();
        let screen = parser.screen_mut();
        let view = screen.scrollback();
        let history = screen.scrollback_len();
        let (rows, cols) = screen.size();
        let height = usize::from(rows.get());
        // The screen only shows one page, so the history is read a page at a time.
        for page in (0..history + height).step_by(height) {
            screen.set_scrollback(history.saturating_sub(page));
            let lines = screen.rows(0, cols.get());
            for (i, line) in lines.enumerate().skip(page.saturating_sub(history)) {
                let row = page.min(history) + i;
                let n = find_chars(line.trim_end(), query).len();
                found.extend(std::iter::repeat_n(row, n));
            }
        }
        screen.set_scrollback(view);
        found
    }

    /// Scrolls so that `row`, as `find_rows` counts them, is in the middle of the view.
    pub fn reveal_row(&mut self, row: usize) {
        let offset = {
            let parser = self.shared.parser();
            let screen = parser.screen();
            if screen.alternate_screen() {
                return;
            }
            let half = usize::from(screen.size().0.get()) / 2;
            (screen.scrollback_len() + half).saturating_sub(row)
        };
        self.scroll_to(offset);
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        Some(selection_text(self.shared.parser().screen(), a, b))
    }
}

/// The text from one cell through another, both included, in either order.
pub fn selection_text(screen: &vt100::Screen, a: Cell, b: Cell) -> String {
    let (start, end) = (a.min(b), a.max(b));
    screen.contents_between(start.row, start.col, end.row, end.col.saturating_add(1))
}

/// The open terminals.
#[derive(Default)]
pub struct Terminals {
    open: HashMap<TerminalId, TerminalVm>,
    next: u64,
}

impl Terminals {
    pub fn insert(&mut self, vm: TerminalVm) -> TerminalId {
        self.next += 1;
        let id = TerminalId(self.next);
        self.open.insert(id, vm);
        id
    }

    pub fn get(&self, id: TerminalId) -> Option<&TerminalVm> {
        self.open.get(&id)
    }

    pub fn get_mut(&mut self, id: TerminalId) -> Option<&mut TerminalVm> {
        self.open.get_mut(&id)
    }

    /// The shell's process id and the visible screen of every terminal.
    pub fn screens(&self) -> Vec<(Option<u32>, String)> {
        self.open
            .values()
            .map(|vm| (vm.pid, vm.shared.parser().screen().contents()))
            .collect()
    }

    pub fn contains(&self, id: TerminalId) -> bool {
        self.open.contains_key(&id)
    }

    /// Takes a terminal out; dropping it ends its shell.
    pub fn remove(&mut self, id: TerminalId) -> Option<TerminalVm> {
        self.open.remove(&id)
    }

    /// Puts back a terminal that was taken out for drawing.
    pub fn put(&mut self, id: TerminalId, vm: TerminalVm) {
        self.open.insert(id, vm);
    }

    /// Hands a spawned shell to its window; with the window gone, the shell is dropped.
    pub fn attach(&mut self, id: TerminalId, result: Result<Pty, String>) {
        if let Some(vm) = self.open.get_mut(&id) {
            vm.attach(result);
        }
    }

    /// Releases the PTY of every shell that ended and returns the windows to close: those whose
    /// shell exited, whatever its status. A shell that was killed or never started keeps its
    /// window, so its output can still be read.
    pub fn poll_exits(&mut self) -> Vec<TerminalId> {
        let mut close = Vec::new();
        for (id, vm) in &mut self.open {
            match vm.shared.exit() {
                // The status is that of the last command, so it says nothing about the exit.
                Some(Exit::Code(_)) => close.push(*id),
                Some(_) if vm.pty.is_some() => vm.pty = None,
                Some(_) | None => {}
            }
        }
        close
    }

    /// Ends every shell (app exit).
    pub fn close_all(&mut self) {
        self.open.clear();
    }
}
