//! The lock and the atomic write shared by every file Xade keeps for memory and saved teams.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// Takes the exclusive lock on `path`, creating it and its folder; held until the file drops.
pub(crate) fn lock(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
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
