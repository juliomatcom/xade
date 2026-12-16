//! Xade's own `whisper-cli`: the pinned whisper.cpp release build that Linux and Windows download
//! on request. macOS ships it inside the app bundle, so it has no download here. The archive is
//! checked against its SHA-256 before it is unpacked (`xade_local::install_archive`), and the
//! marker file is written last, so a folder with a marker is a whole install.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use xade_local::{ArchiveKind, AssetSpec, DownloadCancel, LocalError};

use super::VoiceError;

/// The pinned whisper.cpp release.
pub const WHISPER_TAG: &str = "b5907";
const BASE_URL: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907";
/// Written last: its presence means the install is whole.
const MARKER: &str = "runtime.json";

const LINUX_X64: AssetSpec = AssetSpec {
    name: "whisper-bin-ubuntu-x64.tar.gz",
    sha256: "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
    size_bytes: 10_413_708,
    kind: ArchiveKind::TarGz,
};
const LINUX_ARM64: AssetSpec = AssetSpec {
    name: "whisper-bin-ubuntu-arm64.tar.gz",
    sha256: "da2e86ac058e1db0281167355428665b82c0d92e4506d186a3894bec55ceefef",
    size_bytes: 4_623_550,
    kind: ArchiveKind::TarGz,
};
const WINDOWS_X64: AssetSpec = AssetSpec {
    name: "whisper-bin-x64.zip",
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    size_bytes: 9_168_428,
    kind: ArchiveKind::Zip,
};
const WINDOWS_ARM64: AssetSpec = AssetSpec {
    name: "whisper-bin-win-cpu-arm64.zip",
    sha256: "4e522946827dcbc517d3cd7ee8d6cfe760e8143076924ac8513622694aa3ccfd",
    size_bytes: 4_379_517,
    kind: ArchiveKind::Zip,
};

/// The build for `os`/`arch` (as `std::env::consts` names them) and the program's path inside
/// the install folder (each archive's single top folder is dropped on unpacking). `None` where
/// there is no download: macOS bundles its own, and other systems build whisper.cpp themselves.
pub fn asset_for(os: &str, arch: &str) -> Option<(AssetSpec, &'static str)> {
    match (os, arch) {
        ("linux", "x86_64") => Some((LINUX_X64, "whisper-cli")),
        ("linux", "aarch64") => Some((LINUX_ARM64, "whisper-cli")),
        ("windows", "x86_64") => Some((WINDOWS_X64, "whisper-cli.exe")),
        ("windows", "aarch64") => Some((WINDOWS_ARM64, "whisper-cli.exe")),
        _ => None,
    }
}

/// The build for this computer, if there is one to download.
pub fn asset() -> Option<(AssetSpec, &'static str)> {
    asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// The folder the pinned release installs into.
fn runtime_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("voice").join("runtime").join(WHISPER_TAG)
}

/// The `whisper-cli` Xade installed for itself, when the install is whole.
pub fn installed_binary(data_dir: &Path) -> Option<PathBuf> {
    let (_, binary) = asset()?;
    let dir = runtime_dir(data_dir);
    let path = dir.join(binary);
    (dir.join(MARKER).is_file() && path.is_file()).then_some(path)
}

