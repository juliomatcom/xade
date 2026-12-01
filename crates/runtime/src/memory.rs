//! The memory files in `<data dir>/memory`: every read and write of them, and the events that
//! report one. All file work runs on blocking threads.

use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use xade_core::memory::{workspace_memory_filename, workspace_memory_suffix};
use xade_core::{
    apply_memory_op, format_memory_preamble, parse_memory_entries, MemoryEntry, MemoryOp,
    MemoryRejectReason, MemoryScope, MultiSessionId, WorkspaceId,
};

use crate::AppEventKind;

const GLOBAL_FILE: &str = "global.md";
const LOCK_FILE: &str = ".lock";

#[derive(Debug, thiserror::Error)]
pub enum MemoryStoreError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Rejected(#[from] MemoryRejectReason),
}

/// Both scopes as one session sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemorySnapshot {
    pub workspace_id: WorkspaceId,
    pub global: Vec<MemoryEntry>,
    pub workspace: Vec<MemoryEntry>,
    pub global_path: PathBuf,
    pub workspace_path: PathBuf,
}

/// Who asked for a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemorySource {
    /// A tag in a model's reply, applied without asking.
    Reply,
    /// `/remember` or `/forget`.
    Command,
    /// A button in the window.
    Request,
}

/// A change that reached its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryUpdate {
    pub scope: MemoryScope,
    /// `None` for the global scope.
    pub workspace_id: Option<WorkspaceId>,
    /// The multi-session a command or reply came from.
    pub multi_id: Option<MultiSessionId>,
    pub source: MemorySource,
    pub path: PathBuf,
    /// Every entry of the scope after the change.
    pub entries: Vec<MemoryEntry>,
    pub key: String,
    /// `None` after a removal.
    pub content: Option<String>,
    pub previous_content: Option<String>,
    /// False when the file already said so (or had no such key).
    pub changed: bool,
}

/// A change refused by the guards; the file is as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryRefusal {
    pub scope: MemoryScope,
    pub workspace_id: Option<WorkspaceId>,
    pub multi_id: Option<MultiSessionId>,
    pub source: MemorySource,
    pub path: PathBuf,
    pub key: String,
    pub reason: MemoryRejectReason,
}

/// What `MemoryStore::mutate` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryMutation {
    pub path: PathBuf,
    pub entries: Vec<MemoryEntry>,
    pub content: Option<String>,
    pub previous_content: Option<String>,
    pub changed: bool,
}

/// Blocking: call it off the UI thread and off async workers.
#[derive(Debug, Clone)]
pub struct MemoryStore {
    dir: PathBuf,
}

impl MemoryStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The scope's file. A workspace keeps the file it has whatever its folder is now called.
    pub fn path(&self, scope: MemoryScope, workspace_id: WorkspaceId, cwd: &Path) -> PathBuf {
        if scope == MemoryScope::Global {
            return self.dir.join(GLOBAL_FILE);
        }
        let suffix = workspace_memory_suffix(workspace_id);
        let mut found: Vec<OsString> = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|e| e.file_name())
                .filter(|n| {
                    n.to_str()
                        .is_some_and(|n| !n.starts_with('.') && n.ends_with(&suffix))
                })
                .collect(),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(error = %e, "memory folder not readable");
                }
                Vec::new()
            }
        };
        found.sort();
        match found.into_iter().next() {
            Some(name) => self.dir.join(name),
            None => self.dir.join(workspace_memory_filename(cwd, workspace_id)),
        }
    }

    /// Reads both files; a missing one is empty and is not created.
    pub fn snapshot(
        &self,
        workspace_id: WorkspaceId,
        cwd: &Path,
    ) -> Result<MemorySnapshot, MemoryStoreError> {
        let global_path = self.path(MemoryScope::Global, workspace_id, cwd);
        let workspace_path = self.path(MemoryScope::Workspace, workspace_id, cwd);
        Ok(MemorySnapshot {
            workspace_id,
            global: parse_memory_entries(&read(&global_path)?),
            workspace: parse_memory_entries(&read(&workspace_path)?),
            global_path,
            workspace_path,
        })
    }

    /// Applies `op` under the folder's lock, so sessions and other Xade processes never lose each
    /// other's entries.
    pub fn mutate(
        &self,
        scope: MemoryScope,
        workspace_id: WorkspaceId,
        cwd: &Path,
        op: &MemoryOp,
    ) -> Result<MemoryMutation, MemoryStoreError> {
        if scope == MemoryScope::Team {
            return Err(MemoryRejectReason::NotASavedTeam.into());
        }
        let _lock = self.lock()?;
        let path = self.path(scope, workspace_id, cwd);
        let existing = read(&path)?;
        let header = header(scope, cwd);
        let outcome = apply_memory_op(&existing, header.as_deref(), op)?;
        if outcome.changed {
            replace(&path, &outcome.new_file)?;
        }
        let entries = parse_memory_entries(&outcome.new_file);
        let content = entries
            .iter()
            .find(|e| e.key == op.key())
            .map(|e| e.content.clone());
        Ok(MemoryMutation {
            path,
            entries,
            content,
            previous_content: outcome.previous_content,
            changed: outcome.changed,
        })
    }

    /// The scope's file, created (with its header) when missing, so an editor can open it.
    pub fn ensure_file(
        &self,
        scope: MemoryScope,
        workspace_id: WorkspaceId,
        cwd: &Path,
    ) -> Result<PathBuf, MemoryStoreError> {
        let _lock = self.lock()?;
        let path = self.path(scope, workspace_id, cwd);
        if !path.exists() {
            replace(&path, &header(scope, cwd).unwrap_or_default())?;
        }
        Ok(path)
    }

    /// Held until the file is dropped.
    fn lock(&self) -> Result<File, MemoryStoreError> {
        let path = self.dir.join(LOCK_FILE);
        let io = |source| MemoryStoreError::Io {
            path: path.clone(),
            source,
        };
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(io)?;
        file.lock().map_err(io)?;
        Ok(file)
    }
}

