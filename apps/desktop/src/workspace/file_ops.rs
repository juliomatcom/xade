//! What the file tree's menu does on disk. All blocking: run off the UI thread.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Copies a file, folder or symlink (never followed) into `dir`, under a free name: nothing is
/// ever overwritten. Returns the new path.
pub fn copy_into(source: &Path, dir: &Path) -> Result<PathBuf, String> {
    let target = target_in(source, dir)?;
    copy_tree(source, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Moves a file, folder or symlink into `dir`, under a free name. One already there stays put.
pub fn move_into(source: &Path, dir: &Path) -> Result<PathBuf, String> {
    if source.parent() == Some(dir) {
        return Ok(source.to_path_buf());
    }
    let target = target_in(source, dir)?;
    match std::fs::rename(source, &target) {
        // Another disk: copy whole, and only then remove the original.
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => copy_tree(source, &target)
            .and_then(|()| {
                if std::fs::symlink_metadata(source)?.is_dir() {
                    std::fs::remove_dir_all(source)
                } else {
                    std::fs::remove_file(source)
                }
            }),
        moved => moved,
    }
    .map_err(|e| e.to_string())?;
    Ok(target)
}

/// The free path in `dir` that `source` would take. A folder cannot go inside itself.
fn target_in(source: &Path, dir: &Path) -> Result<PathBuf, String> {
    let kind = std::fs::symlink_metadata(source).map_err(|e| e.to_string())?;
    let name = source
        .file_name()
        .ok_or_else(|| crate::i18n::t().workspace.file_bad_name.to_string())?;
    if kind.is_dir() {
        let from = std::fs::canonicalize(source).map_err(|e| e.to_string())?;
        let into = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
        if into.starts_with(from) {
            return Err(crate::i18n::t().workspace.file_into_itself.to_string());
        }
    }
    Ok(free_name(dir, Path::new(name), kind.is_dir()))
}

/// `name`, else `name copy`, `name copy 2`, …, keeping a file's extension.
fn free_name(dir: &Path, name: &Path, is_dir: bool) -> PathBuf {
    let taken = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    let plain = dir.join(name);
    if !taken(&plain) {
        return plain;
    }
    let (stem, ext) = match (name.file_stem(), name.extension()) {
        (Some(stem), Some(ext)) if !is_dir => (stem, Some(ext)),
        _ => (name.as_os_str(), None),
    };
    let mut n = 1usize;
    loop {
        let mut candidate = OsString::from(stem);
        candidate.push(" copy");
        if n > 1 {
            candidate.push(format!(" {n}"));
        }
        if let Some(ext) = ext {
            candidate.push(".");
            candidate.push(ext);
        }
        let path = dir.join(candidate);
        if !taken(&path) {
            return path;
        }
        n += 1;
    }
}

fn copy_tree(source: &Path, target: &Path) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(source)?.file_type();
    if kind.is_symlink() {
        let points_to = std::fs::read_link(source)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(points_to, target)?;
        #[cfg(windows)]
        if source.is_dir() {
            std::os::windows::fs::symlink_dir(points_to, target)?;
        } else {
            std::os::windows::fs::symlink_file(points_to, target)?;
        }
    } else if kind.is_dir() {
        std::fs::create_dir(target)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy_tree(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else {
        std::fs::copy(source, target)?;
    }
    Ok(())
}

/// Renames `path` within its folder, refusing to replace anything.
pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    let t = &crate::i18n::t().workspace;
    bare_name(name)?;
    let target = path.with_file_name(name);
    if std::fs::symlink_metadata(&target).is_ok() && !only_case_differs(path, &target) {
        return Err(t.file_exists.to_string());
    }
    std::fs::rename(path, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Creates an empty file or folder called `name` in `dir`, refusing to replace anything.
pub fn create(dir: &Path, name: &str, folder: bool) -> Result<PathBuf, String> {
    bare_name(name)?;
    let path = dir.join(name);
    let made = if folder {
        std::fs::create_dir(&path)
    } else {
        std::fs::File::create_new(&path).map(drop)
    };
    made.map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => crate::i18n::t().workspace.file_exists.to_string(),
        _ => e.to_string(),
    })?;
    Ok(path)
}

/// A bare file name: not blank, no separators, not `.` or `..`.
fn bare_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || Path::new(name).file_name() != Some(name.as_ref()) {
        return Err(crate::i18n::t().workspace.file_bad_name.to_string());
    }
    Ok(())
}

/// Both names reach the same entry: a change of case on a case-insensitive disk.
fn only_case_differs(a: &Path, b: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    lower(a) == lower(b) && same_entry(a, b)
}

#[cfg(unix)]
fn same_entry(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// Windows disks ignore case, so two such names are one entry.
#[cfg(not(unix))]
fn same_entry(_: &Path, _: &Path) -> bool {
    true
}

/// Moves a file or folder to the system Trash, so a delete can be taken back.
pub fn trash(path: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut context = ::trash::TrashContext::default();
    // The default asks Finder through AppleScript, which raises a permission prompt.
    #[cfg(target_os = "macos")]
    {
        use ::trash::macos::{DeleteMethod, TrashContextExtMacos};
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(path).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-ops-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_paste_never_overwrites() {
        let d = dir();
        std::fs::write(d.join("a.txt"), "one").unwrap();
        std::fs::write(d.join(".env"), "").unwrap();
        let copy = copy_into(&d.join("a.txt"), &d).unwrap();
        assert_eq!(copy, d.join("a copy.txt"));
        let again = copy_into(&d.join("a.txt"), &d).unwrap();
        assert_eq!(again, d.join("a copy 2.txt"));
        assert_eq!(std::fs::read_to_string(again).unwrap(), "one");
        assert_eq!(copy_into(&d.join(".env"), &d).unwrap(), d.join(".env copy"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn folders_copy_whole_but_not_into_themselves() {
        let d = dir();
        std::fs::create_dir_all(d.join("src/deep")).unwrap();
        std::fs::write(d.join("src/deep/a.rs"), "x").unwrap();
        std::fs::create_dir(d.join("out")).unwrap();
        let copy = copy_into(&d.join("src"), &d.join("out")).unwrap();
        assert_eq!(
            std::fs::read_to_string(copy.join("deep/a.rs")).unwrap(),
            "x"
        );
        assert!(copy_into(&d.join("src"), &d.join("src/deep")).is_err());
        assert!(copy_into(&d.join("src"), &d.join("src")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_move_never_overwrites_or_nests_a_folder_in_itself() {
        let d = dir();
        std::fs::create_dir_all(d.join("src/deep")).unwrap();
        std::fs::create_dir(d.join("out")).unwrap();
        std::fs::write(d.join("a.txt"), "new").unwrap();
        std::fs::write(d.join("out/a.txt"), "old").unwrap();
        assert_eq!(move_into(&d.join("a.txt"), &d).unwrap(), d.join("a.txt"));
        let moved = move_into(&d.join("a.txt"), &d.join("out")).unwrap();
        assert_eq!(moved, d.join("out/a copy.txt"));
        assert!(!d.join("a.txt").exists());
        assert_eq!(std::fs::read_to_string(d.join("out/a.txt")).unwrap(), "old");
        assert!(move_into(&d.join("src"), &d.join("src/deep")).is_err());
        assert!(d.join("src/deep").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn create_takes_a_bare_free_name() {
        let d = dir();
        std::fs::write(d.join("a.txt"), "a").unwrap();
        assert!(create(&d, "a.txt", false).is_err());
        assert!(create(&d, "a.txt", true).is_err());
        assert!(create(&d, "x/y", false).is_err());
        assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "a");
        assert!(create(&d, "src", true).unwrap().is_dir());
        assert!(create(&d, "b.txt", false).unwrap().is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rename_takes_a_bare_free_name() {
        let d = dir();
        std::fs::write(d.join("a.txt"), "a").unwrap();
        std::fs::write(d.join("b.txt"), "b").unwrap();
        for bad in ["", "  ", ".", "..", "x/y", "a/"] {
            assert!(rename(&d.join("a.txt"), bad).is_err(), "{bad:?}");
        }
        assert!(rename(&d.join("a.txt"), "b.txt").is_err());
        assert_eq!(std::fs::read_to_string(d.join("b.txt")).unwrap(), "b");
        assert_eq!(rename(&d.join("a.txt"), "A.txt").unwrap(), d.join("A.txt"));
        assert_eq!(rename(&d.join("A.txt"), "c.txt").unwrap(), d.join("c.txt"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