/// Downloads and installs the pinned `whisper-cli` for this computer and returns its path.
/// Blocking: run it off the UI thread. `cancel` ends it early and leaves nothing behind.
/// `on_progress` gets `(bytes so far, total)`.
pub fn install(
    data_dir: &Path,
    cancel: &Arc<AtomicBool>,
    on_progress: impl FnMut(u64, u64) + Send,
) -> Result<PathBuf, VoiceError> {
    let (spec, binary) = asset().ok_or_else(|| {
        VoiceError::Download(format!(
            "no whisper-cli download for {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ))
    })?;
    install_from(
        data_dir,
        &format!("{BASE_URL}/{}", spec.name),
        &spec,
        binary,
        cancel,
        on_progress,
    )
}

fn install_from(
    data_dir: &Path,
    url: &str,
    spec: &AssetSpec,
    binary: &str,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(u64, u64) + Send,
) -> Result<PathBuf, VoiceError> {
    let marker = serde_json::json!({
        "tag": WHISPER_TAG,
        "asset": spec.name,
        "binary": binary,
        "sha256": spec.sha256,
    });
    let (tx, mut rx) =
        tokio::sync::mpsc::unbounded_channel::<xade_local::download::DownloadProgress>();
    let cancel = DownloadCancel::from_flag(cancel.clone());
    let downloads = data_dir.join("voice").join("downloads");
    // The install blocks this thread; another one hands its progress on as it comes.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while let Some(p) = rx.blocking_recv() {
                on_progress(p.downloaded_bytes, p.total_bytes);
            }
        });
        let result = xade_local::install_archive(
            &xade_local::agent(),
            &downloads,
            url,
            spec,
            &runtime_dir(data_dir),
            binary,
            (MARKER, &marker),
            &tx,
            &cancel,
        );
        drop(tx);
        result.map_err(|e| match e {
            LocalError::Cancelled => VoiceError::Cancelled,
            other => VoiceError::Download(other.to_string()),
        })
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn each_supported_system_has_its_own_pinned_build() {
        let pick = |os, arch| asset_for(os, arch).map(|(s, b)| (s.name, b));
        assert_eq!(
            pick("linux", "x86_64"),
            Some(("whisper-bin-ubuntu-x64.tar.gz", "whisper-cli"))
        );
        assert_eq!(
            pick("linux", "aarch64"),
            Some(("whisper-bin-ubuntu-arm64.tar.gz", "whisper-cli"))
        );
        assert_eq!(
            pick("windows", "x86_64"),
            Some(("whisper-bin-x64.zip", "whisper-cli.exe"))
        );
        assert_eq!(
            pick("windows", "aarch64"),
            Some(("whisper-bin-win-cpu-arm64.zip", "whisper-cli.exe"))
        );
        // macOS bundles its own; anything else builds whisper.cpp itself.
        assert_eq!(pick("macos", "aarch64"), None);
        assert_eq!(pick("macos", "x86_64"), None);
        assert_eq!(pick("linux", "riscv64"), None);
        assert_eq!(pick("freebsd", "x86_64"), None);
    }

    #[test]
    fn the_pins_are_whole_checksums_and_safe_relative_paths() {
        for (os, arch) in [
            ("linux", "x86_64"),
            ("linux", "aarch64"),
            ("windows", "x86_64"),
            ("windows", "aarch64"),
        ] {
            let (spec, binary) = asset_for(os, arch).unwrap();
            assert_eq!(spec.sha256.len(), 64, "{}", spec.name);
            assert!(
                spec.sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{}",
                spec.name
            );
            assert!(spec.size_bytes > 1_000_000, "{}", spec.name);
            let relative = Path::new(binary);
            assert!(relative.is_relative() && !binary.contains(".."), "{binary}");
            assert_eq!(os == "windows", binary.ends_with(".exe"));
            assert_eq!(
                spec.kind == ArchiveKind::Zip,
                os == "windows",
                "{}",
                spec.name
            );
        }
        assert!(BASE_URL.ends_with(WHISPER_TAG));
    }

    fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut raw = Vec::new();
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            raw.extend_from_slice(header.as_bytes());
            raw.extend_from_slice(data);
            raw.resize(raw.len().div_ceil(512) * 512, 0);
        }
        raw.resize(raw.len() + 1024, 0);
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&raw).unwrap();
        enc.finish().unwrap()
    }

    /// Answers every request with `body`, on a port of its own.
    fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/whisper.tar.gz")
    }

    fn spec_for(archive: &[u8]) -> AssetSpec {
        let digest: String = Sha256::digest(archive)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        AssetSpec {
            name: "whisper.tar.gz",
            sha256: Box::leak(digest.into_boxed_str()),
            size_bytes: archive.len() as u64,
            kind: ArchiveKind::TarGz,
        }
    }

    fn installed_at(dir: &Path) -> PathBuf {
        runtime_dir(dir).join("whisper-cli")
    }

    #[test]
    fn an_archive_is_installed_with_its_marker_and_a_runnable_program() {
        let data = tempfile::tempdir().unwrap();
        let archive = tar_gz(&[
            ("whisper-bin/whisper-cli", b"#!/bin/sh\n"),
            ("whisper-bin/libwhisper.so.1", b"lib"),
        ]);
        let url = serve(archive.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let mut last = (0, 0);
        let path = install_from(
            data.path(),
            &url,
            &spec_for(&archive),
            "whisper-cli",
            &cancel,
            |done, total| last = (done, total),
        )
        .unwrap();
        assert_eq!(path, installed_at(data.path()));
        let dir = runtime_dir(data.path());
        assert!(dir.join(MARKER).is_file() && dir.join("libwhisper.so.1").is_file());
        assert_eq!(last, (archive.len() as u64, archive.len() as u64));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0, "{mode:o}");
        }
        let marker: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join(MARKER)).unwrap()).unwrap();
        assert_eq!(marker["tag"], WHISPER_TAG);
        // The archive is not kept.
        assert!(!data
            .path()
            .join("voice")
            .join("downloads")
            .join("whisper.tar.gz")
            .exists());
    }

    #[test]
    fn a_wrong_checksum_or_a_missing_program_leaves_no_install_behind() {
        let data = tempfile::tempdir().unwrap();
        let archive = tar_gz(&[("whisper-bin/whisper-cli", b"x")]);
        let url = serve(archive.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let mut bad = spec_for(&archive);
        bad.sha256 = Box::leak("0".repeat(64).into_boxed_str());
        let err =
            install_from(data.path(), &url, &bad, "whisper-cli", &cancel, |_, _| {}).unwrap_err();
        assert!(matches!(err, VoiceError::Download(_)), "{err}");
        assert!(!runtime_dir(data.path()).exists());

        let err = install_from(
            data.path(),
            &url,
            &spec_for(&archive),
            "not-there",
            &cancel,
            |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, VoiceError::Download(_)), "{err}");
        assert!(!runtime_dir(data.path()).exists());
        assert!(!runtime_dir(data.path()).with_extension("tmp").exists());
    }

    #[test]
    fn a_cancelled_install_says_so_and_leaves_nothing() {
        let data = tempfile::tempdir().unwrap();
        let archive = tar_gz(&[("whisper-bin/whisper-cli", b"x")]);
        let url = serve(archive.clone());
        let cancel = Arc::new(AtomicBool::new(true));
        let err = install_from(
            data.path(),
            &url,
            &spec_for(&archive),
            "whisper-cli",
            &cancel,
            |_, _| {},
        )
        .unwrap_err();
        assert_eq!(err, VoiceError::Cancelled);
        assert!(!runtime_dir(data.path()).exists());
    }

    #[test]
    fn only_a_whole_install_counts_as_installed() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(installed_binary(data.path()), None);
        let Some((_, binary)) = asset() else {
            return; // macOS and other systems have no download
        };
        let dir = runtime_dir(data.path());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(binary), b"x").unwrap();
        assert_eq!(installed_binary(data.path()), None, "no marker yet");
        std::fs::write(dir.join(MARKER), b"{}").unwrap();
        assert_eq!(installed_binary(data.path()), Some(dir.join(binary)));
    }
}
