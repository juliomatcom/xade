//! Safe unpacking of the pinned archives. Only regular files, folders and plain relative links
//! are accepted; anything that could write or point outside the destination is refused.

use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

use crate::runtime_manifest::ArchiveKind;
use crate::LocalError;

fn unsafe_archive(what: impl std::fmt::Display) -> LocalError {
    LocalError::UnsafeArchive(what.to_string())
}

/// The path with no root, drive or `..`; a leading `.` is dropped.
fn sanitize(path: &Path) -> Result<PathBuf, LocalError> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(p) => clean.push(p),
            Component::CurDir => {}
            _ => return Err(unsafe_archive(format!("path {}", path.display()))),
        }
    }
    Ok(clean)
}

/// A link target is a plain relative path with no `.`, `..`, root or drive, so it can only point
/// at something below the link's own folder.
fn check_link_target(target: &Path) -> Result<(), LocalError> {
    let plain = target.components().count() > 0
        && target
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if plain {
        Ok(())
    } else {
        Err(unsafe_archive(format!("link target {}", target.display())))
    }
}

/// The single top folder every entry sits in, if there is one: `llama-b13007/` yes, a lone
/// `opencode` file no.
fn common_top(entries: &[(PathBuf, bool)]) -> Option<OsString> {
    let first = entries
        .first()?
        .0
        .components()
        .next()?
        .as_os_str()
        .to_owned();
    let same = entries.iter().all(|(p, _)| {
        p.components()
            .next()
            .is_some_and(|c| c.as_os_str() == first)
    });
    let is_folder = entries
        .iter()
        .any(|(p, dir)| p.components().count() > 1 || (*dir && p.components().count() == 1));
    (same && is_folder).then_some(first)
}

fn strip(path: &Path, top: Option<&OsString>) -> PathBuf {
    match top {
        Some(_) => path.components().skip(1).collect(),
        None => path.to_path_buf(),
    }
}

/// Where `rel` lands under `dest`, refusing to go through a link: nothing is ever written through
/// a symlink, so a link in the archive cannot redirect a later file.
fn guarded(dest: &Path, rel: &Path) -> Result<PathBuf, LocalError> {
    let mut at = dest.to_path_buf();
    for part in rel.components() {
        at.push(part);
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(unsafe_archive(format!(
                "{} goes through a link",
                rel.display()
            )));
        }
    }
    Ok(at)
}

fn make_dir(dest: &Path, rel: &Path) -> Result<(), LocalError> {
    let at = guarded(dest, rel)?;
    std::fs::create_dir_all(at).map_err(|e| LocalError::io("creating a folder", e))
}

fn make_file(
    dest: &Path,
    rel: &Path,
    data: &mut dyn Read,
    executable: bool,
) -> Result<(), LocalError> {
    let at = guarded(dest, rel)?;
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent).map_err(|e| LocalError::io("creating a folder", e))?;
    }
    let mut file = File::create(&at).map_err(|e| LocalError::io("creating a file", e))?;
    std::io::copy(data, &mut file).map_err(|e| LocalError::io("unpacking a file", e))?;
    drop(file);
    set_mode(&at, executable)
}

#[cfg(unix)]
fn set_mode(path: &Path, executable: bool) -> Result<(), LocalError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| LocalError::io("setting permissions", e))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _executable: bool) -> Result<(), LocalError> {
    Ok(())
}

/// Makes a file runnable (Unix); a no-op elsewhere.
pub(crate) fn make_executable(path: &Path) -> Result<(), LocalError> {
    set_mode(path, true)
}

#[cfg(unix)]
fn make_link(dest: &Path, rel: &Path, target: &Path) -> Result<(), LocalError> {
    check_link_target(target)?;
    let at = guarded(dest, rel)?;
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent).map_err(|e| LocalError::io("creating a folder", e))?;
    }
    std::os::unix::fs::symlink(target, at).map_err(|e| LocalError::io("creating a link", e))
}

