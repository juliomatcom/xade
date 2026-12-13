//! The lock and the atomic write shared by every file Xade Code keeps for memory and saved teams.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const LOCK_TIMEOUT: Duration = Duration::from_secs(2);
const LOCK_RETRY: Duration = Duration::from_millis(10);

/// Takes the exclusive lock on `path`, creating it and its folder; held until the file drops.
/// Waits up to 2 s before failing so a stuck foreign process cannot freeze the runtime.
pub(crate) fn lock(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    let deadline = Instant::now() + LOCK_TIMEOUT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "memory is busy, try again",
                    ));
                }
                std::thread::sleep(LOCK_RETRY);
            }
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// Writes a sibling temp file and renames it over `path`, whose folder must exist. A linked file
/// (dotfiles) keeps its link: the target is what gets replaced.
pub(crate) fn replace(path: &Path, text: &str) -> io::Result<()> {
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
    write().inspect_err(|_| {
        if let Err(e) = std::fs::remove_file(&temp) {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!(error = %e, "temp file not removed");
            }
        }
    })
}