fn header(scope: MemoryScope, cwd: &Path) -> Option<String> {
    (scope == MemoryScope::Workspace).then(|| format!("# Workspace: {}\n\n", cwd.display()))
}

fn read(path: &Path) -> Result<String, MemoryStoreError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(MemoryStoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Writes a sibling temp file and renames it over `path`. A linked file (dotfiles) keeps its link:
/// the target is what gets replaced.
fn replace(path: &Path, text: &str) -> Result<(), MemoryStoreError> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut name = OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = target.with_file_name(name);
    let write = || {
        let mut file = File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        if let Ok(meta) = std::fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        std::fs::rename(&temp, &target)
    };
    write().map_err(|source| {
        if let Err(e) = std::fs::remove_file(&temp) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(error = %e, "memory temp file not removed");
            }
        }
        MemoryStoreError::Io {
            path: path.to_path_buf(),
            source,
        }
    })
}

/// Where a session works: what picks its workspace memory.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub workspace_id: WorkspaceId,
    pub cwd: PathBuf,
}

/// The store and the user's on/off switch, shared by the manager and its session actors.
#[derive(Debug, Clone)]
pub(crate) struct Memory {
    store: MemoryStore,
    enabled: Arc<AtomicBool>,
}

impl Memory {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            store: MemoryStore::new(dir),
            enabled: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub async fn snapshot(&self, place: Place) -> Result<MemorySnapshot, String> {
        let store = self.store.clone();
        let read =
            tokio::task::spawn_blocking(move || store.snapshot(place.workspace_id, &place.cwd));
        match read.await {
            Ok(Ok(snapshot)) => Ok(snapshot),
            Ok(Err(e)) => Err(format!("Could not read memory: {e}")),
            Err(e) => Err(format!("Could not read memory: {e}")),
        }
    }

    /// The `[Xade Memory]` note for a new provider conversation.
    pub async fn note(&self, place: Place) -> Result<String, String> {
        let s = self.snapshot(place).await?;
        Ok(format_memory_preamble(&s.global, &s.workspace, None))
    }