#[cfg(not(unix))]
fn make_link(_dest: &Path, rel: &Path, _target: &Path) -> Result<(), LocalError> {
    Err(unsafe_archive(format!("link {}", rel.display())))
}

pub(crate) fn extract(kind: ArchiveKind, archive: &Path, dest: &Path) -> Result<(), LocalError> {
    std::fs::create_dir_all(dest).map_err(|e| LocalError::io("creating a folder", e))?;
    match kind {
        ArchiveKind::TarGz => extract_tar_gz(archive, dest),
        ArchiveKind::Zip => extract_zip(archive, dest),
    }
}

fn open_tar(
    archive: &Path,
) -> Result<tar::Archive<flate2::read::GzDecoder<BufReader<File>>>, LocalError> {
    let file = File::open(archive).map_err(|e| LocalError::io("opening the archive", e))?;
    Ok(tar::Archive::new(flate2::read::GzDecoder::new(
        BufReader::new(file),
    )))
}

fn tar_err(e: std::io::Error) -> LocalError {
    LocalError::io("reading the archive", e)
}

fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<(), LocalError> {
    // First pass: every path is checked and the top folder found.
    let mut listed = Vec::new();
    for entry in open_tar(archive)?.entries().map_err(tar_err)? {
        let entry = entry.map_err(tar_err)?;
        if entry.header().entry_type().is_pax_global_extensions() {
            continue;
        }
        let path = sanitize(&entry.path().map_err(tar_err)?)?;
        if path.as_os_str().is_empty() {
            continue;
        }
        listed.push((path, entry.header().entry_type().is_dir()));
    }
    let top = common_top(&listed);

    let mut ar = open_tar(archive)?;
    for entry in ar.entries().map_err(tar_err)? {
        let mut entry = entry.map_err(tar_err)?;
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() {
            continue;
        }
        let rel = strip(&sanitize(&entry.path().map_err(tar_err)?)?, top.as_ref());
        if rel.as_os_str().is_empty() {
            continue;
        }
        if kind.is_dir() {
            make_dir(dest, &rel)?;
        } else if kind.is_file() {
            let executable = entry.header().mode().is_ok_and(|m| m & 0o111 != 0);
            make_file(dest, &rel, &mut entry, executable)?;
        } else if kind.is_symlink() {
            let target = entry
                .link_name()
                .map_err(tar_err)?
                .ok_or_else(|| unsafe_archive(format!("link {} has no target", rel.display())))?
                .into_owned();
            make_link(dest, &rel, &target)?;
        } else {
            return Err(unsafe_archive(format!(
                "entry {} is not a file or link",
                rel.display()
            )));
        }
    }
    Ok(())
}

fn zip_err(e: zip::result::ZipError) -> LocalError {
    LocalError::Parse(format!("reading the archive: {e}"))
}