    /// Applies `op` and says how it went: `MemoryUpdated`, `MemoryRejected` or `Error`.
    pub async fn apply(
        &self,
        place: Place,
        scope: MemoryScope,
        op: MemoryOp,
        source: MemorySource,
        multi_id: Option<MultiSessionId>,
    ) -> AppEventKind {
        let store = self.store.clone();
        let workspace_id = (scope == MemoryScope::Workspace).then_some(place.workspace_id);
        let key = op.key().to_string();
        let done = tokio::task::spawn_blocking(move || {
            let result = store.mutate(scope, place.workspace_id, &place.cwd, &op);
            let path = match &result {
                Ok(m) => m.path.clone(),
                Err(_) => store.path(scope, place.workspace_id, &place.cwd),
            };
            (result, path)
        });
        match done.await {
            Ok((Ok(m), path)) => AppEventKind::MemoryUpdated(MemoryUpdate {
                scope,
                workspace_id,
                multi_id,
                source,
                path,
                entries: m.entries,
                key,
                content: m.content,
                previous_content: m.previous_content,
                changed: m.changed,
            }),
            Ok((Err(MemoryStoreError::Rejected(reason)), path)) => {
                AppEventKind::MemoryRejected(MemoryRefusal {
                    scope,
                    workspace_id,
                    multi_id,
                    source,
                    path,
                    key,
                    reason,
                })
            }
            Ok((Err(e), _)) => AppEventKind::Error(format!("Could not save memory: {e}")),
            Err(e) => AppEventKind::Error(format!("Could not save memory: {e}")),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn upsert(key: &str) -> MemoryOp {
        MemoryOp::Upsert {
            key: key.into(),
            content: "value".into(),
        }
    }

    #[test]
    fn reading_creates_nothing_and_a_workspace_keeps_its_file() {
        let root = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(root.path().join("memory"));
        let ws = WorkspaceId::new();
        let first = root.path().join("first");
        let snapshot = store.snapshot(ws, &first).unwrap();
        assert!(snapshot.global.is_empty() && snapshot.workspace.is_empty());
        assert!(!root.path().join("memory").exists());

        let made = store
            .mutate(MemoryScope::Workspace, ws, &first, &upsert("a"))
            .unwrap();
        let text = std::fs::read_to_string(&made.path).unwrap();
        assert_eq!(
            text,
            format!("# Workspace: {}\n\n- a: value\n", first.display())
        );
        // The folder was renamed: same workspace, same file.
        let renamed = root.path().join("second");
        let again = store
            .mutate(MemoryScope::Workspace, ws, &renamed, &upsert("b"))
            .unwrap();
        assert_eq!(again.path, made.path);
        assert_eq!(again.entries.len(), 2);
        // No temp file is left behind.
        let mut names: Vec<_> = std::fs::read_dir(root.path().join("memory"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(names[0], ".lock");
    }

    #[test]
    fn a_refused_or_idle_change_leaves_the_file_alone() {
        let root = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(root.path().to_path_buf());
        let (ws, cwd) = (WorkspaceId::new(), root.path());
        let refused = store.mutate(
            MemoryScope::Global,
            ws,
            cwd,
            &MemoryOp::Upsert {
                key: "a".into(),
                content: "ghp_0123456789abcdef".into(),
            },
        );
        assert!(matches!(
            refused,
            Err(MemoryStoreError::Rejected(
                MemoryRejectReason::SecretDetected
            ))
        ));
        let missing = store
            .mutate(
                MemoryScope::Global,
                ws,
                cwd,
                &MemoryOp::Delete { key: "a".into() },
            )
            .unwrap();
        assert!(!missing.changed);
        assert!(!missing.path.exists());
        // Bytes that are not text are never overwritten.
        std::fs::write(&missing.path, [0xff, 0xfe]).unwrap();
        assert!(store
            .mutate(MemoryScope::Global, ws, cwd, &upsert("a"))
            .is_err());
        assert_eq!(std::fs::read(&missing.path).unwrap(), [0xff, 0xfe]);
    }

    #[test]
    fn concurrent_writers_lose_nothing() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("memory");
        let ws = WorkspaceId::new();
        std::thread::scope(|threads| {
            for t in 0..8 {
                let (dir, cwd) = (dir.clone(), root.path());
                threads.spawn(move || {
                    // A store of its own, like another process.
                    let store = MemoryStore::new(dir);
                    for i in 0..10 {
                        store
                            .mutate(
                                MemoryScope::Workspace,
                                ws,
                                cwd,
                                &upsert(&format!("t{t}-{i}")),
                            )
                            .unwrap();
                    }
                });
            }
        });
        let all = MemoryStore::new(dir).snapshot(ws, root.path()).unwrap();
        assert_eq!(all.workspace.len(), 80);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_stays_a_link() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("dotfiles.md");
        std::fs::write(&real, "# Mine\n").unwrap();
        let dir = root.path().join("memory");
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&real, dir.join(GLOBAL_FILE)).unwrap();
        MemoryStore::new(dir.clone())
            .mutate(
                MemoryScope::Global,
                WorkspaceId::new(),
                root.path(),
                &upsert("a"),
            )
            .unwrap();
        assert!(dir.join(GLOBAL_FILE).is_symlink());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "# Mine\n- a: value\n"
        );
    }
}