/// An entry's name, with a backslash refused: it is a separator on Windows and not elsewhere.
fn zip_name<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> Result<String, LocalError> {
    let name = entry.name().map_err(zip_err)?.into_owned();
    if name.contains('\\') {
        return Err(unsafe_archive(format!("path {name}")));
    }
    Ok(name)
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<(), LocalError> {
    let file = File::open(archive).map_err(|e| LocalError::io("opening the archive", e))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(zip_err)?;
    let mut listed = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(zip_err)?;
        let name = zip_name(&entry)?;
        let path = sanitize(Path::new(&name))?;
        if !path.as_os_str().is_empty() {
            listed.push((path, entry.is_dir()));
        }
    }
    let top = common_top(&listed);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(zip_err)?;
        let rel = strip(&sanitize(Path::new(&zip_name(&entry)?))?, top.as_ref());
        if rel.as_os_str().is_empty() {
            continue;
        }
        if entry.is_symlink() {
            return Err(unsafe_archive(format!("link {}", rel.display())));
        }
        if entry.is_dir() {
            make_dir(dest, &rel)?;
        } else {
            let executable = entry.unix_mode().is_some_and(|m| m & 0o111 != 0);
            make_file(dest, &rel, &mut entry, executable)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    /// One tar entry, written byte by byte so the tests can make names `tar::Builder` refuses.
    fn raw_entry(out: &mut Vec<u8>, name: &str, kind: u8, link: &str, data: &[u8], mode: u32) {
        let mut header = tar::Header::new_gnu();
        {
            let gnu = header.as_gnu_mut().unwrap();
            gnu.name[..name.len()].copy_from_slice(name.as_bytes());
            gnu.linkname[..link.len()].copy_from_slice(link.as_bytes());
        }
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_entry_type(tar::EntryType::new(kind));
        header.set_cksum();
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }

    fn tar_gz(path: &Path, build: impl FnOnce(&mut Vec<u8>)) {
        let mut raw = Vec::new();
        build(&mut raw);
        raw.resize(raw.len() + 1024, 0);
        let mut enc =
            flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::fast());
        enc.write_all(&raw).unwrap();
        enc.finish().unwrap();
    }

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("a.tar.gz");
        let dest = tmp.path().join("out");
        (tmp, archive, dest)
    }

    #[cfg(unix)]
    #[test]
    fn a_tar_keeps_relative_links_strips_its_top_folder_and_sets_the_exec_bit() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, archive, dest) = setup();
        tar_gz(&archive, |t| {
            raw_entry(t, "llama-b13007/", b'5', "", b"", 0o755);
            raw_entry(
                t,
                "llama-b13007/llama-server",
                b'0',
                "",
                b"#!/bin/sh\n",
                0o755,
            );
            raw_entry(
                t,
                "llama-b13007/libggml.1.2.0.dylib",
                b'0',
                "",
                b"lib",
                0o755,
            );
            raw_entry(
                t,
                "llama-b13007/libggml.1.dylib",
                b'2',
                "libggml.1.2.0.dylib",
                b"",
                0o755,
            );
            raw_entry(
                t,
                "llama-b13007/libggml.dylib",
                b'2',
                "libggml.1.dylib",
                b"",
                0o755,
            );
            raw_entry(t, "llama-b13007/LICENSE", b'0', "", b"mit", 0o644);
        });
        extract(ArchiveKind::TarGz, &archive, &dest).unwrap();
        assert_eq!(
            std::fs::read(dest.join("libggml.1.2.0.dylib")).unwrap(),
            b"lib"
        );
        // The chain of links resolves to the real file.
        assert_eq!(std::fs::read(dest.join("libggml.dylib")).unwrap(), b"lib");
        assert_eq!(
            std::fs::read_link(dest.join("libggml.dylib")).unwrap(),
            Path::new("libggml.1.dylib")
        );
        let mode = |p: &str| {
            std::fs::metadata(dest.join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("llama-server"), 0o755);
        assert_eq!(mode("LICENSE"), 0o644);
        assert!(!dest.join("llama-b13007").exists());
    }

    #[test]
    fn a_lone_file_in_a_tar_is_not_mistaken_for_a_top_folder() {
        let (_tmp, archive, dest) = setup();
        tar_gz(&archive, |t| {
            raw_entry(t, "opencode", b'0', "", b"bin", 0o755)
        });
        extract(ArchiveKind::TarGz, &archive, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("opencode")).unwrap(), b"bin");
    }

    #[test]
    fn a_tar_with_several_top_entries_is_extracted_as_is() {
        let (_tmp, archive, dest) = setup();
        tar_gz(&archive, |t| {
            raw_entry(t, "a/x", b'0', "", b"1", 0o644);
            raw_entry(t, "b/y", b'0', "", b"2", 0o644);
        });
        extract(ArchiveKind::TarGz, &archive, &dest).unwrap();
        assert!(dest.join("a/x").is_file() && dest.join("b/y").is_file());
    }

    #[test]
    fn a_tar_that_could_escape_is_refused_and_nothing_is_written() {
        for (name, kind, link) in [
            ("../evil", b'0', ""),
            ("a/../../evil", b'0', ""),
            ("/etc/evil", b'0', ""),
            ("top/l", b'2', "/etc/passwd"),
            ("top/l", b'2', "../outside"),
            ("top/l", b'2', "sub/../x"),
            ("top/l", b'2', ""),
            ("top/h", b'1', "top/x"),
            ("top/dev", b'3', ""),
            ("top/fifo", b'6', ""),
        ] {
            let (_tmp, archive, dest) = setup();
            tar_gz(&archive, |t| {
                raw_entry(t, "top/ok", b'0', "", b"x", 0o644);
                raw_entry(t, name, kind, link, b"", 0o644);
            });
            let err = extract(ArchiveKind::TarGz, &archive, &dest);
            assert!(
                matches!(err, Err(LocalError::UnsafeArchive(_))),
                "{name} {kind} {link}: {err:?}"
            );
            assert!(!dest.parent().unwrap().join("evil").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_never_written_through_a_link() {
        let (tmp, archive, dest) = setup();
        let outside = tmp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        tar_gz(&archive, |t| {
            raw_entry(t, "top/real", b'5', "", b"", 0o755);
            raw_entry(t, "top/link", b'2', "real", b"", 0o755);
            raw_entry(t, "top/link/pwned", b'0', "", b"x", 0o644);
        });
        let err = extract(ArchiveKind::TarGz, &archive, &dest);
        assert!(matches!(err, Err(LocalError::UnsafeArchive(_))), "{err:?}");
        assert!(!dest.join("real/pwned").exists());
        assert!(!outside.join("pwned").exists());
    }

    fn zip_with(path: &Path, files: &[(&str, &[u8], u32)]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data, mode) in files {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .unix_permissions(*mode);
            if name.ends_with('/') {
                zip.add_directory(*name, opts).unwrap();
            } else {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(data).unwrap();
            }
        }
        zip.finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_flat_zip_extracts_with_its_exec_bit() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, _, dest) = setup();
        let archive = tmp.path().join("a.zip");
        zip_with(&archive, &[("opencode", b"bin", 0o755)]);
        extract(ArchiveKind::Zip, &archive, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("opencode")).unwrap(), b"bin");
        let mode = std::fs::metadata(dest.join("opencode"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    #[test]
    fn a_zip_strips_a_single_top_folder() {
        let (tmp, _, dest) = setup();
        let archive = tmp.path().join("a.zip");
        zip_with(
            &archive,
            &[
                ("pkg/", b"", 0o755),
                ("pkg/llama-server.exe", b"exe", 0o755),
                ("pkg/sub/ggml.dll", b"dll", 0o644),
            ],
        );
        extract(ArchiveKind::Zip, &archive, &dest).unwrap();
        assert_eq!(
            std::fs::read(dest.join("llama-server.exe")).unwrap(),
            b"exe"
        );
        assert_eq!(std::fs::read(dest.join("sub/ggml.dll")).unwrap(), b"dll");
    }

    #[test]
    fn a_zip_that_could_escape_is_refused() {
        for name in ["../evil", "a/../../evil", "/abs/evil", "a\\b"] {
            let (tmp, _, dest) = setup();
            let archive = tmp.path().join("a.zip");
            zip_with(&archive, &[("ok", b"x", 0o644), (name, b"x", 0o644)]);
            let err = extract(ArchiveKind::Zip, &archive, &dest);
            assert!(
                matches!(err, Err(LocalError::UnsafeArchive(_))),
                "{name}: {err:?}"
            );
            assert!(!tmp.path().join("evil").exists());
        }
    }

    #[test]
    fn link_targets_must_be_plain_relative_names() {
        for good in ["a", "a/b.dylib", "libggml.1.2.0.dylib"] {
            assert!(check_link_target(Path::new(good)).is_ok(), "{good}");
        }
        for bad in ["", ".", "..", "../a", "a/..", "/a", "./a"] {
            assert!(check_link_target(Path::new(bad)).is_err(), "{bad}");
        }
    }
}
